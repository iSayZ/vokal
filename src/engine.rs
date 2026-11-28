//! Thread de transcription : charge le modèle une fois (téléchargement si
//! besoin), puis traite les enregistrements un par un.

use std::sync::mpsc::{self, Sender};
use std::time::Instant;

use anyhow::Result;

use crate::audio::Recording;
use crate::models::{self, WhisperModel};
use crate::postprocess;
use crate::transcriber::{Options, Transcriber};

#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// Téléchargement en cours (0.0 → 1.0).
    Downloading {
        label: String,
        progress: f32,
    },
    Loading,
    Ready,
    /// Texte final (vide = rien à coller).
    Transcribed {
        text: String,
        millis: u128,
    },
    Error(String),
}

pub struct Job {
    pub recording: Recording,
    pub options: Options,
}

pub struct Engine {
    tx: Sender<Job>,
}

impl Engine {
    pub fn spawn(model: WhisperModel, notify: impl Fn(EngineEvent) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("vokal-engine".into())
            .spawn(move || {
                let mut transcriber = match load(model, &notify) {
                    Ok(t) => t,
                    Err(e) => {
                        tracing::error!("Chargement du modèle : {e:#}");
                        notify(EngineEvent::Error(format!("{e:#}")));
                        return;
                    }
                };
                notify(EngineEvent::Ready);

                for job in rx {
                    let t = Instant::now();
                    let result = (|| -> Result<String> {
                        let audio = job.recording.to_whisper()?;
                        let raw = transcriber.transcribe(&audio, &job.options)?;
                        Ok(postprocess::clean(&raw.text, &[]))
                    })();
                    let millis = t.elapsed().as_millis();
                    match result {
                        Ok(text) => {
                            tracing::info!("Transcrit en {millis} ms : {text:?}");
                            notify(EngineEvent::Transcribed { text, millis });
                        }
                        Err(e) => notify(EngineEvent::Error(format!("{e:#}"))),
                    }
                }
            })
            .expect("thread de transcription");
        Self { tx }
    }

    pub fn submit(&self, job: Job) {
        let _ = self.tx.send(job);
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
    tracing::info!("Modèle prêt en {:.1} s", t.elapsed().as_secs_f32());
    Ok(transcriber)
}
