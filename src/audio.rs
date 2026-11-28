//! Capture du micro (cpal) et conversion au format attendu par Whisper
//! (16 kHz, mono, f32).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

pub const WHISPER_SAMPLE_RATE: u32 = 16_000;

/// Audio mono enregistré, à sa fréquence d'origine.
pub struct Recording {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl Recording {
    pub fn duration_secs(&self) -> f32 {
        self.samples.len() as f32 / self.sample_rate as f32
    }

    /// Énergie RMS globale (0 = silence absolu).
    pub fn rms(&self) -> f32 {
        rms(&self.samples)
    }

    /// Convertit en 16 kHz mono pour Whisper.
    pub fn to_whisper(&self) -> Result<Vec<f32>> {
        resample(&self.samples, self.sample_rate, WHISPER_SAMPLE_RATE)
    }
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Enregistrement en cours. Le flux cpal vit dans un thread dédié
/// (il n'est pas `Send` sur toutes les plateformes).
pub struct Recorder {
    stop_tx: Sender<()>,
    handle: JoinHandle<Result<Recording>>,
    level: Arc<AtomicU32>,
    tap: AudioTap,
}

/// Accès en lecture à l'audio pendant l'enregistrement (aperçu en direct).
#[derive(Clone)]
pub struct AudioTap {
    buffer: Arc<Mutex<Vec<f32>>>,
    pub sample_rate: u32,
}

impl AudioTap {
    /// Tap sur un tampon fourni (tests, simulation).
    pub fn from_buffer(buffer: Arc<Mutex<Vec<f32>>>, sample_rate: u32) -> Self {
        Self {
            buffer,
            sample_rate,
        }
    }

    /// Échantillons mono capturés à partir de `offset`.
    pub fn read_from(&self, offset: usize) -> Vec<f32> {
        let b = self.buffer.lock().unwrap();
        b.get(offset..).map(<[f32]>::to_vec).unwrap_or_default()
    }
}

impl Recorder {
    /// Démarre l'enregistrement sur le micro par défaut.
    pub fn start() -> Result<Self> {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32>>(1);
        let level = Arc::new(AtomicU32::new(0));
        let level_cb = level.clone();
        let buffer = Arc::new(Mutex::new(Vec::<f32>::with_capacity(48_000 * 30)));
        let buffer_thread = buffer.clone();

        let handle = std::thread::Builder::new()
            .name("vokal-audio".into())
            .spawn(move || -> Result<Recording> {
                let buffer = buffer_thread;
                let setup = (|| -> Result<(cpal::Stream, u32)> {
                    let device = cpal::default_host()
                        .default_input_device()
                        .ok_or_else(|| anyhow!("Aucun micro détecté"))?;
                    let supported = device
                        .default_input_config()
                        .context("Configuration du micro illisible")?;
                    let format = supported.sample_format();
                    let config: cpal::StreamConfig = supported.into();
                    let rate = config.sample_rate;
                    let b = buffer.clone();
                    let l = level_cb.clone();
                    let stream = match format {
                        SampleFormat::F32 => build::<f32>(&device, config, b, l)?,
                        SampleFormat::I16 => build::<i16>(&device, config, b, l)?,
                        SampleFormat::I32 => build::<i32>(&device, config, b, l)?,
                        SampleFormat::U16 => build::<u16>(&device, config, b, l)?,
                        f => return Err(anyhow!("Format audio non géré : {f:?}")),
                    };
                    stream.play().context("Impossible de démarrer le micro")?;
                    Ok((stream, rate))
                })();

                let (stream, sample_rate) = match setup {
                    Ok(v) => {
                        let _ = ready_tx.send(Ok(v.1));
                        v
                    }
                    Err(e) => {
                        let msg = format!("{e:#}");
                        let _ = ready_tx.send(Err(e));
                        return Err(anyhow!(msg));
                    }
                };

                let _ = stop_rx.recv(); // attend stop() (ou l'abandon du Recorder)
                drop(stream);
                let samples = buffer.lock().unwrap().clone();
                Ok(Recording {
                    samples,
                    sample_rate,
                })
            })?;

        let sample_rate = ready_rx
            .recv()
            .map_err(|_| anyhow!("Le thread audio s'est arrêté"))??;
        Ok(Self {
            stop_tx,
            handle,
            level,
            tap: AudioTap {
                buffer,
                sample_rate,
            },
        })
    }

    /// Niveau sonore instantané (RMS du dernier bloc), pour l'affichage.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    pub fn tap(&self) -> AudioTap {
        self.tap.clone()
    }

    /// Arrête l'enregistrement et renvoie l'audio capturé.
    pub fn stop(self) -> Result<Recording> {
        let _ = self.stop_tx.send(());
        self.handle
            .join()
            .map_err(|_| anyhow!("Le thread audio a paniqué"))?
    }
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    buffer: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let stream = device.build_input_stream::<T, _, _>(
        config,
        move |data: &[T], _| {
            let mut mono = Vec::with_capacity(data.len() / channels);
            for frame in data.chunks(channels) {
                let sum: f32 = frame.iter().map(|&s| s.to_sample::<f32>()).sum();
                mono.push(sum / channels as f32);
            }
            level.store(rms(&mono).to_bits(), Ordering::Relaxed);
            if let Ok(mut b) = buffer.lock() {
                b.extend_from_slice(&mono);
            }
        },
        |e| tracing::error!("Erreur du flux audio : {e}"),
        None,
    )?;
    Ok(stream)
}

/// Rééchantillonnage haute qualité (FFT) d'un signal mono.
pub fn resample(input: &[f32], from: u32, to: u32) -> Result<Vec<f32>> {
    use rubato::audioadapter_buffers::direct::InterleavedSlice;
    use rubato::{Fft, FixedSync, Resampler};

    if from == to || input.is_empty() {
        return Ok(input.to_vec());
    }
    let mut resampler = Fft::<f32>::new(from as usize, to as usize, 1024, 1, FixedSync::Both)?;
    let adapter = InterleavedSlice::new(input, 1, input.len())?;
    let out = resampler.process_all(&adapter, input.len(), None)?;
    Ok(out.take_data())
}
