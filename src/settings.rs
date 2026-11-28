//! Fenêtre de réglages : page HTML (ui/settings.html) dans une vue WebKit.
//!
//! La page envoie des messages JSON via `window.ipc.postMessage` ; l'app lui
//! répond en appelant `window.vokal.<fonction>(données)`.

use anyhow::Result;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use serde::Deserialize;
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use vokal::config::Config;
use vokal::dictionary::Dictionary;
use wry::{WebView, WebViewBuilder};

const HTML: &str = include_str!("../ui/settings.html");
const SIZE: (f64, f64) = (800.0, 600.0);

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
}

pub struct SettingsWindow {
    window: Window,
    webview: WebView,
}

impl SettingsWindow {
    pub fn open<T>(
        target: &EventLoopWindowTarget<T>,
        on_message: impl Fn(Message) + 'static,
    ) -> Result<Self> {
        let window = WindowBuilder::new()
            .with_title("Réglages de Vokal")
            .with_inner_size(LogicalSize::new(SIZE.0, SIZE.1))
            .with_min_inner_size(LogicalSize::new(680.0, 480.0))
            .with_visible(false)
            .build(target)?;
        if let Some(m) = window.current_monitor() {
            let scale = m.scale_factor();
            let ms = m.size().to_logical::<f64>(scale);
            let mp = m.position().to_logical::<f64>(scale);
            window.set_outer_position(LogicalPosition::new(
                mp.x + (ms.width - SIZE.0) / 2.0,
                mp.y + (ms.height - SIZE.1) / 2.5,
            ));
        }

        let webview = WebViewBuilder::new()
            .with_html(HTML)
            .with_devtools(cfg!(debug_assertions))
            .with_ipc_handler(
                move |req| match serde_json::from_str::<Message>(req.body()) {
                    Ok(m) => on_message(m),
                    Err(e) => tracing::warn!("Message des réglages invalide : {e}"),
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
            tracing::warn!("Réglages : {e}");
        }
    }
}
