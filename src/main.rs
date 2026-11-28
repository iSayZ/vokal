mod icon;
mod settings;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use objc2::MainThreadMarker;
use serde_json::json;
use settings::{Message, Page, SettingsWindow};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{TrayIcon, TrayIconBuilder};
use vokal::app::{ActivationMode, Controller, Status};
use vokal::config::{self, Config};
use vokal::dictionary::{self, Dictionary};
use vokal::engine::{Engine, EngineEvent};
use vokal::history::{self, History};
use vokal::hotkey::{self, Hotkey, KeyEvent, TapShared};
use vokal::models::WhisperModel;
use vokal::overlay::{Overlay, View};
use vokal::transcriber::Options;
use vokal::{audio, autostart, paste, paths, permissions, sounds};

/// Événements envoyés à la boucle principale depuis les autres threads.
#[derive(Debug)]
enum AppEvent {
    Menu(MenuEvent),
    Key(KeyEvent),
    Engine(EngineEvent),
    Settings(Message),
    Onboarding(Message),
    /// Téléchargement d'un modèle Ollama : progression envoyée aux réglages.
    Pull(serde_json::Value),
}

/// Rafraîchissement de l'assistant de premier lancement (autorisations).
const ONBOARDING_POLL: Duration = Duration::from_millis(250);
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
    ToggleRewrite,
    OpenSettings,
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

/// Éléments du menu de la barre des menus qui reflètent la config.
struct MenuUi {
    languages: Radio,
    models: Radio,
    activations: Radio,
    preview: CheckMenuItem,
    sounds: CheckMenuItem,
    rewrite: CheckMenuItem,
}

impl MenuUi {
    fn sync(&self, cfg: &Config) {
        self.languages.select(&cfg.language);
        self.models.select(&cfg.model);
        self.activations.select(&cfg.activation);
        self.preview.set_checked(cfg.live_preview);
        self.sounds.set_checked(cfg.sounds);
        self.rewrite.set_checked(cfg.ai_rewrite);
    }
}

fn sender(proxy: &EventLoopProxy<AppEvent>) -> impl Fn(AppEvent) + Send + Sync + 'static {
    let proxy = Mutex::new(proxy.clone());
    move |e| {
        let _ = proxy.lock().unwrap().send_event(e);
    }
}

fn status_text(status: &Status, key: Hotkey) -> String {
    match status {
        Status::Starting => "Démarrage…".into(),
        Status::Downloading { label, progress } => {
            format!("Téléchargement — {label} : {:.0} %", progress * 100.0)
        }
        Status::Loading => "Chargement du modèle…".into(),
        Status::NeedsAccessibility => "⚠ Autorisation d'accessibilité requise".into(),
        Status::Ready => format!("Prêt — {} pour dicter", key.label()),
        Status::Asleep => format!("Prêt (modèle en veille) — {} pour dicter", key.label()),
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

/// Applique une nouvelle config (menu ou réglages) et l'enregistre.
fn apply_config(
    cfg: &mut Config,
    new: Config,
    controller: &mut Controller,
    history: &mut History,
    ui: &MenuUi,
) {
    if new.model != cfg.model {
        controller.reload_model(new.whisper_model());
    }
    if new.unload_after_min != cfg.unload_after_min {
        controller.set_idle_unload(new.unload_after());
    }
    if !new.history {
        if !history.entries.is_empty() {
            history.clear();
        }
    } else {
        history.trim(new.history_max as usize);
    }
    hotkey::set_trigger(new.hotkey());
    controller.microphone = new.microphone();
    if new.launch_at_login != cfg.launch_at_login
        && let Err(e) = autostart::set_enabled(new.launch_at_login)
    {
        tracing::error!("Lancement au démarrage : {e:#}");
    }
    let rewrite = new.rewrite_model();
    if rewrite.is_some() && rewrite != controller.options.rewrite_model {
        warm_up_ai(rewrite.clone());
    }
    controller.options.rewrite_model = rewrite;
    controller.options.language = new.language_code();
    controller.mode = new.activation_mode();
    controller.live_preview = new.live_preview;
    sounds::set_enabled(new.sounds);
    *cfg = new;
    cfg.save();
    ui.sync(cfg);
}

/// Précharge le modèle d'IA en arrière-plan (première reformulation rapide).
fn warm_up_ai(model: Option<String>) {
    if let Some(m) = model {
        std::thread::spawn(move || vokal::enhance::warm_up(&m));
    }
}

fn apply_dictionary(dict: &Dictionary, controller: &mut Controller) {
    controller.options.vocabulary = dict.vocabulary.clone();
    controller.options.replacements = dict.pairs();
}

/// État d'Ollama pour les réglages.
fn ollama_state() -> serde_json::Value {
    let models = vokal::enhance::installed_models();
    json!({
        "running": models.is_some(),
        "models": models.unwrap_or_default(),
        "default_model": vokal::enhance::DEFAULT_MODEL,
    })
}

/// Vrai si Ollama tourne et que `model` est téléchargé.
fn ai_ready(model: &str) -> bool {
    vokal::enhance::installed_models().is_some_and(|models| {
        models
            .iter()
            .any(|m| m == model || *m == format!("{model}:latest"))
    })
}

/// État complet envoyé à la page de réglages.
fn settings_state(
    cfg: &Config,
    dict: &Dictionary,
    history: &History,
    accessibility: bool,
) -> serde_json::Value {
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "config": cfg,
        "dictionary": dict,
        "languages": config::LANGUAGES.iter()
            .map(|(id, label)| json!({ "id": id, "label": label }))
            .collect::<Vec<_>>(),
        "models": WhisperModel::ALL.iter()
            .map(|m| json!({
                "id": m.id(),
                "label": m.asset().label,
                "installed": m.asset().is_installed(),
            }))
            .collect::<Vec<_>>(),
        "activations": ActivationMode::ALL.iter()
            .map(|m| json!({ "id": m.id(), "label": m.label() }))
            .collect::<Vec<_>>(),
        "hotkeys": Hotkey::ALL.iter()
            .map(|h| json!({ "id": h.id(), "label": h.label() }))
            .collect::<Vec<_>>(),
        "microphones": audio::input_devices(),
        "history": history.entries,
        "history_sizes": history::SIZES,
        "ollama": ollama_state(),
        "permissions": {
            "accessibility": accessibility,
            "microphone": permissions::microphone_status() == permissions::Microphone::Authorized,
        },
    })
}

/// Menu principal de l'app (invisible, mais nécessaire pour ⌘C / ⌘V / ⌘A /
/// ⌘W dans la fenêtre de réglages).
fn install_app_menu() -> Result<Menu> {
    let app = Submenu::new("Vokal", true);
    app.append_items(&[
        &PredefinedMenuItem::close_window(Some("Fermer la fenêtre")),
        &PredefinedMenuItem::quit(Some("Quitter Vokal")),
    ])?;
    let edit = Submenu::new("Édition", true);
    edit.append_items(&[
        &PredefinedMenuItem::undo(None),
        &PredefinedMenuItem::redo(None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::cut(None),
        &PredefinedMenuItem::copy(None),
        &PredefinedMenuItem::paste(None),
        &PredefinedMenuItem::select_all(None),
    ])?;
    let bar = Menu::new();
    bar.append_items(&[&app, &edit])?;
    bar.init_for_nsapp();
    Ok(bar)
}

/// Ouvre une fenêtre WebKit (ou la remet au premier plan si elle existe).
fn open_page<T>(
    slot: &mut Option<SettingsWindow>,
    target: &tao::event_loop::EventLoopWindowTarget<T>,
    page: Page,
    on_message: impl Fn(Message) + 'static,
) {
    if let Some(s) = slot {
        s.focus();
        return;
    }
    match SettingsWindow::open(target, page, on_message) {
        Ok(s) => *slot = Some(s),
        Err(e) => tracing::error!("Ouverture de la fenêtre : {e:#}"),
    }
}

fn open_settings<T>(
    settings: &mut Option<SettingsWindow>,
    target: &tao::event_loop::EventLoopWindowTarget<T>,
    send: &Arc<impl Fn(AppEvent) + Send + Sync + 'static>,
) {
    let send = send.clone();
    open_page(settings, target, settings::SETTINGS, move |m| {
        send(AppEvent::Settings(m))
    });
}

fn open_onboarding<T>(
    onboarding: &mut Option<SettingsWindow>,
    target: &tao::event_loop::EventLoopWindowTarget<T>,
    send: &Arc<impl Fn(AppEvent) + Send + Sync + 'static>,
) {
    let send = send.clone();
    open_page(onboarding, target, settings::ONBOARDING, move |m| {
        send(AppEvent::Onboarding(m))
    });
}

/// État envoyé à l'assistant de premier lancement.
fn onboarding_state(
    cfg: &Config,
    controller: &Controller,
    accessibility: bool,
) -> serde_json::Value {
    let mic = match permissions::microphone_status() {
        permissions::Microphone::Authorized => "authorized",
        permissions::Microphone::Denied => "denied",
        permissions::Microphone::NotDetermined => "undetermined",
    };
    let engine = match controller.engine_status() {
        Status::Downloading { label, progress } => {
            json!({ "state": "downloading", "label": label, "progress": progress })
        }
        Status::Ready | Status::Asleep => json!({ "state": "ready" }),
        Status::Error(e) => json!({ "state": "error", "error": e }),
        _ => json!({ "state": "loading" }),
    };
    let status = controller.status();
    json!({
        "mic": mic,
        "accessibility": accessibility,
        "engine": engine,
        "recording": status == Status::Recording,
        "transcribing": status == Status::Transcribing,
        "hotkey": cfg.hotkey,
        "hotkeys": Hotkey::ALL.iter()
            .map(|h| json!({ "id": h.id(), "label": h.label() }))
            .collect::<Vec<_>>(),
    })
}

fn reveal(path: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&path);
    let _ = std::process::Command::new("open").arg(path).spawn();
}

fn main() -> Result<()> {
    init_logging();
    tracing::info!("Démarrage de Vokal v{}", env!("CARGO_PKG_VERSION"));

    let mut cfg = Config::load();
    let show_onboarding = !cfg.onboarding_done || std::env::args().any(|a| a == "--onboarding");
    // L'état réel du lancement au démarrage fait foi.
    cfg.launch_at_login = autostart::is_enabled();
    sounds::set_enabled(cfg.sounds);
    let mut dict = Dictionary::load();
    let mut dict_watch = dictionary::Watcher::default();
    dict_watch.mark();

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
        Engine::spawn(cfg.whisper_model(), cfg.unload_after(), move |e| {
            send(AppEvent::Engine(e))
        })
    };
    let shared = TapShared::default();
    let mut controller = Controller::new(
        shared.clone(),
        engine,
        Options {
            language: cfg.language_code(),
            rewrite_model: cfg.rewrite_model(),
            ..Default::default()
        },
    );
    controller.mode = cfg.activation_mode();
    controller.live_preview = cfg.live_preview;
    controller.microphone = cfg.microphone();
    hotkey::set_trigger(cfg.hotkey());
    let mut history = History::load();
    if !cfg.history && !history.entries.is_empty() {
        history.clear(); // désactivé : rien ne doit rester sur le disque
    }
    apply_dictionary(&dict, &mut controller);
    warm_up_ai(cfg.rewrite_model());

    // ── Menu de la barre des menus ──
    let mut actions: HashMap<MenuId, Action> = HashMap::new();
    let mut check = |label: &str, checked: bool, action: Action| {
        let item = CheckMenuItem::new(label, true, checked, None);
        actions.insert(item.id().clone(), action);
        item
    };
    let ui = MenuUi {
        languages: Radio(
            config::LANGUAGES
                .iter()
                .map(|(code, label)| {
                    let a = Action::Language(code.to_string());
                    (check(label, cfg.language == *code, a), code.to_string())
                })
                .collect(),
        ),
        models: Radio(
            WhisperModel::ALL
                .iter()
                .map(|m| {
                    let a = Action::Model(*m);
                    (
                        check(m.asset().label, cfg.model == m.id(), a),
                        m.id().into(),
                    )
                })
                .collect(),
        ),
        activations: Radio(
            ActivationMode::ALL
                .iter()
                .map(|m| {
                    let a = Action::Activation(*m);
                    (check(m.label(), cfg.activation == m.id(), a), m.id().into())
                })
                .collect(),
        ),
        preview: check(
            "Aperçu du texte en direct",
            cfg.live_preview,
            Action::TogglePreview,
        ),
        sounds: check("Sons", cfg.sounds, Action::ToggleSounds),
        rewrite: check(
            "Reformuler avec l'IA locale",
            cfg.ai_rewrite,
            Action::ToggleRewrite,
        ),
    };

    let mut item = |label: &str, action: Action| {
        let item = MenuItem::new(label, true, None);
        actions.insert(item.id().clone(), action);
        item
    };
    let settings_item = item("Réglages…", Action::OpenSettings);
    let quit_item = item("Quitter Vokal", Action::Quit);

    let submenu = |title: &str, radio: &Radio| -> Result<Submenu> {
        let sub = Submenu::new(title, true);
        for (item, _) in &radio.0 {
            sub.append(item)?;
        }
        Ok(sub)
    };
    let status_item = MenuItem::new(status_text(&Status::Starting, cfg.hotkey()), false, None);
    let menu = Menu::new();
    menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &submenu("Langue", &ui.languages)?,
        &submenu("Modèle", &ui.models)?,
        &submenu("Activation", &ui.activations)?,
        &ui.rewrite,
        &ui.preview,
        &ui.sounds,
        &PredefinedMenuItem::separator(),
        &settings_item,
        &PredefinedMenuItem::separator(),
        &MenuItem::new(format!("Vokal {}", env!("CARGO_PKG_VERSION")), false, None),
        &quit_item,
    ])?;

    let mut app_menu: Option<Menu> = None;
    let mut tray: Option<TrayIcon> = None;
    let mut overlay: Option<Overlay> = None;
    let mut settings: Option<SettingsWindow> = None;
    let mut onboarding: Option<SettingsWindow> = None;
    let mut onboarding_pushed = String::new();
    // Onglet à afficher quand la page de réglages aura fini de charger.
    let mut pending_tab: Option<&'static str> = None;
    let mut accessibility_prompted = false;
    let mut tap_running = false;
    let mut last_status = Status::Starting;
    let mut last_key = cfg.hotkey();
    let mut message: Option<(String, Instant)> = None;

    event_loop.run(move |event, target, control_flow| {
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
                match install_app_menu() {
                    Ok(m) => app_menu = Some(m),
                    Err(e) => tracing::warn!("Menu de l'app : {e}"),
                }
                let mtm = MainThreadMarker::new().expect("thread principal");
                overlay = Some(Overlay::new(mtm, vokal::app::LEVEL_HISTORY));
                if show_onboarding {
                    // L'assistant demande les autorisations, étape par étape.
                    open_onboarding(&mut onboarding, target, &send);
                } else {
                    // Demande les autorisations (boîtes de dialogue macOS) si elles manquent.
                    permissions::accessibility_granted(true);
                    permissions::request_microphone();
                }
                if std::env::args().any(|a| a == "--settings") {
                    open_settings(&mut settings, target, &send);
                }
            }
            // Vokal relancé alors qu'il tourne déjà (Finder, Spotlight) : réglages.
            Event::Reopen { .. } => open_settings(&mut settings, target, &send),
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => controller.sample_level(),
            Event::UserEvent(AppEvent::Key(k)) => {
                // Dictionnaire modifié à la main : relu avant chaque dictée.
                if k == KeyEvent::TriggerDown && dict_watch.changed() {
                    dict = Dictionary::load();
                    apply_dictionary(&dict, &mut controller);
                    tracing::info!("Dictionnaire rechargé");
                    if let Some(s) = &settings {
                        s.call("load", &settings_state(&cfg, &dict, &history, tap_running));
                    }
                }
                controller.on_key(k);
            }
            Event::UserEvent(AppEvent::Engine(e)) => {
                if cfg.history
                    && let EngineEvent::Transcribed { text, .. } = &e
                    && !text.is_empty()
                {
                    history.push(text, cfg.history_max as usize);
                    if let Some(s) = &settings {
                        s.call("history", &json!(history.entries));
                    }
                }
                if let (Some(o), EngineEvent::Transcribed { text, .. }) = (&onboarding, &e) {
                    o.call("transcribed", &json!(text));
                }
                controller.on_engine(e)
            }
            Event::UserEvent(AppEvent::Menu(e)) => {
                let Some(action) = actions.get(&e.id).cloned() else {
                    return;
                };
                let mut new = cfg.clone();
                match action {
                    Action::Language(code) => new.language = code,
                    Action::Model(m) => new.model = m.id().into(),
                    Action::Activation(m) => new.activation = m.id().into(),
                    Action::TogglePreview => new.live_preview = ui.preview.is_checked(),
                    Action::ToggleSounds => new.sounds = ui.sounds.is_checked(),
                    Action::ToggleRewrite => {
                        let on = ui.rewrite.is_checked();
                        // Pas encore installée : on guide vers la mise en route.
                        if on && !ai_ready(&cfg.ai_model) {
                            ui.rewrite.set_checked(false);
                            match &settings {
                                Some(s) => {
                                    s.call("tab", &json!("ai"));
                                    s.focus();
                                }
                                None => {
                                    pending_tab = Some("ai");
                                    open_settings(&mut settings, target, &send);
                                }
                            }
                            return;
                        }
                        new.ai_rewrite = on;
                    }
                    Action::OpenSettings => {
                        open_settings(&mut settings, target, &send);
                        return;
                    }
                    Action::Quit => {
                        controller.shutdown();
                        settings.take();
                        tray.take();
                        app_menu.take();
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }
                apply_config(&mut cfg, new, &mut controller, &mut history, &ui);
                if let Some(s) = &settings {
                    s.call("config", &json!(cfg));
                }
            }
            Event::UserEvent(AppEvent::Settings(m)) => match m {
                Message::Ready => {
                    if let Some(s) = &settings {
                        s.call("load", &settings_state(&cfg, &dict, &history, tap_running));
                        if let Some(tab) = pending_tab.take() {
                            s.call("tab", &json!(tab));
                        }
                    }
                }
                Message::Config { config: new } => {
                    let history_was_on = cfg.history;
                    apply_config(&mut cfg, new, &mut controller, &mut history, &ui);
                    if cfg.history != history_was_on
                        && let Some(s) = &settings
                    {
                        s.call("history", &json!(history.entries));
                    }
                }
                Message::Copy { text } => paste::copy(&text),
                Message::Onboarding => {
                    onboarding_pushed.clear();
                    open_onboarding(&mut onboarding, target, &send);
                }
                Message::OllamaStatus => {
                    if let Some(s) = &settings {
                        s.call("ollama", &ollama_state());
                    }
                }
                Message::OllamaPull { model } => {
                    let send = send.clone();
                    std::thread::spawn(move || {
                        let last = std::cell::Cell::new(-1.0f32);
                        let result = vokal::enhance::pull(&model, |frac, status| {
                            // Une mise à jour par pour cent suffit.
                            let f = frac.unwrap_or(-1.0);
                            if (f - last.get()).abs() >= 0.01 || frac.is_none() {
                                last.set(f);
                                send(AppEvent::Pull(
                                    json!({ "progress": frac, "status": status }),
                                ));
                            }
                        });
                        let done = match result {
                            Ok(()) => json!({ "done": true }),
                            Err(e) => {
                                tracing::error!("Téléchargement du modèle d'IA : {e:#}");
                                json!({ "error": format!("{e:#}") })
                            }
                        };
                        send(AppEvent::Pull(done));
                    });
                }
                Message::OllamaDelete { model } => {
                    if let Err(e) = vokal::enhance::delete(&model) {
                        tracing::error!("Suppression du modèle d'IA : {e:#}");
                    }
                    if let Some(s) = &settings {
                        s.call("ollama", &ollama_state());
                    }
                }
                // Messages propres à l'assistant.
                Message::RequestMicrophone | Message::Hotkey { .. } | Message::Finish { .. } => {}
                Message::HistoryDelete { at } => {
                    history.remove(at);
                    if let Some(s) = &settings {
                        s.call("history", &json!(history.entries));
                    }
                }
                Message::HistoryClear => {
                    history.clear();
                    if let Some(s) = &settings {
                        s.call("history", &json!(history.entries));
                    }
                }
                Message::Dictionary { dictionary: new } => {
                    dict = new.normalized();
                    dict.save();
                    dict_watch.mark();
                    apply_dictionary(&dict, &mut controller);
                }
                Message::Open { what } => match what.as_str() {
                    "accessibility" => permissions::open_accessibility_settings(),
                    "microphone" => permissions::open_microphone_settings(),
                    "data" => reveal(paths::data_dir()),
                    "ollama_download" => {
                        let _ = std::process::Command::new("open")
                            .arg("https://ollama.com/download")
                            .spawn();
                    }
                    "logs" => reveal(
                        dirs::home_dir()
                            .unwrap_or_default()
                            .join("Library/Logs/Vokal"),
                    ),
                    _ => {}
                },
            },
            Event::UserEvent(AppEvent::Pull(p)) => {
                if let Some(s) = &settings {
                    s.call("pull", &p);
                    if p.get("done").is_some() {
                        s.call("ollama", &ollama_state());
                        warm_up_ai(cfg.rewrite_model());
                    }
                }
            }
            Event::UserEvent(AppEvent::Onboarding(m)) => match m {
                Message::Ready => onboarding_pushed.clear(), // renvoie l'état
                Message::RequestMicrophone => permissions::request_microphone(),
                Message::Open { what } => match what.as_str() {
                    // 1er clic : la demande de macOS (ajoute Vokal à la liste) ;
                    // ensuite : directement la page des Réglages Système.
                    "accessibility_prompt" if !accessibility_prompted => {
                        accessibility_prompted = true;
                        permissions::accessibility_granted(true);
                    }
                    "accessibility_prompt" | "accessibility" => {
                        permissions::open_accessibility_settings()
                    }
                    "microphone" => permissions::open_microphone_settings(),
                    _ => {}
                },
                Message::Hotkey { id } => {
                    let mut new = cfg.clone();
                    new.hotkey = id;
                    apply_config(&mut cfg, new, &mut controller, &mut history, &ui);
                }
                Message::Finish { launch_at_login } => {
                    let mut new = cfg.clone();
                    new.launch_at_login = launch_at_login;
                    new.onboarding_done = true;
                    apply_config(&mut cfg, new, &mut controller, &mut history, &ui);
                    onboarding = None;
                    message = Some((
                        format!("Vokal est prêt — {} pour dicter", cfg.hotkey().label()),
                        Instant::now(),
                    ));
                }
                _ => {}
            },
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if settings.as_ref().is_some_and(|s| s.id() == window_id) {
                    settings = None;
                }
                if onboarding.as_ref().is_some_and(|s| s.id() == window_id) {
                    // Assistant fermé avant la fin : on ne le remontre pas, mais
                    // les autorisations manquantes sont demandées à l'ancienne.
                    onboarding = None;
                    if !cfg.onboarding_done {
                        let mut new = cfg.clone();
                        new.onboarding_done = true;
                        apply_config(&mut cfg, new, &mut controller, &mut history, &ui);
                    }
                    permissions::accessibility_granted(true);
                    permissions::request_microphone();
                }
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
                    tracing::info!("Écoute du clavier active ({})", cfg.hotkey().label());
                    tap_running = true;
                    if let Some(s) = &settings {
                        s.call(
                            "permissions",
                            &json!({
                                "accessibility": true,
                                "microphone": permissions::microphone_status()
                                    == permissions::Microphone::Authorized,
                            }),
                        );
                    }
                }
                Err(e) => tracing::warn!("{e:#}"),
            }
        }
        controller.set_accessibility(tap_running);

        // Menu et icône si l'état a changé.
        let status = controller.status();
        if status != last_status || cfg.hotkey() != last_key {
            last_key = cfg.hotkey();
            status_item.set_text(status_text(&status, cfg.hotkey()));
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
        if let Some(n) = controller.notice.take() {
            message = Some((n, Instant::now()));
        }
        if message
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > MESSAGE_DURATION)
        {
            message = None;
        }

        // Assistant : état envoyé quand il change.
        if let Some(o) = &onboarding {
            let state = onboarding_state(&cfg, &controller, tap_running);
            let text = state.to_string();
            if text != onboarding_pushed {
                o.call("state", &state);
                onboarding_pushed = text;
            }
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
        } else if onboarding.is_some() {
            ControlFlow::WaitUntil(Instant::now() + ONBOARDING_POLL)
        } else if !tap_running {
            ControlFlow::WaitUntil(Instant::now() + PERMISSION_POLL)
        } else {
            ControlFlow::Wait
        };
    });
}
