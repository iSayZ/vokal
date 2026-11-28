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
        let params = self.params(&opts);
        self.state
            .full(params, &silence)
            .map_err(|e| anyhow!("Préchauffage impossible : {e}"))?;
        Ok(())
    }

    /// Transcrit de l'audio 16 kHz mono. Renvoie un texte vide s'il n'y a pas de parole.
    pub fn transcribe(&mut self, audio: &[f32], opts: &Options) -> Result<Transcript> {
        let Some((speech, speech_secs)) = self.extract_speech(audio)? else {
            return Ok(Transcript {
                text: String::new(),
                speech_secs: 0.0,
            });
        };

        let params = self.params(opts);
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
    fn extract_speech(&mut self, audio: &[f32]) -> Result<Option<(Vec<f32>, f32)>> {
        let segments: Vec<_> = self
            .vad
            .segments_from_samples(WhisperVadParams::new(), audio)
            .map_err(|e| anyhow!("Échec du détecteur de voix : {e}"))?
            .collect();
        if segments.is_empty() {
            return Ok(None);
        }

        let sr = WHISPER_SAMPLE_RATE as f32;
        // Horodatages en centisecondes.
        let speech_secs: f32 = segments.iter().map(|s| (s.end - s.start) / 100.0).sum();
        let first = segments.first().unwrap().start / 100.0;
        let last = segments.last().unwrap().end / 100.0;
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

    fn params<'a>(&self, opts: &'a Options) -> FullParams<'a, 'a> {
        let mut p = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: 5,
            patience: -1.0,
        });
        p.set_n_threads(self.n_threads);
        p.set_language(Some(opts.language.as_deref().unwrap_or("auto")));
        p.set_no_context(true);
        p.set_suppress_blank(true);
        p.set_suppress_nst(true);
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);

        let prompt = initial_prompt(opts);
        if !prompt.is_empty() {
            p.set_initial_prompt(&prompt);
        }
        p
    }
}

/// Contexte donné à Whisper : une phrase bien ponctuée dans la langue choisie
/// (il imite ce style) suivie des termes du dictionnaire.
fn initial_prompt(opts: &Options) -> String {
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
    prompt
}
