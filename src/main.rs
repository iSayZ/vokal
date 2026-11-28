mod icon;

use anyhow::Result;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

/// Événements internes envoyés à la boucle principale.
#[derive(Debug)]
enum AppEvent {
    Menu(MenuEvent),
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_target(false).init();
    tracing::info!("Démarrage de Vokal v{}", env!("CARGO_PKG_VERSION"));

    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    // Pas d'icône dans le Dock : app de barre des menus uniquement.
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    let proxy = std::sync::Mutex::new(event_loop.create_proxy());
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e| {
        let _ = proxy.lock().unwrap().send_event(AppEvent::Menu(e));
    })));

    let status_item = MenuItem::new("Vokal — Prêt", false, None);
    let quit_item = MenuItem::new("Quitter Vokal", true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &MenuItem::new(
            format!("Version {}", env!("CARGO_PKG_VERSION")),
            false,
            None,
        ),
        &quit_item,
    ])?;

    let mut tray: Option<TrayIcon> = None;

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
                    }
                }
            }
            Event::UserEvent(AppEvent::Menu(e)) if e.id == quit_item.id() => {
                tray.take();
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
