//! Écoute globale du clavier (CGEventTap) : touche de dictée seule (⌥ droite
//! par défaut, modifiable), Échap, et détection des combinaisons touche +
//! autre touche (accents, raccourcis), qui ne déclenchent pas de dictée.
//!
//! Le tap tourne dans un thread dédié avec sa propre CFRunLoop et ne fait
//! qu'envoyer des événements bruts ; la logique est dans `app.rs`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use anyhow::{Result, anyhow};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField,
};

/// kVK_Escape
const KEY_ESCAPE: i64 = 53;

/// Touche de dictée : un modificateur utilisé seul.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hotkey {
    #[default]
    RightOption,
    LeftOption,
    RightCommand,
    RightControl,
    RightShift,
    Fn,
}

impl Hotkey {
    pub const ALL: [Hotkey; 6] = [
        Hotkey::RightOption,
        Hotkey::LeftOption,
        Hotkey::RightCommand,
        Hotkey::RightControl,
        Hotkey::RightShift,
        Hotkey::Fn,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Hotkey::RightOption => "right_option",
            Hotkey::LeftOption => "left_option",
            Hotkey::RightCommand => "right_command",
            Hotkey::RightControl => "right_control",
            Hotkey::RightShift => "right_shift",
            Hotkey::Fn => "fn",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.id() == id)
    }

    /// Nom court affiché (« ⌥ droite »).
    pub fn label(self) -> &'static str {
        match self {
            Hotkey::RightOption => "⌥ droite",
            Hotkey::LeftOption => "⌥ gauche",
            Hotkey::RightCommand => "⌘ droite",
            Hotkey::RightControl => "⌃ droite",
            Hotkey::RightShift => "⇧ droite",
            Hotkey::Fn => "fn 🌐",
        }
    }

    /// Code de touche (kVK_*) et masque « par côté » de la touche dans les
    /// drapeaux de l'événement (NX_DEVICE*KEYMASK, ou fn).
    fn codes(self) -> (i64, u64) {
        match self {
            Hotkey::RightOption => (61, 0x0000_0040),
            Hotkey::LeftOption => (58, 0x0000_0020),
            Hotkey::RightCommand => (54, 0x0000_0010),
            Hotkey::RightControl => (62, 0x0000_2000),
            Hotkey::RightShift => (60, 0x0000_0004),
            Hotkey::Fn => (63, 0x0080_0000),
        }
    }

    fn index(self) -> u8 {
        Self::ALL.iter().position(|h| *h == self).unwrap_or(0) as u8
    }
}

/// Touche de dictée courante (index dans `Hotkey::ALL`), modifiable à chaud.
static TRIGGER: AtomicU8 = AtomicU8::new(0);
/// Demande de remise à zéro de l'état « touche enfoncée » (changement de touche).
static TRIGGER_RESET: AtomicBool = AtomicBool::new(false);

/// Change la touche de dictée (pris en compte immédiatement).
pub fn set_trigger(key: Hotkey) {
    if TRIGGER.swap(key.index(), Ordering::Relaxed) != key.index() {
        TRIGGER_RESET.store(true, Ordering::Relaxed);
    }
}

fn trigger() -> Hotkey {
    Hotkey::ALL[TRIGGER.load(Ordering::Relaxed) as usize % Hotkey::ALL.len()]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    /// Touche de dictée enfoncée.
    TriggerDown,
    /// Touche de dictée relâchée.
    TriggerUp,
    /// Une autre touche a été pressée pendant que la touche de dictée était enfoncée.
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
                            if TRIGGER_RESET.swap(false, Ordering::Relaxed) {
                                trigger_down.store(false, Ordering::Relaxed);
                            }
                            let code =
                                event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                            let (key_code, flag) = trigger().codes();
                            if code == key_code {
                                let down = event.get_flags().bits() & flag != 0;
                                if down != trigger_down.swap(down, Ordering::Relaxed) {
                                    on_event(if down {
                                        KeyEvent::TriggerDown
                                    } else {
                                        KeyEvent::TriggerUp
                                    });
                                }
                            } else if trigger_down.load(Ordering::Relaxed) {
                                // Autre modificateur pendant la touche de dictée (⇧, ⌘…) : combinaison.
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
