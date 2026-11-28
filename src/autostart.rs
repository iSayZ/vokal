//! Lancement au démarrage de la session (LaunchAgent utilisateur).

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};

const LABEL: &str = "app.vokal.Vokal";

fn plist_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"))
}

pub fn is_enabled() -> bool {
    plist_path().is_file()
}

pub fn set_enabled(on: bool) -> Result<()> {
    let path = plist_path();
    if !on {
        if path.exists() {
            fs::remove_file(&path)?;
        }
        return Ok(());
    }
    // Lance l'app via `open` pour qu'elle démarre comme une app normale.
    let exe = std::env::current_exe().context("chemin de l'exécutable")?;
    let app = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(|p| p.to_path_buf())
        .unwrap_or(exe);
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array><string>/usr/bin/open</string><string>{}</string></array>
    <key>RunAtLoad</key><true/>
</dict>
</plist>
"#,
        app.display()
    );
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, plist)?;
    Ok(())
}
