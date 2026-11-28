//! Sons de retour (sons système macOS).

fn play(name: &str) {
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
