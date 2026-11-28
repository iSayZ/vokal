//! Catalogue et téléchargement des modèles (Whisper + détecteur de voix).
//!
//! Les fichiers viennent de Hugging Face. L'intégrité est vérifiée avec le
//! SHA-256 publié par Hugging Face (en-tête `x-linked-etag` des fichiers LFS).

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::paths;

/// Un fichier de modèle téléchargeable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    pub file: &'static str,
    pub url: &'static str,
    pub label: &'static str,
}

/// Modèles Whisper proposés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhisperModel {
    /// large-v3-turbo quantifié q5_0 (~550 Mo) — défaut.
    #[default]
    TurboQ5,
    /// large-v3-turbo complet (~1,6 Go) — un peu plus précis.
    Turbo,
}

impl WhisperModel {
    pub const ALL: [WhisperModel; 2] = [WhisperModel::TurboQ5, WhisperModel::Turbo];

    pub fn asset(self) -> Asset {
        match self {
            WhisperModel::TurboQ5 => Asset {
                file: "ggml-large-v3-turbo-q5_0.bin",
                url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
                label: "Turbo compressé (550 Mo)",
            },
            WhisperModel::Turbo => Asset {
                file: "ggml-large-v3-turbo.bin",
                url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
                label: "Turbo complet (1,6 Go)",
            },
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            WhisperModel::TurboQ5 => "turbo-q5",
            WhisperModel::Turbo => "turbo",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }
}

/// Détecteur de voix Silero (~1 Mo), utilisé avant Whisper.
pub const VAD: Asset = Asset {
    file: "ggml-silero-v5.1.2.bin",
    url: "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin",
    label: "Détecteur de voix",
};

impl Asset {
    pub fn path(&self) -> PathBuf {
        paths::models_dir().join(self.file)
    }

    pub fn is_installed(&self) -> bool {
        self.path().is_file()
    }

    /// Renvoie le chemin du fichier, en le téléchargeant si besoin.
    /// `progress(octets_reçus, total)` est appelé régulièrement.
    pub fn ensure(&self, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
        let dest = self.path();
        if dest.is_file() {
            return Ok(dest);
        }
        fs::create_dir_all(paths::models_dir())?;
        tracing::info!("Téléchargement de {} depuis {}", self.file, self.url);

        // 1) Requête sans suivre la redirection pour lire le SHA-256 publié.
        let probe: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .build()
            .into();
        let head = probe
            .get(self.url)
            .call()
            .with_context(|| format!("Impossible de joindre {}", self.url))?;
        let header = |name: &str| {
            head.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim_matches('"').to_string())
        };
        let expected_sha = header("x-linked-etag").filter(|s| s.len() == 64);
        let target = header("location").unwrap_or_else(|| self.url.to_string());
        drop(head);

        // 2) Téléchargement réel vers un fichier .part.
        let mut resp = ureq::get(&target)
            .call()
            .with_context(|| format!("Échec du téléchargement de {}", self.file))?;
        let total = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);

        let part = dest.with_extension("part");
        let mut out = BufWriter::new(File::create(&part)?);
        let mut reader = resp.body_mut().as_reader();
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut received = 0u64;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            received += n as u64;
            progress(received, total);
        }
        out.flush()?;
        drop(out);

        if total > 0 && received != total {
            let _ = fs::remove_file(&part);
            bail!("Téléchargement incomplet ({received}/{total} octets)");
        }
        let sha = hex::encode(hasher.finalize());
        match expected_sha {
            Some(exp) if exp != sha => {
                let _ = fs::remove_file(&part);
                bail!("Fichier corrompu (SHA-256 {sha}, attendu {exp})");
            }
            Some(_) => tracing::info!("SHA-256 vérifié pour {}", self.file),
            None => tracing::warn!(
                "SHA-256 non publié pour {}, vérification ignorée",
                self.file
            ),
        }
        fs::rename(&part, &dest)?;
        Ok(dest)
    }
}
