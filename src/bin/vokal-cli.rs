//! Outil de test en ligne de commande : enregistre le micro puis transcrit.
//!
//!   vokal-cli [SECONDES] [--lang fr|en|auto] [--model turbo-q5|turbo]
//!             [--vocab "Mot1,Mot2"] [--repeat N] [--file audio.wav]
//!   vokal-cli --mics      (liste les micros)

use std::io::Write;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use vokal::audio::{Recorder, Recording};
use vokal::models::{self, Asset, WhisperModel};
use vokal::postprocess;
use vokal::transcriber::{Options, Transcriber};

struct Args {
    seconds: f32,
    language: Option<String>,
    model: WhisperModel,
    vocabulary: Vec<String>,
    repeat: usize,
    file: Option<String>,
    live: bool,
    rewrite: Option<String>,
    /// Avec --live : libère le modèle après N s, puis rejoue la dictée.
    idle: Option<f32>,
}

fn parse_args() -> Result<Args> {
    let mut args = Args {
        seconds: 5.0,
        language: Some("fr".into()),
        model: WhisperModel::default(),
        vocabulary: vec![],
        repeat: 1,
        file: None,
        live: false,
        rewrite: None,
        idle: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--lang" => {
                let l = it.next().unwrap_or_default();
                args.language = (l != "auto").then_some(l);
            }
            "--model" => {
                let id = it.next().unwrap_or_default();
                match WhisperModel::from_id(&id) {
                    Some(m) => args.model = m,
                    None => bail!("Modèle inconnu « {id} » (turbo-q5 | turbo)"),
                }
            }
            "--vocab" => {
                args.vocabulary = it
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "--file" => args.file = it.next(),
            "--live" => args.live = true,
            "--rewrite" => args.rewrite = Some(vokal::enhance::DEFAULT_MODEL.into()),
            "--idle" => args.idle = it.next().and_then(|n| n.parse().ok()),
            "--repeat" => args.repeat = it.next().and_then(|n| n.parse().ok()).unwrap_or(1),
            "-h" | "--help" => {
                println!(
                    "vokal-cli [SECONDES] [--lang fr|en|auto] [--model turbo-q5|turbo] [--vocab \"A,B\"] [--repeat N]"
                );
                std::process::exit(0);
            }
            s => match s.trim_end_matches('s').parse::<f32>() {
                Ok(n) if n > 0.0 => args.seconds = n,
                _ => bail!("Argument inconnu : {s}"),
            },
        }
    }
    Ok(args)
}

fn download(asset: &Asset) -> Result<std::path::PathBuf> {
    if asset.is_installed() {
        return Ok(asset.path());
    }
    println!("⬇  {} ({})", asset.label, asset.file);
    let mut last = Instant::now() - Duration::from_secs(1);
    let path = asset.ensure(|got, total| {
        if last.elapsed() >= Duration::from_millis(200) || got == total {
            last = Instant::now();
            let mb = got as f64 / 1e6;
            if total > 0 {
                print!(
                    "\r   {:5.1} % — {mb:.0} / {:.0} Mo   ",
                    got as f64 * 100.0 / total as f64,
                    total as f64 / 1e6
                );
            } else {
                print!("\r   {mb:.0} Mo   ");
            }
            let _ = std::io::stdout().flush();
        }
    })?;
    println!("\n   ✓ {}", path.display());
    Ok(path)
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();
    if std::env::args().any(|a| a == "--mics") {
        for d in vokal::audio::input_devices() {
            println!("{}\t{}", d.name, d.id);
        }
        return Ok(());
    }
    let args = parse_args()?;

    if args.live {
        let Some(path) = args.file.clone() else {
            bail!("--live nécessite --file");
        };
        return simulate_live(&path, &args);
    }

    let model_path = download(&args.model.asset())?;
    let vad_path = download(&models::VAD)?;

    let t = Instant::now();
    let mut transcriber = Transcriber::new(&model_path, &vad_path)?;
    let load = t.elapsed();
    let t = Instant::now();
    transcriber.warm_up()?;
    println!(
        "✓ Modèle chargé en {:.1} s (préchauffage {:.1} s)",
        load.as_secs_f32(),
        t.elapsed().as_secs_f32()
    );

    let opts = Options {
        language: args.language.clone(),
        vocabulary: args.vocabulary.clone(),
        ..Default::default()
    };

    for i in 0..args.repeat {
        if args.repeat > 1 {
            println!("\n── Essai {}/{} ──", i + 1, args.repeat);
        }
        let recording = if let Some(path) = &args.file {
            read_wav(path)?
        } else {
            record(args.seconds)?
        };
        println!(
            "   ⏹  {:.1} s d'audio à {} Hz (RMS {:.4})",
            recording.duration_secs(),
            recording.sample_rate,
            recording.rms()
        );
        let t = Instant::now();
        let audio = recording.to_whisper()?;
        let resample = t.elapsed();
        let t = Instant::now();
        let raw = transcriber.transcribe(&audio, &opts)?;
        let whisper = t.elapsed();
        let text = postprocess::clean(&raw.text, &[]);

        println!(
            "⏱  rééchantillonnage {} ms · VAD + Whisper {} ms · parole détectée {:.1} s",
            resample.as_millis(),
            whisper.as_millis(),
            raw.speech_secs
        );
        if raw.text.trim() != text {
            println!("   brut : {:?}", raw.text.trim());
        }
        if text.is_empty() {
            println!("∅  (aucune parole détectée)");
        } else {
            println!("📝 {text}");
        }
    }
    Ok(())
}

fn record(seconds: f32) -> Result<Recording> {
    println!("🎙  Parle maintenant ({seconds} s)…");
    let recorder = Recorder::start(None)?;
    let start = Instant::now();
    while start.elapsed().as_secs_f32() < seconds {
        let level = (recorder.level() * 300.0).min(30.0) as usize;
        print!(
            "\r   {:4.1} s  {:<30}",
            start.elapsed().as_secs_f32(),
            "█".repeat(level)
        );
        let _ = std::io::stdout().flush();
        std::thread::sleep(Duration::from_millis(50));
    }
    print!("\r{:50}\r", "");
    recorder.stop()
}

/// Lit un WAV (n'importe quelle fréquence, mixé en mono).
fn read_wav(path: &str) -> Result<Recording> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max))
                .collect::<Result<_, _>>()?
        }
    };
    let ch = spec.channels as usize;
    let samples = interleaved
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect();
    Ok(Recording {
        samples,
        sample_rate: spec.sample_rate,
    })
}

/// Rejoue un fichier en temps réel à travers le moteur de l'app (découpage
/// aux pauses + aperçu), comme si l'utilisateur parlait.
fn simulate_live(path: &str, args: &Args) -> Result<()> {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use vokal::audio::AudioTap;
    use vokal::engine::{Engine, EngineEvent};

    let (tx, rx) = mpsc::channel();
    let idle = args.idle.map(Duration::from_secs_f32);
    let engine = Engine::spawn(args.model, idle, move |e| {
        let _ = tx.send(e);
    });
    for e in rx.iter() {
        match e {
            EngineEvent::Ready => break,
            EngineEvent::Error(m) => bail!(m),
            _ => {}
        }
    }

    let rounds = if idle.is_some() { 2 } else { 1 };
    for round in 0..rounds {
        if round > 0 {
            println!("\n💾 mémoire avant veille : {} Mo", rss_mb());
            for e in rx.iter() {
                if let EngineEvent::Unloaded = e {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(500));
            println!("💤 modèle libéré — mémoire : {} Mo\n", rss_mb());
        }
        let recording = read_wav(path)?;
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let opts = Options {
            language: args.language.clone(),
            vocabulary: args.vocabulary.clone(),
            rewrite_model: args.rewrite.clone(),
            ..Default::default()
        };
        engine.start(
            AudioTap::from_buffer(buffer.clone(), recording.sample_rate),
            opts,
            true,
        );

        let start = Instant::now();
        let block = (recording.sample_rate / 20) as usize; // 50 ms
        for chunk in recording.samples.chunks(block) {
            buffer.lock().unwrap().extend_from_slice(chunk);
            std::thread::sleep(Duration::from_millis(50));
            while let Ok(e) = rx.try_recv() {
                if let EngineEvent::Preview {
                    committed,
                    tentative,
                } = e
                {
                    println!(
                        "[{:5.1} s] ✔ {committed}\n          … {tentative}",
                        start.elapsed().as_secs_f32()
                    );
                }
            }
        }
        let t = Instant::now();
        engine.finish(recording);
        for e in rx.iter() {
            match e {
                EngineEvent::Transcribed { text, .. } => {
                    println!(
                        "\n⏱  texte final {} ms après la fin\n📝 {text}",
                        t.elapsed().as_millis()
                    );
                    break;
                }
                EngineEvent::Error(m) => bail!(m),
                EngineEvent::Loading => println!("   (rechargement du modèle…)"),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Mémoire résidente du processus, en Mo.
fn rss_mb() -> u64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .map_or(0, |kb| kb / 1024)
}
