//! Historique des dernières dictées (désactivé par défaut) :
//! `~/Library/Application Support/Vokal/history.json`.
//!
//! Seules les `max` dernières dictées sont gardées ; désactiver l'historique
//! efface le fichier.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::paths;

/// Tailles proposées dans les réglages.
pub const SIZES: &[u32] = &[10, 25, 50, 100, 250];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    /// Date en secondes depuis 1970 (sert aussi d'identifiant).
    pub at: u64,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct History {
    /// Du plus récent au plus ancien.
    pub entries: Vec<Entry>,
}

impl History {
    pub fn path() -> PathBuf {
        paths::data_dir().join("history.json")
    }

    pub fn load() -> Self {
        let entries = fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { entries }
    }

    fn save(&self) {
        let _ = fs::create_dir_all(paths::data_dir());
        match serde_json::to_string_pretty(&self.entries) {
            Ok(s) => {
                if let Err(e) = fs::write(Self::path(), s) {
                    tracing::error!("Écriture de l'historique : {e}");
                }
            }
            Err(e) => tracing::error!("Sérialisation de l'historique : {e}"),
        }
    }

    /// Ajoute une dictée en tête et supprime les plus anciennes au-delà de `max`.
    pub fn push(&mut self, text: &str, max: usize) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        self.insert(now, text, max);
        self.save();
    }

    fn insert(&mut self, now: u64, text: &str, max: usize) {
        // Identifiant unique même pour deux dictées dans la même seconde.
        let at = self.entries.first().map_or(now, |e| now.max(e.at + 1));
        self.entries.insert(
            0,
            Entry {
                at,
                text: text.to_string(),
            },
        );
        self.entries.truncate(max);
    }

    /// Réduit à `max` entrées (après un changement de réglage).
    pub fn trim(&mut self, max: usize) {
        if self.entries.len() > max {
            self.entries.truncate(max);
            self.save();
        }
    }

    pub fn remove(&mut self, at: u64) {
        self.entries.retain(|e| e.at != at);
        self.save();
    }

    /// Vide l'historique et supprime le fichier.
    pub fn clear(&mut self) {
        self.entries.clear();
        let _ = fs::remove_file(Self::path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_latest_with_unique_ids() {
        let mut h = History::default();
        for i in 0..5 {
            h.insert(1000, &format!("dictée {i}"), 3);
        }
        assert_eq!(h.entries.len(), 3);
        assert_eq!(h.entries[0].text, "dictée 4");
        assert_eq!(h.entries[2].text, "dictée 2");
        let ids: Vec<u64> = h.entries.iter().map(|e| e.at).collect();
        assert_eq!(ids, vec![1004, 1003, 1002]);
    }
}
