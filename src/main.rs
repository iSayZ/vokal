mod icon;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};
use vokal::app::{Controller, Status};
use vokal::engine::{Engine, EngineEvent};
use vokal::hotkey::{self, KeyEvent, TapShared};
use vokal::models::WhisperModel;
use vokal::permissions;
use vokal::transcriber::Options;

/// Événements envoyés à la boucle principale depuis les autres threads.
#[derive(Debug)]
enum AppEvent {
    Menu(MenuEvent),
    Key(KeyEvent),
    Engine(EngineEvent),
}

/// Intervalle de vérification de l'autorisation d'accessibilité.
const PERMISSION_POLL: Duration = Duration::from_secs(2);

fn sender(proxy: &EventLoopProxy<AppEvent>) -> impl Fn(AppEvent) + Send + Sync + 'static {
    let proxy = Mutex::new(proxy.clone());
    move |e| {
        let _ = proxy.lock().unwrap().send_event(e);
    }
}

fn status_text(status: &Status) -> String {
    match status {
        Status::Starting => "Démarrage…".into(),
        Status::Downloading { label, progress } => {
            format!("Téléchargement — {label} : {:.0} %", progress * 100.0)
        }
        Status::Loading => "Chargement du modèle…".into(),
        Status::NeedsAccessibility => "⚠ Autorisation d'accessibilité requise".into(),
        Status::Ready => "Prêt — ⌥ droite pour dicter".into(),
        Status::Recording => "● Enregistrement… (Échap pour annuler)".into(),
        Status::Transcribing => "Transcription…".into(),
        Status::Error(e) => format!("⚠ {e}"),
    }
}

/// Logs dans le terminal si lancé depuis un terminal, sinon dans
/// `~/Library/Logs/Vokal/vokal.log`.
fn init_logging() {
    use std::io::IsTerminal;
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info".into());
    let builder = tracing_subscriber::fmt()
        .with_target(false)
        .with_env_filter(filter);
    if std::io::stderr().is_terminal() {
        builder.init();
        return;
    }
    let dir = dirs::home_dir()
        .unwrap_or_default()
        .join("Library/Logs/Vokal");
    let _ = std::fs::create_dir_all(&dir);
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("vokal.log"))
    {
        Ok(file) => builder.with_ansi(false).with_writer(Mutex::new(file)).init(),
        Err(_) => builder.init(),
    }
}

fn main() -> Result<()> {
    init_logging();
    tracing::info!("Démarrage de Vokal v{}", env!("CARGO_PKG_VERSION"));

    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    // Pas d'icône dans le Dock : app de barre des menus uniquement.
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    let proxy = event_loop.create_proxy();

    let send = Arc::new(sender(&proxy));
    {
        let send = send.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e| send(AppEvent::Menu(e)))));
    }

    // Chargement du modèle en arrière-plan dès le démarrage.
    let engine = {
        let send = send.clone();
        Engine::spawn(WhisperModel::default(), move |e| send(AppEvent::Engine(e)))
    };
    let shared = TapShared::default();
    let mut controller = Controller::new(
        shared.clone(),
        engine,
        Options {
            language: Some("fr".into()),
            vocabulary: vec![],
        },
    );

    // Menu.
    let status_item = MenuItem::new(status_text(&Status::Starting), false, None);
    let permissions_item = MenuItem::new("Ouvrir les réglages d'accessibilité…", true, None);
    let mic_item = MenuItem::new("Ouvrir les réglages du micro…", true, None);
    let quit_item = MenuItem::new("Quitter Vokal", true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &permissions_item,
        &mic_item,
        &PredefinedMenuItem::separator(),
        &MenuItem::new(format!("Vokal {}", env!("CARGO_PKG_VERSION")), false, None),
        &quit_item,
    ])?;

    let mut tray: Option<TrayIcon> = None;
    let mut tap_running = false;
    let mut last_status = Status::Starting;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            // L'icône doit être créée une fois la boucle AppKit démarrée.
            Event::NewEvents(StartCause::Init) => {
                match TrayIconBuilder::new()
                    .with_menu(Box::new(menu.clone()))
                    .with_icon_templated(icon::idle())
                    .with_tooltip("Vokal")
                    .build()
                {
                    Ok(t) => tray = Some(t),
                    Err(e) => {
                        tracing::error!("Impossible de créer l'icône : {e}");
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }
                // Demande l'autorisation (boîte de dialogue macOS) si elle manque.
                permissions::accessibility_granted(true);
            }
            Event::UserEvent(AppEvent::Key(k)) => controller.on_key(k),
            Event::UserEvent(AppEvent::Engine(e)) => controller.on_engine(e),
            Event::UserEvent(AppEvent::Menu(e)) => {
                if e.id == quit_item.id() {
                    tray.take();
                    *control_flow = ControlFlow::Exit;
                    return;
                } else if e.id == permissions_item.id() {
                    permissions::open_accessibility_settings();
                } else if e.id == mic_item.id() {
                    permissions::open_microphone_settings();
                }
            }
            _ => {}
        }

        // Démarre l'écoute clavier dès que l'autorisation est accordée.
        if !tap_running && permissions::accessibility_granted(false) {
            let send = send.clone();
            match hotkey::spawn(shared.clone(), move |k| send(AppEvent::Key(k))) {
                Ok(()) => {
                    tracing::info!("Écoute de ⌥ droite active");
                    tap_running = true;
                }
                Err(e) => tracing::warn!("{e:#}"),
            }
        }
        controller.set_accessibility(tap_running);
        if !tap_running {
            *control_flow = ControlFlow::WaitUntil(Instant::now() + PERMISSION_POLL);
        }

        // Met à jour l'interface si l'état a changé.
        let status = controller.status();
        if status != last_status {
            status_item.set_text(status_text(&status));
            if let Some(t) = &tray {
                let title = match status {
                    Status::Recording => Some("●"),
                    Status::Transcribing => Some("…"),
                    _ => None,
                };
                t.set_title(title);
            }
            last_status = status;
        }
    });
}
