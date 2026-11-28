//! Thread de transcription : charge le modèle une fois (téléchargement si
//! besoin), puis gère les sessions de dictée.
//!
//! Pendant l'enregistrement, l'audio est découpé aux pauses naturelles :
//! chaque morceau terminé est transcrit une fois pour toutes (texte « validé »),
//! et le morceau en cours est retranscrit régulièrement en mode rapide pour
//! l'aperçu (texte « provisoire »). À l'arrêt, il ne reste que le dernier
//! morceau à transcrire : le texte arrive vite, même après une longue dictée.
//!
//! Après un temps sans dictée (réglable), le modèle est libéré de la mémoire ;
//! il est rechargé (≈ 1 s) dès le début de la dictée suivante, pendant que
//! l'enregistrement continue.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::audio::{self, AudioTap, Recording, WHISPER_SAMPLE_RATE};
use crate::models::{self, WhisperModel};
use crate::postprocess::{self, Replacement};
use crate::transcriber::{Options, Pass, Transcriber};

/// Intervalle entre deux passes pendant l'enregistrement.
const TICK: Duration = Duration::from_millis(700);
/// Silence après la parole qui marque la fin d'un morceau.
const PAUSE_SECS: f32 = 0.7;
/// Délai maximal de la reformulation par l'IA locale.
const REWRITE_TIMEOUT: Duration = Duration::from_secs(8);
/// Taille maximale d'un morceau (Whisper travaille sur des fenêtres de 30 s).
const MAX_CHUNK_SECS: f32 = 24.0;

#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// Téléchargement en cours (0.0 → 1.0).
    Downloading {
        label: String,
        progress: f32,
    },
    Loading,
    Ready,
    /// Modèle libéré de la mémoire après inactivité (rechargé à la prochaine dictée).
    Unloaded,
    /// Aperçu pendant l'enregistrement.
    Preview {
        committed: String,
        tentative: String,
    },
    /// Texte final (vide = rien à coller).
    Transcribed {
        text: String,
        millis: u128,
    },
    /// Information non bloquante à afficher (ex. IA indisponible).
    Notice(String),
    Error(String),
}

enum Cmd {
    Start {
        tap: AudioTap,
        options: Options,
        preview: bool,
    },
    Finish(Recording),
    Cancel,
    Reload(WhisperModel),
    SetIdleUnload(Option<Duration>),
    Shutdown,
}

pub struct Engine {
    tx: Sender<Cmd>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Engine {
    /// `idle_unload` : libère le modèle après ce délai sans dictée.
    pub fn spawn(
        model: WhisperModel,
        idle_unload: Option<Duration>,
        notify: impl Fn(EngineEvent) + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let handle = std::thread::Builder::new()
            .name("vokal-engine".into())
            .spawn(move || run(model, idle_unload, rx, notify))
            .expect("thread de transcription");
        Self {
            tx,
            handle: Some(handle),
        }
    }

    /// Libère le modèle (ressources Metal) et arrête le thread. À appeler
    /// avant de quitter : whisper.cpp plante si le processus se termine
    /// alors que le modèle est encore chargé.
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }

    /// Début d'une dictée : le moteur suit l'audio en direct.
    pub fn start(&self, tap: AudioTap, options: Options, preview: bool) {
        let _ = self.tx.send(Cmd::Start {
            tap,
            options,
            preview,
        });
    }

    /// Fin de la dictée : transcrit ce qui reste et renvoie le texte complet.
    pub fn finish(&self, recording: Recording) {
        let _ = self.tx.send(Cmd::Finish(recording));
    }

    pub fn cancel(&self) {
        let _ = self.tx.send(Cmd::Cancel);
    }

    /// Change de modèle (téléchargement si besoin).
    pub fn reload(&self, model: WhisperModel) {
        let _ = self.tx.send(Cmd::Reload(model));
    }

    /// Délai d'inactivité avant de libérer le modèle (`None` = jamais).
    pub fn set_idle_unload(&self, after: Option<Duration>) {
        let _ = self.tx.send(Cmd::SetIdleUnload(after));
    }
}

fn run(
    mut model: WhisperModel,
    mut idle_unload: Option<Duration>,
    rx: mpsc::Receiver<Cmd>,
    notify: impl Fn(EngineEvent),
) {
    let mut transcriber = load_or_report(model, &notify);
    let mut session: Option<Session> = None;
    // Vrai quand le modèle a été libéré volontairement (et non après une erreur).
    let mut asleep = false;
    let mut last_used = Instant::now();

    loop {
        let timeout = if session.is_some() {
            Some(TICK)
        } else {
            match (idle_unload, &transcriber) {
                (Some(after), Some(_)) => Some(after.saturating_sub(last_used.elapsed())),
                _ => None,
            }
        };
        let cmd = match timeout {
            Some(t) => match rx.recv_timeout(t) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            },
        };

        match cmd {
            None if session.is_none() => {
                // Inactivité : on libère le modèle (mémoire et GPU).
                if transcriber.take().is_some() {
                    asleep = true;
                    tracing::info!("Modèle libéré de la mémoire (inactivité)");
                    notify(EngineEvent::Unloaded);
                }
            }
            None => {
                if let (Some(s), Some(t)) = (session.as_mut(), transcriber.as_mut()) {
                    if let Err(e) = s.tick(t) {
                        tracing::warn!("Aperçu : {e:#}");
                    } else if s.preview {
                        notify(EngineEvent::Preview {
                            committed: postprocess::clean(&s.committed, &s.replacements),
                            tentative: s.tentative.clone(),
                        });
                    }
                }
            }
            Some(Cmd::Start {
                tap,
                options,
                preview,
            }) => {
                // L'audio continue d'être capturé pendant le rechargement.
                if transcriber.is_none() && std::mem::take(&mut asleep) {
                    transcriber = load_or_report(model, &notify);
                }
                session = Some(Session::new(tap, options, preview));
            }
            Some(Cmd::Cancel) => {
                session = None;
                last_used = Instant::now();
            }
            Some(Cmd::Shutdown) => return,
            Some(Cmd::SetIdleUnload(after)) => idle_unload = after,
            Some(Cmd::Finish(recording)) => {
                let s = session
                    .take()
                    .unwrap_or_else(|| Session::detached(recording.sample_rate));
                if transcriber.is_none() && std::mem::take(&mut asleep) {
                    transcriber = load_or_report(model, &notify);
                }
                let Some(t) = transcriber.as_mut() else {
                    notify(EngineEvent::Error("Le modèle n'est pas chargé".into()));
                    continue;
                };
                let started = Instant::now();
                let rewrite = s.options.rewrite_model.clone();
                let vocabulary = s.options.vocabulary.clone();
                let replacements = compile(&s.options.replacements);
                match s.finish(t, recording) {
                    Ok(text) => {
                        let text = match rewrite {
                            Some(model) if !text.is_empty() => {
                                rewrite_or_keep(text, model, vocabulary, &replacements, &notify)
                            }
                            _ => text,
                        };
                        let millis = started.elapsed().as_millis();
                        tracing::info!("Texte final en {millis} ms : {text:?}");
                        notify(EngineEvent::Transcribed { text, millis });
                    }
                    Err(e) => notify(EngineEvent::Error(format!("{e:#}"))),
                }
                last_used = Instant::now();
            }
            Some(Cmd::Reload(m)) => {
                model = m;
                session = None;
                asleep = false;
                drop(transcriber.take()); // libère la mémoire avant de charger l'autre
                transcriber = load_or_report(m, &notify);
                last_used = Instant::now();
            }
        }
    }
}

/// Reformule avec l'IA locale ; garde le texte de Whisper en cas de problème.
fn rewrite_or_keep(
    text: String,
    model: String,
    vocabulary: Vec<String>,
    replacements: &[Replacement],
    notify: &impl Fn(EngineEvent),
) -> String {
    let t = Instant::now();
    let settings = crate::enhance::Settings { model, vocabulary };
    match crate::enhance::enhance(&text, &settings, REWRITE_TIMEOUT) {
        Ok(out) => {
            tracing::info!("Reformulé en {} ms", t.elapsed().as_millis());
            // Les remplacements du dictionnaire ont le dernier mot.
            postprocess::clean(&out, replacements)
        }
        Err(e) => {
            tracing::warn!("Reformulation ignorée : {e:#}");
            notify(EngineEvent::Notice(
                "IA locale indisponible — texte collé sans reformulation".into(),
            ));
            text
        }
    }
}

fn load_or_report(model: WhisperModel, notify: &impl Fn(EngineEvent)) -> Option<Transcriber> {
    match load(model, notify) {
        Ok(t) => {
            notify(EngineEvent::Ready);
            Some(t)
        }
        Err(e) => {
            tracing::error!("Chargement du modèle : {e:#}");
            notify(EngineEvent::Error(format!("{e:#}")));
            None
        }
    }
}

fn load(model: WhisperModel, notify: &impl Fn(EngineEvent)) -> Result<Transcriber> {
    let mut paths = Vec::new();
    for asset in [model.asset(), models::VAD] {
        let label = asset.label.to_string();
        let mut last = -1.0f32;
        paths.push(asset.ensure(|got, total| {
            if total == 0 {
                return;
            }
            let p = got as f32 / total as f32;
            if p - last >= 0.01 || got == total {
                last = p;
                notify(EngineEvent::Downloading {
                    label: label.clone(),
                    progress: p,
                });
            }
        })?);
    }
    notify(EngineEvent::Loading);
    let t = Instant::now();
    let mut transcriber = Transcriber::new(&paths[0], &paths[1])?;
    transcriber.warm_up()?;
    tracing::info!(
        "Modèle {} prêt en {:.1} s",
        model.id(),
        t.elapsed().as_secs_f32()
    );
    Ok(transcriber)
}

/// Une dictée en cours.
struct Session {
    tap: Option<AudioTap>,
    sample_rate: u32,
    options: Options,
    preview: bool,
    /// Copie locale de l'audio (fréquence d'origine).
    native: Vec<f32>,
    /// Position (fréquence d'origine) jusqu'où l'audio est déjà transcrit.
    committed_at: usize,
    committed: String,
    tentative: String,
    replacements: Vec<Replacement>,
}

fn compile(pairs: &[(String, String)]) -> Vec<Replacement> {
    pairs
        .iter()
        .filter_map(|(a, b)| Replacement::new(a, b))
        .collect()
}

impl Session {
    fn new(tap: AudioTap, options: Options, preview: bool) -> Self {
        Self {
            sample_rate: tap.sample_rate,
            tap: Some(tap),
            replacements: compile(&options.replacements),
            options,
            preview,
            native: Vec::new(),
            committed_at: 0,
            committed: String::new(),
            tentative: String::new(),
        }
    }

    /// Session sans suivi en direct (ex. démarrée avant le chargement du modèle).
    fn detached(sample_rate: u32) -> Self {
        Self {
            tap: None,
            sample_rate,
            options: Options::default(),
            preview: false,
            native: Vec::new(),
            committed_at: 0,
            committed: String::new(),
            tentative: String::new(),
            replacements: Vec::new(),
        }
    }

    fn pending_16k(&self) -> Result<Vec<f32>> {
        audio::resample(
            &self.native[self.committed_at..],
            self.sample_rate,
            WHISPER_SAMPLE_RATE,
        )
    }

    fn to_native(&self, secs: f32) -> usize {
        (secs * self.sample_rate as f32) as usize
    }

    fn tick(&mut self, t: &mut Transcriber) -> Result<()> {
        let Some(tap) = &self.tap else { return Ok(()) };
        let new = tap.read_from(self.native.len());
        self.native.extend_from_slice(&new);

        let pending_secs = (self.native.len() - self.committed_at) as f32 / self.sample_rate as f32;
        if pending_secs < 1.0 {
            return Ok(());
        }
        let audio = self.pending_16k()?;
        let segments = t.speech_segments(&audio)?;

        let Some(&(_, last_end)) = segments.last() else {
            self.tentative.clear();
            // Long silence : on l'écarte pour ne pas le retraiter.
            if pending_secs > MAX_CHUNK_SECS {
                self.committed_at = self.native.len() - self.to_native(1.0);
            }
            return Ok(());
        };

        let silence_after = pending_secs - last_end;
        // Fin de morceau : pause à la fin, pause interne (déjà reprise de parole),
        // ou plus grand blanc si le morceau devient trop long.
        let cut = if silence_after >= PAUSE_SECS {
            Some(last_end + 0.3)
        } else if let Some(gap_mid) = last_pause(&segments, PAUSE_SECS) {
            Some(gap_mid)
        } else if pending_secs > MAX_CHUNK_SECS {
            Some(best_cut(&segments).unwrap_or(last_end))
        } else {
            None
        };
        if let Some(cut_secs) = cut {
            let cut_secs = cut_secs.min(pending_secs);
            let cut_16k = ((cut_secs * WHISPER_SAMPLE_RATE as f32) as usize).min(audio.len());
            let chunk = t.transcribe_with(
                &audio[..cut_16k],
                &self.options,
                Pass {
                    previous: &self.committed,
                    fast: false,
                },
            )?;
            append(&mut self.committed, &postprocess::clean(&chunk.text, &[]));
            self.committed_at =
                (self.committed_at + self.to_native(cut_secs)).min(self.native.len());
            self.tentative.clear();
        } else if self.preview {
            let draft = t.transcribe_with(
                &audio,
                &self.options,
                Pass {
                    previous: &self.committed,
                    fast: true,
                },
            )?;
            self.tentative = postprocess::clean(&draft.text, &self.replacements);
        }
        Ok(())
    }

    fn finish(mut self, t: &mut Transcriber, recording: Recording) -> Result<String> {
        self.native = recording.samples;
        self.committed_at = self.committed_at.min(self.native.len());
        if self.native.len() > self.committed_at {
            let audio = self.pending_16k()?;
            let tail = t.transcribe_with(
                &audio,
                &self.options,
                Pass {
                    previous: &self.committed,
                    fast: false,
                },
            )?;
            append(&mut self.committed, &postprocess::clean(&tail.text, &[]));
        }
        Ok(postprocess::clean(&self.committed, &self.replacements))
    }
}

/// Milieu de la dernière pause interne d'au moins `min` secondes.
fn last_pause(segments: &[(f32, f32)], min: f32) -> Option<f32> {
    segments
        .windows(2)
        .rev()
        .find(|w| w[1].0 - w[0].1 >= min)
        .map(|w| (w[0].1 + w[1].0) / 2.0)
}

/// Milieu du plus long blanc entre deux zones de parole (fin du morceau trop long).
fn best_cut(segments: &[(f32, f32)]) -> Option<f32> {
    segments
        .windows(2)
        .map(|w| (w[1].0 - w[0].1, (w[0].1 + w[1].0) / 2.0))
        .filter(|(gap, _)| *gap > 0.15)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, mid)| mid)
}

fn append(acc: &mut String, text: &str) {
    postprocess::join_chunk(acc, text);
}
