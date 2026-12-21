//! Autostart des Tray-Symbols nach XDG-Regel.
//!
//! Das Paket legt `/etc/xdg/autostart/update-agent.desktop` an (wie unter Windows: standardmäßig an).
//! Jeder Benutzer kann es für sich abschalten: eine gleichnamige Datei in `~/.config/autostart/` mit
//! `Hidden=true` überdeckt die des Systems.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const SYSTEM_FILE: &str = "/etc/xdg/autostart/update-agent.desktop";
const FILE_NAME: &str = "update-agent.desktop";

/// Inhalt der Autostart-Datei (dieselbe liegt im Paket, siehe Test).
pub fn entry(hidden: bool) -> String {
    let mut s = String::from(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Update-Agent\n\
         Comment=Sucht im Hintergrund nach Updates\n\
         Exec=/usr/bin/update-agent tray\n\
         Icon=update-agent\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n",
    );
    if hidden {
        s.push_str("Hidden=true\n");
    }
    s
}

/// Ist der Autostart an? Eine eigene Datei des Benutzers geht der des Systems vor.
pub fn is_enabled_from(system_exists: bool, user_file: Option<&str>) -> bool {
    match user_file {
        Some(text) => !text.lines().any(|l| l.trim().eq_ignore_ascii_case("Hidden=true")),
        None => system_exists,
    }
}

fn user_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart").join(FILE_NAME))
}

pub fn is_enabled() -> bool {
    let user = user_file().and_then(|p| std::fs::read_to_string(p).ok());
    is_enabled_from(Path::new(SYSTEM_FILE).exists(), user.as_deref())
}

pub fn set(enabled: bool) -> Result<()> {
    let path = user_file().context("Kein Benutzerordner (HOME fehlt)")?;
    if enabled && Path::new(SYSTEM_FILE).exists() {
        // Die Datei des Systems gilt wieder.
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, entry(!enabled)).with_context(|| format!("{} nicht schreibbar", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_ships_the_same_entry() {
        assert_eq!(
            include_str!("../../../packaging/linux/update-agent-tray.desktop"),
            entry(false)
        );
    }

    #[test]
    fn user_file_overrides_system() {
        assert!(is_enabled_from(true, None));
        assert!(!is_enabled_from(false, None));
        assert!(!is_enabled_from(true, Some(&entry(true))));
        assert!(is_enabled_from(false, Some(&entry(false))));
    }
}
