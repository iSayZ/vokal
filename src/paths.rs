//! Emplacements des fichiers de l'application.

use std::path::PathBuf;

/// `~/Library/Application Support/Vokal`
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Vokal")
}

/// `~/Library/Application Support/Vokal/models`
pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}
