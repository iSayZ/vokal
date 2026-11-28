//! Insertion du texte dans l'app au premier plan : presse-papiers + ⌘V simulé,
//! puis restauration du presse-papiers d'origine (tous types : texte, images…).

use std::time::Duration;

use anyhow::{Result, anyhow};
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, NSString};

/// kVK_ANSI_V
const KEY_V: u16 = 9;
/// Délai avant de remettre le presse-papiers d'origine.
const RESTORE_DELAY: Duration = Duration::from_millis(400);

/// Contenu du presse-papiers sauvegardé : pour chaque élément, ses (type, données).
type Snapshot = Vec<Vec<(String, Vec<u8>)>>;

fn snapshot(pb: &NSPasteboard) -> Snapshot {
    let Some(items) = pb.pasteboardItems() else {
        return vec![];
    };
    items
        .iter()
        .map(|item| {
            item.types()
                .iter()
                .filter_map(|t| {
                    let data = item.dataForType(&t)?;
                    Some((t.to_string(), data.to_vec()))
                })
                .collect()
        })
        .collect()
}

fn restore(pb: &NSPasteboard, snap: &Snapshot) {
    pb.clearContents();
    if snap.is_empty() {
        return;
    }
    let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = snap
        .iter()
        .map(|entries| {
            let item = NSPasteboardItem::new();
            for (ty, bytes) in entries {
                let data = NSData::with_bytes(bytes);
                item.setData_forType(&data, &NSString::from_str(ty));
            }
            ProtocolObject::from_retained(item)
        })
        .collect();
    pb.writeObjects(&NSArray::from_retained_slice(&items));
}

/// Copie `text` dans le presse-papiers (bouton « Copier » de l'historique).
pub fn copy(text: &str) {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    pb.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
}

/// Colle `text` à l'emplacement du curseur.
pub fn paste(text: &str) -> Result<()> {
    let pb = NSPasteboard::generalPasteboard();
    let saved = snapshot(&pb);

    pb.clearContents();
    let ok = pb.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    // Signale aux gestionnaires de presse-papiers que ce contenu est éphémère.
    pb.setString_forType(
        &NSString::from_str(""),
        &NSString::from_str("org.nspasteboard.TransientType"),
    );
    if !ok {
        return Err(anyhow!("Impossible d'écrire dans le presse-papiers"));
    }
    let our_change = pb.changeCount();

    send_cmd_v()?;

    // Restauration différée, seulement si personne n'a copié autre chose entre-temps.
    std::thread::spawn(move || {
        std::thread::sleep(RESTORE_DELAY);
        let pb = NSPasteboard::generalPasteboard();
        if pb.changeCount() == our_change {
            restore(&pb, &saved);
        }
    });
    Ok(())
}

fn send_cmd_v() -> Result<()> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| anyhow!("Source d'événements indisponible"))?;
    for down in [true, false] {
        let ev = CGEvent::new_keyboard_event(source.clone(), KEY_V, down)
            .map_err(|_| anyhow!("Impossible de simuler ⌘V"))?;
        // Uniquement ⌘ : ignore les modificateurs physiquement enfoncés (⌥…).
        ev.set_flags(CGEventFlags::CGEventFlagCommand);
        ev.post(CGEventTapLocation::HID);
    }
    Ok(())
}
