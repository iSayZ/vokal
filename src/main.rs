mod icon;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use objc2::MainThreadMarker;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{TrayIcon, TrayIconBuilder};
use vokal::app::{ActivationMode, Controller, Status};
use vokal::config::{self, Config};
use vokal::engine::{Engine, EngineEvent};
use vokal::hotkey::{self, KeyEvent, TapShared};
use vokal::models::WhisperModel;
use vokal::overlay::{Overlay, View};
use vokal::transcriber::Options;
use vokal::{permissions, sounds};

/// Événements envoyés à la boucle principale depuis les autres threads.
#[derive(Debug)]
enum AppEvent {
    Menu(MenuEvent),
    Key(KeyEvent),
    Engine(EngineEvent),
}

/// Intervalle de vérification de l'autorisation d'accessibilité.
const PERMISSION_POLL: Duration = Duration::from_secs(2);
/// Rafraîchissement de la fenêtre flottante (~30 images/s).
const FRAME: Duration = Duration::from_millis(33);
/// Durée d'affichage d'un message d'erreur dans la fenêtre flottante.
const MESSAGE_DURATION: Duration = Duration::from_millis(2500);

/// Action associée à un élément de menu.
#[derive(Debug, Clone)]
enum Action {
    Language(String),
    Model(WhisperModel),
    Activation(ActivationMode),
    TogglePreview,
    ToggleSounds,
    OpenAccessibility,
    OpenMicrophone,
    Quit,
}

/// Groupe de cases à cocher dont une seule est active (boutons radio).
struct Radio(Vec<(CheckMenuItem, String)>);

impl Radio {
    fn select(&self, key: &str) {
        for (item, k) in &self.0 {
            item.set_checked(k == key);
        }
    }
}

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
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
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
        Ok(file) => builder
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .init(),
        Err(_) => builder.init(),
    }
}

fn main() -> Result<()> {
    init_logging();
    tracing::info!("Démarrage de Vokal v{}", env!("CARGO_PKG_VERSION"));

    let mut cfg = Config::load();
    sounds::set_enabled(cfg.sounds);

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
        Engine::spawn(cfg.whisper_model(), move |e| send(AppEvent::Engine(e)))
    };
    let shared = TapShared::default();
    let mut controller = Controller::new(
        shared.clone(),
        engine,
        Options {
            language: cfg.language_code(),
            vocabulary: vec![],
        },
    );
    controller.mode = cfg.activation_mode();
    controller.live_preview = cfg.live_preview;

    // ── Menu ──
    let mut actions: HashMap<MenuId, Action> = HashMap::new();
    let mut check = |label: &str, checked: bool, action: Action| {
        let item = CheckMenuItem::new(label, true, checked, None);
        actions.insert(item.id().clone(), action);
        item
    };

    let languages = Radio(
        config::LANGUAGES
            .iter()
            .map(|(code, label)| {
                (
                    check(
                        label,
                        cfg.language == *code,
                        Action::Language(code.to_string()),
                    ),
                    code.to_string(),
                )
            })
            .collect(),
    );
    let models = Radio(
        WhisperModel::ALL
            .iter()
            .map(|m| {
                (
                    check(m.asset().label, cfg.model == m.id(), Action::Model(*m)),
                    m.id().to_string(),
                )
            })
            .collect(),
    );
    let activations = Radio(
        ActivationMode::ALL
            .iter()
            .map(|m| {
                (
                    check(m.label(), cfg.activation == m.id(), Action::Activation(*m)),
                    m.id().to_string(),
                )
            })
            .collect(),
    );
    let preview_item = check(
        "Aperçu du texte en direct",
        cfg.live_preview,
        Action::TogglePreview,
    );
    let sounds_item = check("Sons", cfg.sounds, Action::ToggleSounds);

    let mut item = |label: &str, action: Action| {
        let item = MenuItem::new(label, true, None);
        actions.insert(item.id().clone(), action);
        item
    };
    let accessibility_item = item(
        "Ouvrir les réglages d'accessibilité…",
        Action::OpenAccessibility,
    );
    let mic_item = item("Ouvrir les réglages du micro…", Action::OpenMicrophone);
    let quit_item = item("Quitter Vokal", Action::Quit);

    let submenu = |title: &str, radio: &Radio| -> Result<Submenu> {
        let sub = Submenu::new(title, true);
        for (item, _) in &radio.0 {
            sub.append(item)?;
        }
        Ok(sub)
    };
    let status_item = MenuItem::new(status_text(&Status::Starting), false, None);
    let menu = Menu::new();
    menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &submenu("Langue", &languages)?,
        &submenu("Modèle", &models)?,
        &submenu("Activation (⌥ droite)", &activations)?,
        &preview_item,
        &sounds_item,
        &PredefinedMenuItem::separator(),
        &accessibility_item,
        &mic_item,
        &PredefinedMenuItem::separator(),
        &MenuItem::new(format!("Vokal {}", env!("CARGO_PKG_VERSION")), false, None),
        &quit_item,
    ])?;

    let mut tray: Option<TrayIcon> = None;
    let mut overlay: Option<Overlay> = None;
    let mut tap_running = false;
    let mut last_status = Status::Starting;
    let mut message: Option<(String, Instant)> = None;

    event_loop.run(move |event, _, control_flow| {
        let frame_end = matches!(event, Event::MainEventsCleared);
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
                let mtm = MainThreadMarker::new().expect("thread principal");
                overlay = Some(Overlay::new(mtm, vokal::app::LEVEL_HISTORY));
                // Demande l'autorisation (boîte de dialogue macOS) si elle manque.
                permissions::accessibility_granted(true);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => controller.sample_level(),
            Event::UserEvent(AppEvent::Key(k)) => controller.on_key(k),
            Event::UserEvent(AppEvent::Engine(e)) => controller.on_engine(e),
            Event::UserEvent(AppEvent::Menu(e)) => {
                let Some(action) = actions.get(&e.id).cloned() else {
                    return;
                };
                match action {
                    Action::Language(code) => {
                        languages.select(&code);
                        cfg.language = code;
                        controller.options.language = cfg.language_code();
                    }
                    Action::Model(m) => {
                        models.select(m.id());
                        if cfg.model != m.id() {
                            cfg.model = m.id().into();
                            controller.reload_model(m);
                        }
                    }
                    Action::Activation(m) => {
                        activations.select(m.id());
                        cfg.activation = m.id().into();
                        controller.mode = m;
                    }
                    Action::TogglePreview => {
                        cfg.live_preview = preview_item.is_checked();
                        controller.live_preview = cfg.live_preview;
                    }
                    Action::ToggleSounds => {
                        cfg.sounds = sounds_item.is_checked();
                        sounds::set_enabled(cfg.sounds);
                    }
                    Action::OpenAccessibility => permissions::open_accessibility_settings(),
                    Action::OpenMicrophone => permissions::open_microphone_settings(),
                    Action::Quit => {
                        controller.shutdown();
                        tray.take();
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }
                cfg.save();
            }
            // Mise à jour de l'interface une fois par tour de boucle.
            Event::MainEventsCleared => {}
            _ => return,
        }
        if !frame_end {
            return;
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

        // Menu et icône si l'état a changé.
        let status = controller.status();
        if status != last_status {
            status_item.set_text(status_text(&status));
            if let Some(t) = &tray {
                let _ = match status {
                    Status::Recording => t.set_icon(Some(icon::recording())),
                    Status::Transcribing | Status::Loading | Status::Downloading { .. } => {
                        t.set_icon_templated(Some(icon::busy()))
                    }
                    _ => t.set_icon_templated(Some(icon::idle())),
                };
            }
            if let Status::Error(e) = &status {
                message = Some((e.clone(), Instant::now()));
            }
            last_status = status.clone();
        }
        if message
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > MESSAGE_DURATION)
        {
            message = None;
        }

        // Fenêtre flottante.
        if let Some(o) = overlay.as_mut() {
            let (committed, tentative) = controller.preview();
            let view = match &status {
                Status::Recording => View::Recording {
                    elapsed: controller.elapsed(),
                    levels: controller.levels(),
                    committed,
                    tentative,
                },
                Status::Transcribing => View::Transcribing {
                    committed,
                    tentative,
                },
                _ => match &message {
                    Some((m, _)) => View::Message(m),
                    None => View::Hidden,
                },
            };
            o.update(view);
        }

        *control_flow = if controller.is_busy() || message.is_some() {
            ControlFlow::WaitUntil(Instant::now() + FRAME)
        } else if !tap_running {
            ControlFlow::WaitUntil(Instant::now() + PERMISSION_POLL)
        } else {
            ControlFlow::Wait
        };
    });
}
