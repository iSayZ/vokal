//! Écoute globale du clavier (CGEventTap) : touche ⌥ droite seule, Échap,
//! et détection des combinaisons ⌥ + touche (accents, symboles).
//!
//! Le tap tourne dans un thread dédié avec sa propre CFRunLoop et ne fait
//! qu'envoyer des événements bruts ; la logique est dans `app.rs`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Result, anyhow};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField,
};

/// kVK_RightOption
const KEY_RIGHT_OPTION: i64 = 61;
/// kVK_Escape
const KEY_ESCAPE: i64 = 53;
/// NX_DEVICERALTKEYMASK : ⌥ droite enfoncée (indépendamment de ⌥ gauche).
const FLAG_RIGHT_ALT: u64 = 0x0000_0040;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    /// ⌥ droite enfoncée.
    TriggerDown,
    /// ⌥ droite relâchée.
    TriggerUp,
    /// Une autre touche a été pressée pendant que ⌥ droite était enfoncée.
    Combo,
    /// Échap pressée pendant un enregistrement (l'événement est intercepté).
    Escape,
}

/// État partagé avec le tap : quand `recording` est vrai, Échap est
/// interceptée (elle n'atteint pas l'app au premier plan).
#[derive(Clone, Default)]
pub struct TapShared {
    pub recording: Arc<AtomicBool>,
}

unsafe extern "C" {
    fn CGEventTapEnable(tap: *const std::ffi::c_void, enable: bool);
}

/// Adresse du CFMachPort du tap, pour le réactiver si macOS le coupe.
static TAP_PORT: AtomicUsize = AtomicUsize::new(0);

/// Lance l'écoute dans un thread. Échoue si l'autorisation d'accessibilité manque.
pub fn spawn(shared: TapShared, on_event: impl Fn(KeyEvent) + Send + 'static) -> Result<()> {
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<()>>(1);

    std::thread::Builder::new()
        .name("vokal-hotkey".into())
        .spawn(move || {
            let trigger_down = AtomicBool::new(false);

            let callback =
                move |_proxy, etype: CGEventType, event: &core_graphics::event::CGEvent| {
                    match etype {
                        // macOS désactive un tap trop lent ou après certaines saisies sécurisées.
                        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                            let port = TAP_PORT.load(Ordering::Relaxed);
                            if port != 0 {
                                unsafe { CGEventTapEnable(port as *const _, true) };
                                tracing::warn!("Écoute clavier réactivée");
                            }
                        }
                        CGEventType::FlagsChanged => {
                            let code =
                                event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                            if code == KEY_RIGHT_OPTION {
                                let down = event.get_flags().bits() & FLAG_RIGHT_ALT != 0;
                                if down != trigger_down.swap(down, Ordering::Relaxed) {
                                    on_event(if down {
                                        KeyEvent::TriggerDown
                                    } else {
                                        KeyEvent::TriggerUp
                                    });
                                }
                            } else if trigger_down.load(Ordering::Relaxed) {
                                // Autre modificateur pendant ⌥ droite (⇧, ⌘…) : combinaison.
                                on_event(KeyEvent::Combo);
                            }
                        }
                        CGEventType::KeyDown => {
                            let code =
                                event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                            if code == KEY_ESCAPE && shared.recording.load(Ordering::Relaxed) {
                                on_event(KeyEvent::Escape);
                                return CallbackResult::Drop;
                            }
                            if trigger_down.load(Ordering::Relaxed) {
                                on_event(KeyEvent::Combo);
                            }
                        }
                        _ => {}
                    }
                    CallbackResult::Keep
                };

            let tap = match CGEventTap::new(
                CGEventTapLocation::HID,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                vec![CGEventType::FlagsChanged, CGEventType::KeyDown],
                callback,
            ) {
                Ok(t) => t,
                Err(()) => {
                    let _ = ready_tx.send(Err(anyhow!(
                        "Impossible d'écouter le clavier (autorisation d'accessibilité manquante)"
                    )));
                    return;
                }
            };

            TAP_PORT.store(
                core_foundation::base::TCFType::as_concrete_TypeRef(tap.mach_port()) as usize,
                Ordering::Relaxed,
            );
            let source = tap
                .mach_port()
                .create_runloop_source(0)
                .expect("source de run loop");
            CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
            tap.enable();
            let _ = ready_tx.send(Ok(()));
            CFRunLoop::run_current();
        })?;

    ready_rx
        .recv()
        .map_err(|_| anyhow!("Le thread clavier s'est arrêté"))?
}
