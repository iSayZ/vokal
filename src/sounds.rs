//! Sons de retour (sons système macOS).

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

fn play(name: &str) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let path = format!("/System/Library/Sounds/{name}.aiff");
    let _ = std::process::Command::new("afplay")
        .args(["-v", "0.35", &path])
        .spawn();
}

pub fn start() {
    play("Tink");
}

pub fn stop() {
    play("Pop");
}

pub fn cancel() {
    play("Bottle");
}

pub fn error() {
    play("Basso");
}
