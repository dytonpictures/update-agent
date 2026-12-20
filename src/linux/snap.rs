//! Snap-Pakete (bei Ubuntu vorinstalliert, bei Linux Mint meist gesperrt).

use super::proc::{self, INSTALL_TIMEOUT, QUERY_TIMEOUT, SNAP};
use super::Pkg;
use anyhow::{bail, Result};

/// Snap-Namen: Kleinbuchstaben, Ziffern und `-`, 2–40 Zeichen, nicht mit `-` am Anfang.
pub fn is_snap_name(s: &str) -> bool {
    (2..=40).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Ausgabe von `snap refresh --list`:
/// `Name  Version  Rev  Size  Publisher  Notes` – die installierte Version fehlt, daher `from` leer.
pub fn parse_refresh_list(text: &str) -> Vec<Pkg> {
    text.lines()
        .skip_while(|l| !l.starts_with("Name"))
        .skip(1)
        .filter_map(|l| {
            let mut cols = l.split_whitespace();
            let name = cols.next()?;
            let to = cols.next()?;
            is_snap_name(name).then(|| Pkg {
                id: name.to_string(),
                name: name.to_string(),
                from: String::new(),
                to: to.to_string(),
            })
        })
        .collect()
}

/// Installierte Versionen aus `snap list` (`Name  Version  Rev  Tracking  Publisher  Notes`).
pub fn parse_list(text: &str) -> Vec<(String, String)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let mut cols = l.split_whitespace();
            Some((cols.next()?.to_string(), cols.next()?.to_string()))
        })
        .collect()
}

pub fn available() -> bool {
    proc::available(SNAP)
}

/// Snaps mit neuer Version (ohne Rootrechte).
pub fn list() -> Result<Vec<Pkg>> {
    let out = proc::output(SNAP, &["refresh", "--list"], QUERY_TIMEOUT, "snap")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut pkgs = parse_refresh_list(&text);
    if let Ok(list) = proc::output(SNAP, &["list"], QUERY_TIMEOUT, "snap") {
        let installed = parse_list(&String::from_utf8_lossy(&list.stdout));
        for p in &mut pkgs {
            if let Some((_, v)) = installed.iter().find(|(n, _)| *n == p.id) {
                p.from = v.clone();
            }
        }
    }
    Ok(pkgs)
}

/// Genau diese Snaps aktualisieren (root).
pub fn refresh(names: &[String]) -> Result<()> {
    if let Some(bad) = names.iter().find(|n| !is_snap_name(n)) {
        bail!("Ungültiger Snap-Name: {bad}");
    }
    let mut args = vec!["refresh", "--"];
    args.extend(names.iter().map(String::as_str));
    let st = proc::status(SNAP, &args, INSTALL_TIMEOUT, "snap refresh")?;
    if !st.success() {
        bail!("snap refresh fehlgeschlagen ({st})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_refresh_list() {
        let text = "\
Name     Version        Rev    Size   Publisher   Notes
firefox  133.0.3-1      5437   281MB  mozilla✓    -
core22   20241119       1722   77MB   canonical✓  base
";
        let p = parse_refresh_list(text);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].id.as_str(), p[0].to.as_str()), ("firefox", "133.0.3-1"));
        assert_eq!(p[1].id, "core22");
        assert!(parse_refresh_list("All snaps up to date.\n").is_empty());
    }

    #[test]
    fn parses_installed_versions() {
        let text = "\
Name     Version   Rev   Tracking         Publisher   Notes
firefox  132.0-1   5273  latest/stable/…  mozilla✓    -
";
        assert_eq!(parse_list(text), vec![("firefox".to_string(), "132.0-1".to_string())]);
    }

    #[test]
    fn checks_snap_names() {
        assert!(is_snap_name("firefox") && is_snap_name("core22") && is_snap_name("gnome-42-2204"));
        for bad in ["", "x", "-x", "Firefox", "a b", "--amend", "x;y"] {
            assert!(!is_snap_name(bad), "{bad}");
        }
    }
}
