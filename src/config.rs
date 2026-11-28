//! Réglages persistants : `~/Library/Application Support/Vokal/config.toml`.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::app::ActivationMode;
use crate::hotkey::Hotkey;
use crate::models::WhisperModel;
use crate::paths;

/// Langues proposées dans le menu : (code, libellé). `auto` = détection.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("fr", "Français"),
    ("en", "Anglais"),
    ("es", "Espagnol"),
    ("de", "Allemand"),
    ("it", "Italien"),
    ("auto", "Détection automatique"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Code langue ou « auto ».
    pub language: String,
    /// Identifiant du modèle (« turbo-q5 », « turbo »).
    pub model: String,
    /// « both », « hold » ou « toggle ».
    pub activation: String,
    /// Touche de dictée (voir `Hotkey::id`).
    pub hotkey: String,
    /// Identifiant du micro, vide = micro du système.
    pub microphone: String,
    /// Libère le modèle de la mémoire après ce nombre de minutes sans
    /// dictée (0 = jamais). Il se recharge au début de la dictée suivante.
    pub unload_after_min: u32,
    /// Garder les dernières dictées (désactivé par défaut).
    pub history: bool,
    /// Nombre de dictées gardées ; les plus anciennes sont supprimées.
    pub history_max: u32,
    /// Aperçu du texte dans la fenêtre flottante pendant la dictée.
    pub live_preview: bool,
    pub sounds: bool,
    /// Lancer Vokal à l'ouverture de session.
    pub launch_at_login: bool,
    /// Reformuler le texte avec une IA locale (Ollama).
    pub ai_rewrite: bool,
    /// Modèle Ollama utilisé pour la reformulation.
    pub ai_model: String,
    /// Assistant de premier lancement terminé (ou fermé).
    pub onboarding_done: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: "fr".into(),
            model: WhisperModel::default().id().into(),
            activation: "both".into(),
            hotkey: Hotkey::default().id().into(),
            microphone: String::new(),
            unload_after_min: 15,
            history: false,
            history_max: 50,
            live_preview: true,
            sounds: true,
            launch_at_login: false,
            ai_rewrite: false,
            ai_model: crate::enhance::DEFAULT_MODEL.into(),
            onboarding_done: false,
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        paths::data_dir().join("config.toml")
    }

    /// Charge la config (valeurs par défaut si absente ou illisible).
    pub fn load() -> Self {
        match fs::read_to_string(Self::path()) {
            Ok(s) => toml::from_str(&s).unwrap_or_else(|e| {
                tracing::warn!("config.toml illisible ({e}), valeurs par défaut");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let _ = fs::create_dir_all(paths::data_dir());
        match toml::to_string_pretty(self) {
            Ok(s) => {
                if let Err(e) = fs::write(Self::path(), s) {
                    tracing::error!("Écriture de config.toml : {e}");
                }
            }
            Err(e) => tracing::error!("Sérialisation de la config : {e}"),
        }
    }

    pub fn whisper_model(&self) -> WhisperModel {
        WhisperModel::from_id(&self.model).unwrap_or_default()
    }

    pub fn language_code(&self) -> Option<String> {
        (self.language != "auto").then(|| self.language.clone())
    }

    pub fn rewrite_model(&self) -> Option<String> {
        self.ai_rewrite.then(|| self.ai_model.clone())
    }

    pub fn hotkey(&self) -> Hotkey {
        Hotkey::from_id(&self.hotkey).unwrap_or_default()
    }

    pub fn microphone(&self) -> Option<String> {
        (!self.microphone.is_empty()).then(|| self.microphone.clone())
    }

    pub fn unload_after(&self) -> Option<std::time::Duration> {
        (self.unload_after_min > 0)
            .then(|| std::time::Duration::from_secs(u64::from(self.unload_after_min) * 60))
    }

    pub fn activation_mode(&self) -> ActivationMode {
        match self.activation.as_str() {
            "hold" => ActivationMode::Hold,
            "toggle" => ActivationMode::Toggle,
            _ => ActivationMode::Both,
        }
    }
}

impl ActivationMode {
    pub const ALL: [ActivationMode; 3] = [
        ActivationMode::Both,
        ActivationMode::Hold,
        ActivationMode::Toggle,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ActivationMode::Both => "both",
            ActivationMode::Hold => "hold",
            ActivationMode::Toggle => "toggle",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ActivationMode::Both => "Les deux (court = basculer, long = maintenir)",
            ActivationMode::Hold => "Maintenir uniquement",
            ActivationMode::Toggle => "Basculer uniquement",
        }
    }
}
