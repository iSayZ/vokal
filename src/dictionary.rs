//! Dictionnaire personnel : `~/Library/Application Support/Vokal/dictionary.toml`.
//!
//! - `vocabulary` : mots que Whisper doit connaître (noms propres, jargon) ;
//!   ils lui sont donnés comme contexte.
//! - `replacements` : corrections appliquées au texte final.
//!
//! Le fichier est modifiable dans les réglages ou à la main ; il est relu
//! automatiquement s'il change.

use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dictionary {
    pub vocabulary: Vec<String>,
    pub replacements: Vec<Rule>,
}

const HEADER: &str = "\
# Dictionnaire de Vokal — modifiable ici ou dans Réglages › Dictionnaire.
#
# vocabulary : mots que Vokal doit savoir écrire (noms propres, marques, jargon).
# replacements : corrections appliquées après la transcription
#                (sans tenir compte des majuscules, en mots entiers).

";

impl Dictionary {
    pub fn path() -> PathBuf {
        paths::data_dir().join("dictionary.toml")
    }

    pub fn load() -> Self {
        match fs::read_to_string(Self::path()) {
            Ok(s) => toml::from_str(&s).unwrap_or_else(|e| {
                tracing::warn!("dictionary.toml illisible : {e}");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let _ = fs::create_dir_all(paths::data_dir());
        match toml::to_string_pretty(&self.normalized()) {
            Ok(body) => {
                if let Err(e) = fs::write(Self::path(), format!("{HEADER}{body}")) {
                    tracing::error!("Écriture du dictionnaire : {e}");
                }
            }
            Err(e) => tracing::error!("Sérialisation du dictionnaire : {e}"),
        }
    }

    /// Sans entrées vides ni doublons de vocabulaire.
    pub fn normalized(&self) -> Self {
        let mut vocabulary: Vec<String> = Vec::new();
        for w in &self.vocabulary {
            let w = w.trim();
            if !w.is_empty() && !vocabulary.iter().any(|v| v.eq_ignore_ascii_case(w)) {
                vocabulary.push(w.to_string());
            }
        }
        let replacements = self
            .replacements
            .iter()
            .filter(|r| !r.from.trim().is_empty())
            .map(|r| Rule {
                from: r.from.trim().to_string(),
                to: r.to.clone(),
            })
            .collect();
        Self {
            vocabulary,
            replacements,
        }
    }

    pub fn pairs(&self) -> Vec<(String, String)> {
        self.replacements
            .iter()
            .map(|r| (r.from.clone(), r.to.clone()))
            .collect()
    }
}

/// Détecte les modifications du fichier (date de modification).
#[derive(Default)]
pub struct Watcher {
    seen: Option<SystemTime>,
}

impl Watcher {
    fn mtime() -> Option<SystemTime> {
        fs::metadata(Dictionary::path())
            .and_then(|m| m.modified())
            .ok()
    }

    /// Mémorise l'état actuel du fichier (après une sauvegarde par l'app).
    pub fn mark(&mut self) {
        self.seen = Self::mtime();
    }

    /// Vrai si le fichier a changé depuis le dernier appel.
    pub fn changed(&mut self) -> bool {
        let now = Self::mtime();
        if now != self.seen {
            self.seen = now;
            true
        } else {
            false
        }
    }
}
