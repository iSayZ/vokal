//! Transcription locale avec whisper.cpp (accéléré par Metal).

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
    WhisperVadContext, WhisperVadContextParams, WhisperVadParams,
};

use crate::audio::WHISPER_SAMPLE_RATE;

/// Réglages d'une transcription.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Code langue (« fr », « en »…) ; `None` = détection automatique.
    pub language: Option<String>,
    /// Termes du dictionnaire, donnés à Whisper comme contexte.
    pub vocabulary: Vec<String>,
    /// Remplacements (de, vers) appliqués au texte final.
    pub replacements: Vec<(String, String)>,
    /// Modèle Ollama pour reformuler le texte final (`None` = désactivé).
    pub rewrite_model: Option<String>,
}

/// Réglages propres à un appel.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pass<'a> {
    /// Texte déjà dicté juste avant (continuité entre les morceaux).
    pub previous: &'a str,
    /// Décodage rapide (aperçu) au lieu de la recherche en faisceau.
    pub fast: bool,
}

/// Résultat brut d'une transcription.
#[derive(Debug, Clone)]
pub struct Transcript {
    pub text: String,
    /// Durée de parole détectée (secondes).
    pub speech_secs: f32,
}

/// Modèle Whisper + détecteur de voix chargés en mémoire.
pub struct Transcriber {
    state: WhisperState,
    vad: WhisperVadContext,
    n_threads: i32,
}

impl Transcriber {
    pub fn new(model: &Path, vad_model: &Path) -> Result<Self> {
        // Redirige les logs très bavards de whisper.cpp / ggml.
        whisper_rs::install_logging_hooks();

        let ctx = WhisperContext::new_with_params(
            model.to_str().context("chemin du modèle invalide")?,
            WhisperContextParameters::default(),
        )
        .map_err(|e| anyhow!("Chargement du modèle impossible : {e}"))?;
        let state = ctx
            .create_state()
            .map_err(|e| anyhow!("Initialisation de Whisper impossible : {e}"))?;

        let mut vad_params = WhisperVadContextParams::default();
        vad_params.set_n_threads(1);
        vad_params.set_use_gpu(false);
        let vad = WhisperVadContext::new(
            vad_model
                .to_str()
                .context("chemin du modèle VAD invalide")?,
            vad_params,
        )
        .map_err(|e| anyhow!("Chargement du détecteur de voix impossible : {e}"))?;

        let n_threads = std::thread::available_parallelism()
            .map(|n| n.get().min(8) as i32)
            .unwrap_or(4);

        Ok(Self {
            state,
            vad,
            n_threads,
        })
    }

    /// Lance une transcription à vide pour initialiser Metal (le 1er appel est lent).
    pub fn warm_up(&mut self) -> Result<()> {
        let silence = vec![0.0f32; WHISPER_SAMPLE_RATE as usize];
        let opts = Options::default();
        let params = self.params(&opts, "", true);
        self.state
            .full(params, &silence)
            .map_err(|e| anyhow!("Préchauffage impossible : {e}"))?;
        Ok(())
    }

    /// Transcrit de l'audio 16 kHz mono. Renvoie un texte vide s'il n'y a pas de parole.
    pub fn transcribe(&mut self, audio: &[f32], opts: &Options) -> Result<Transcript> {
        self.transcribe_with(audio, opts, Pass::default())
    }

    /// Variante avec contexte précédent et choix du décodage.
    pub fn transcribe_with(
        &mut self,
        audio: &[f32],
        opts: &Options,
        pass: Pass,
    ) -> Result<Transcript> {
        let Some((speech, speech_secs)) = self.extract_speech(audio)? else {
            return Ok(Transcript {
                text: String::new(),
                speech_secs: 0.0,
            });
        };

        let prompt = initial_prompt(opts, pass.previous);
        let params = self.params(opts, &prompt, pass.fast);
        self.state
            .full(params, &speech)
            .map_err(|e| anyhow!("Échec de la transcription : {e}"))?;

        let mut text = String::new();
        for segment in self.state.as_iter() {
            if let Ok(s) = segment.to_str_lossy() {
                text.push_str(&s);
            }
        }
        Ok(Transcript { text, speech_secs })
    }

    /// Détecte la parole et recadre l'audio autour (en gardant les pauses internes,
    /// utiles à la ponctuation). `None` si aucune parole.
    /// Zones de parole détectées, en secondes (début, fin).
    pub fn speech_segments(&mut self, audio: &[f32]) -> Result<Vec<(f32, f32)>> {
        // Le détecteur a besoin d'un minimum d'audio.
        if audio.len() < WHISPER_SAMPLE_RATE as usize / 4 {
            return Ok(vec![]);
        }
        Ok(self
            .vad
            .segments_from_samples(WhisperVadParams::new(), audio)
            .map_err(|e| anyhow!("Échec du détecteur de voix : {e}"))?
            // Horodatages en centisecondes.
            .map(|s| (s.start / 100.0, s.end / 100.0))
            .collect())
    }

    fn extract_speech(&mut self, audio: &[f32]) -> Result<Option<(Vec<f32>, f32)>> {
        let segments = self.speech_segments(audio)?;
        if segments.is_empty() {
            return Ok(None);
        }

        let sr = WHISPER_SAMPLE_RATE as f32;
        let speech_secs: f32 = segments.iter().map(|(a, b)| b - a).sum();
        let first = segments.first().unwrap().0;
        let last = segments.last().unwrap().1;
        let start = (((first - 0.25).max(0.0)) * sr) as usize;
        let end = (((last + 0.35) * sr) as usize).min(audio.len());
        if start >= end {
            return Ok(None);
        }

        let mut speech = audio[start..end].to_vec();
        // Whisper exige au moins 1 s d'audio : on complète par du silence.
        let min = (sr * 1.1) as usize;
        if speech.len() < min {
            speech.resize(min, 0.0);
        }
        Ok(Some((speech, speech_secs)))
    }

    fn params<'a>(&self, opts: &'a Options, prompt: &str, fast: bool) -> FullParams<'a, 'a> {
        let strategy = if fast {
            SamplingStrategy::Greedy { best_of: 1 }
        } else {
            SamplingStrategy::BeamSearch {
                beam_size: 5,
                patience: -1.0,
            }
        };
        let mut p = FullParams::new(strategy);
        p.set_n_threads(self.n_threads);
        p.set_language(Some(opts.language.as_deref().unwrap_or("auto")));
        p.set_no_context(true);
        p.set_suppress_blank(true);
        p.set_suppress_nst(true);
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);

        if fast {
            // Pas de nouvelles tentatives à température plus élevée pour l'aperçu.
            p.set_temperature_inc(0.0);
        }
        if !prompt.is_empty() {
            p.set_initial_prompt(&prompt.replace('\0', ""));
        }
        p
    }
}

/// Contexte donné à Whisper : une phrase bien ponctuée dans la langue choisie
/// (il imite ce style) suivie des termes du dictionnaire.
fn initial_prompt(opts: &Options, previous: &str) -> String {
    let style = match opts.language.as_deref() {
        Some("fr") => "Bonjour, voici une dictée en français, avec une ponctuation soignée.",
        Some("en") => "Hello, this is a dictation in English, with proper punctuation.",
        _ => "",
    };
    let mut prompt = style.to_string();
    if !opts.vocabulary.is_empty() {
        if !prompt.is_empty() {
            prompt.push(' ');
        }
        prompt.push_str(&opts.vocabulary.join(", "));
        prompt.push('.');
    }
    // Fin du texte déjà dicté : Whisper enchaîne naturellement (majuscules, style).
    let previous = previous.trim();
    if !previous.is_empty() {
        let tail: String = {
            let chars: Vec<char> = previous.chars().collect();
            chars[chars.len().saturating_sub(200)..].iter().collect()
        };
        if !prompt.is_empty() {
            prompt.push(' ');
        }
        prompt.push_str(&tail);
    }
    prompt
}
