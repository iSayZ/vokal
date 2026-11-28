//! Machine à états de la dictée : touche → enregistrement → transcription → collage.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::audio::Recorder;
use crate::engine::{Engine, EngineEvent};
use crate::hotkey::{KeyEvent, TapShared};
use crate::transcriber::Options;
use crate::{paste, sounds};

/// Au-delà de cette durée d'appui, on est en mode « maintenir ».
const HOLD_THRESHOLD: Duration = Duration::from_millis(350);
/// Enregistrements plus courts : considérés comme un appui accidentel.
const MIN_RECORDING_SECS: f32 = 0.25;
/// Nombre de niveaux sonores gardés pour la forme d'onde.
pub const LEVEL_HISTORY: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActivationMode {
    /// Appui court = bascule, appui long = maintenir.
    #[default]
    Both,
    Hold,
    Toggle,
}

/// État affiché dans l'interface.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Starting,
    Downloading {
        label: String,
        progress: f32,
    },
    Loading,
    NeedsAccessibility,
    Ready,
    /// Prêt, modèle libéré de la mémoire (rechargé au début de la dictée).
    Asleep,
    Recording,
    Transcribing,
    Error(String),
}

enum Phase {
    Idle,
    Recording {
        recorder: Recorder,
        pressed_at: Instant,
        /// Mode bascule : l'enregistrement continue après le relâchement.
        latched: bool,
    },
}

pub struct Controller {
    phase: Phase,
    pub mode: ActivationMode,
    pub options: Options,
    shared: TapShared,
    engine: Engine,
    engine_status: Status,
    accessibility: bool,
    /// Transcriptions en attente.
    pending: usize,
    /// Ignore le prochain relâchement (l'appui servait à arrêter).
    swallow_up: bool,
    last_error: Option<String>,
    pub live_preview: bool,
    /// Micro choisi (`None` = micro du système).
    pub microphone: Option<String>,
    /// Aperçu courant : (texte validé, texte provisoire).
    preview: (String, String),
    levels: VecDeque<f32>,
    recording_started: Option<Instant>,
    /// Information à afficher une fois dans la fenêtre flottante.
    pub notice: Option<String>,
}

impl Controller {
    pub fn new(shared: TapShared, engine: Engine, options: Options) -> Self {
        Self {
            phase: Phase::Idle,
            mode: ActivationMode::default(),
            options,
            shared,
            engine,
            engine_status: Status::Starting,
            accessibility: false,
            pending: 0,
            swallow_up: false,
            last_error: None,
            live_preview: true,
            microphone: None,
            preview: (String::new(), String::new()),
            levels: VecDeque::from(vec![0.0; LEVEL_HISTORY]),
            recording_started: None,
            notice: None,
        }
    }

    /// À appeler régulièrement pendant l'enregistrement (forme d'onde).
    pub fn sample_level(&mut self) {
        if let Phase::Recording { recorder, .. } = &self.phase {
            self.levels.pop_front();
            self.levels.push_back(recorder.level());
        }
    }

    pub fn levels(&self) -> &VecDeque<f32> {
        &self.levels
    }

    pub fn elapsed(&self) -> Duration {
        self.recording_started
            .map(|t| t.elapsed())
            .unwrap_or_default()
    }

    pub fn preview(&self) -> (&str, &str) {
        (&self.preview.0, &self.preview.1)
    }

    /// Vrai pendant l'enregistrement ou la transcription.
    pub fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. }) || self.pending > 0
    }

    /// Arrêt propre avant de quitter.
    pub fn shutdown(&mut self) {
        self.cancel(false);
        self.engine.shutdown();
    }

    pub fn reload_model(&mut self, model: crate::models::WhisperModel) {
        self.engine_status = Status::Loading;
        self.last_error = None;
        self.engine.reload(model);
    }

    /// État du modèle, indépendamment des autorisations.
    pub fn engine_status(&self) -> &Status {
        &self.engine_status
    }

    pub fn set_idle_unload(&self, after: Option<Duration>) {
        self.engine.set_idle_unload(after);
    }

    pub fn set_accessibility(&mut self, granted: bool) {
        self.accessibility = granted;
    }

    pub fn status(&self) -> Status {
        if matches!(self.phase, Phase::Recording { .. }) {
            return Status::Recording;
        }
        if self.pending > 0 {
            return Status::Transcribing;
        }
        if !self.accessibility {
            return Status::NeedsAccessibility;
        }
        if let Some(e) = &self.last_error {
            return Status::Error(e.clone());
        }
        self.engine_status.clone()
    }

    pub fn on_key(&mut self, ev: KeyEvent) {
        match ev {
            KeyEvent::TriggerDown => match &mut self.phase {
                Phase::Idle => self.start_recording(),
                Phase::Recording { latched: true, .. } => {
                    self.swallow_up = true;
                    self.finish();
                }
                Phase::Recording { .. } => {}
            },
            KeyEvent::TriggerUp => {
                if std::mem::take(&mut self.swallow_up) {
                    return;
                }
                if let Phase::Recording {
                    pressed_at,
                    latched,
                    ..
                } = &mut self.phase
                {
                    if *latched {
                        return;
                    }
                    let long = pressed_at.elapsed() >= HOLD_THRESHOLD;
                    let stop = match self.mode {
                        ActivationMode::Hold => true,
                        ActivationMode::Toggle => false,
                        ActivationMode::Both => long,
                    };
                    if stop {
                        self.finish();
                    } else {
                        *latched = true;
                    }
                }
            }
            KeyEvent::Combo => {
                // La touche servait de modificateur (é, {, ⌘C…) : pas une dictée.
                if matches!(self.phase, Phase::Recording { latched: false, .. }) {
                    tracing::debug!("Combinaison de touches : enregistrement annulé");
                    self.cancel(false);
                    self.swallow_up = true;
                }
            }
            KeyEvent::Escape => {
                if matches!(self.phase, Phase::Recording { .. }) {
                    self.cancel(true);
                }
            }
        }
    }

    pub fn on_engine(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Downloading { label, progress } => {
                self.engine_status = Status::Downloading { label, progress }
            }
            EngineEvent::Loading => self.engine_status = Status::Loading,
            EngineEvent::Ready => self.engine_status = Status::Ready,
            EngineEvent::Unloaded => self.engine_status = Status::Asleep,
            EngineEvent::Preview {
                committed,
                tentative,
            } => {
                if matches!(self.phase, Phase::Recording { .. }) {
                    self.preview = (committed, tentative);
                }
            }
            EngineEvent::Transcribed { text, millis } => {
                self.pending = self.pending.saturating_sub(1);
                tracing::info!("Transcription en {millis} ms");
                if !text.is_empty()
                    && let Err(e) = paste::paste(&text)
                {
                    self.fail(format!("Collage impossible : {e:#}"));
                }
            }
            EngineEvent::Notice(msg) => self.notice = Some(msg),
            EngineEvent::Error(msg) => {
                if self.pending > 0 {
                    self.pending -= 1;
                } else {
                    self.engine_status = Status::Error(msg.clone());
                }
                self.fail(msg);
            }
        }
    }

    fn start_recording(&mut self) {
        if matches!(self.engine_status, Status::Error(_)) {
            sounds::error();
            return;
        }
        self.last_error = None;
        if crate::permissions::microphone_status() == crate::permissions::Microphone::Denied {
            self.fail("Micro non autorisé — voir Réglages › Autorisations".into());
            return;
        }
        match Recorder::start(self.microphone.as_deref()) {
            Ok(recorder) => {
                sounds::start();
                self.shared.recording.store(true, Ordering::Relaxed);
                self.engine
                    .start(recorder.tap(), self.options.clone(), self.live_preview);
                self.preview = Default::default();
                self.levels.iter_mut().for_each(|l| *l = 0.0);
                self.recording_started = Some(Instant::now());
                self.phase = Phase::Recording {
                    recorder,
                    pressed_at: Instant::now(),
                    latched: false,
                };
            }
            Err(e) => self.fail(format!("Micro indisponible : {e:#}")),
        }
    }

    fn take_recorder(&mut self) -> Option<Recorder> {
        self.shared.recording.store(false, Ordering::Relaxed);
        self.recording_started = None;
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Recording { recorder, .. } => Some(recorder),
            Phase::Idle => None,
        }
    }

    fn finish(&mut self) {
        let Some(recorder) = self.take_recorder() else {
            return;
        };
        match recorder.stop() {
            Ok(recording) if recording.duration_secs() >= MIN_RECORDING_SECS => {
                sounds::stop();
                self.pending += 1;
                self.engine.finish(recording);
            }
            Ok(_) => self.engine.cancel(), // appui accidentel
            Err(e) => {
                self.engine.cancel();
                self.fail(format!("Enregistrement : {e:#}"));
            }
        }
    }

    fn cancel(&mut self, with_sound: bool) {
        if let Some(r) = self.take_recorder() {
            let _ = r.stop();
            self.engine.cancel();
            if with_sound {
                sounds::cancel();
            }
        }
    }

    fn fail(&mut self, msg: String) {
        tracing::error!("{msg}");
        sounds::error();
        self.last_error = Some(msg);
    }
}
