//! Fenêtres WebKit de Vokal : réglages (ui/settings.html) et assistant de
//! premier lancement (ui/onboarding.html).
//!
//! La page envoie des messages JSON via `window.ipc.postMessage` ; l'app lui
//! répond en appelant `window.vokal.<fonction>(données)`.

use anyhow::Result;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use serde::Deserialize;
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::platform::macos::WindowBuilderExtMacOS;
use tao::window::{Window, WindowBuilder, WindowId};
use vokal::config::Config;
use vokal::dictionary::Dictionary;
use wry::{WebView, WebViewBuilder};

/// Page affichée dans une fenêtre.
pub struct Page {
    html: &'static str,
    title: &'static str,
    size: (f64, f64),
    /// `None` = taille fixe.
    min_size: Option<(f64, f64)>,
    /// Contenu sous la barre de titre (fenêtre « plein cadre »).
    full_size: bool,
}

pub const SETTINGS: Page = Page {
    html: include_str!("../ui/settings.html"),
    title: "Réglages de Vokal",
    size: (800.0, 600.0),
    min_size: Some((680.0, 480.0)),
    full_size: false,
};

pub const ONBOARDING: Page = Page {
    html: include_str!("../ui/onboarding.html"),
    title: "Bienvenue dans Vokal",
    size: (720.0, 580.0),
    min_size: None,
    full_size: true,
};

/// Message reçu de la page.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Ready,
    Config {
        config: Config,
    },
    Dictionary {
        dictionary: Dictionary,
    },
    Open {
        what: String,
    },
    /// Copier un texte de l'historique.
    Copy {
        text: String,
    },
    HistoryDelete {
        at: u64,
    },
    HistoryClear,
    /// Assistant : demander l'accès au micro.
    RequestMicrophone,
    /// Assistant : choisir la touche de dictée.
    Hotkey {
        id: String,
    },
    /// Assistant terminé.
    Finish {
        launch_at_login: bool,
    },
    /// Réglages : relancer l'assistant.
    Onboarding,
    /// Réglages : état d'Ollama (vérification périodique).
    OllamaStatus,
    /// Réglages : télécharger un modèle dans Ollama.
    OllamaPull {
        model: String,
    },
    /// Réglages : supprimer un modèle d'Ollama.
    OllamaDelete {
        model: String,
    },
}

pub struct SettingsWindow {
    window: Window,
    webview: WebView,
}

impl SettingsWindow {
    pub fn open<T>(
        target: &EventLoopWindowTarget<T>,
        page: Page,
        on_message: impl Fn(Message) + 'static,
    ) -> Result<Self> {
        const fn size(s: (f64, f64)) -> LogicalSize<f64> {
            LogicalSize::new(s.0, s.1)
        }
        let mut builder = WindowBuilder::new()
            .with_title(page.title)
            .with_inner_size(size(page.size))
            .with_visible(false);
        builder = match page.min_size {
            Some(m) => builder.with_min_inner_size(size(m)),
            None => builder.with_resizable(false),
        };
        if page.full_size {
            builder = builder
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_fullsize_content_view(true);
        }
        let window = builder.build(target)?;
        let (w, h) = page.size;
        if let Some(m) = window.current_monitor() {
            let scale = m.scale_factor();
            let ms = m.size().to_logical::<f64>(scale);
            let mp = m.position().to_logical::<f64>(scale);
            window.set_outer_position(LogicalPosition::new(
                mp.x + (ms.width - w) / 2.0,
                mp.y + (ms.height - h) / 2.5,
            ));
        }

        let webview = WebViewBuilder::new()
            .with_html(page.html)
            .with_devtools(cfg!(debug_assertions))
            .with_ipc_handler(
                move |req| match serde_json::from_str::<Message>(req.body()) {
                    Ok(m) => on_message(m),
                    Err(e) => tracing::warn!("Message de la page invalide : {e}"),
                },
            )
            .build(&window)?;

        let s = Self { window, webview };
        s.window.set_visible(true);
        s.focus();
        Ok(s)
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Met la fenêtre au premier plan (l'app n'a pas d'icône dans le Dock).
    pub fn focus(&self) {
        if let Some(mtm) = MainThreadMarker::new() {
            #[allow(deprecated)]
            NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        }
        self.window.set_focus();
    }

    /// Appelle `window.vokal.<func>(arg)` dans la page.
    pub fn call(&self, func: &str, arg: &serde_json::Value) {
        let js = format!("window.vokal && window.vokal.{func}({arg});");
        if let Err(e) = self.webview.evaluate_script(&js) {
            tracing::warn!("Page : {e}");
        }
    }
}
