//! Systempakete über apt (Ubuntu, Debian und Abwandlungen wie Linux Mint).
//!
//! Gesucht wird mit `apt-get --simulate --with-new-pkgs upgrade`: Das geht ohne Rootrechte, hat eine
//! stabile Ausgabe (`Inst …`-Zeilen) und entspricht dem, was `apt upgrade` installieren würde.

use super::proc::{self, APT_GET, INSTALL_TIMEOUT, QUERY_TIMEOUT};
use super::Pkg;
use anyhow::{bail, Result};

/// Gültiger Paketname (Debian-Regeln), optional mit Architektur (`libc6:i386`).
pub fn is_package_name(s: &str) -> bool {
    let (name, arch) = match s.split_once(':') {
        Some((n, a)) => (n, Some(a)),
        None => (s, None),
    };
    let name_ok = name.len() >= 2
        && name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
    let arch_ok = arch.is_none_or(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
    name_ok && arch_ok
}

/// `Inst name [alt] (neu Quelle [arch])` → Paket. Neue Abhängigkeiten (ohne `[alt]`) zählen nicht –
/// sie kommen beim Aktualisieren von selbst mit.
pub fn parse_simulation(text: &str) -> Vec<Pkg> {
    text.lines()
        .filter_map(|l| {
            let rest = l.strip_prefix("Inst ")?;
            let (name, rest) = rest.split_once(' ')?;
            let rest = rest.strip_prefix('[')?;
            let (from, rest) = rest.split_once(']')?;
            let to = rest.trim_start().strip_prefix('(')?.split_whitespace().next()?;
            is_package_name(name).then(|| Pkg {
                id: name.to_string(),
                name: name.to_string(),
                from: from.to_string(),
                to: to.to_string(),
            })
        })
        .collect()
}

pub fn available() -> bool {
    proc::available(APT_GET)
}

/// Veraltete Systempakete (ohne Rootrechte; nutzt den zuletzt geladenen Paketindex).
pub fn list() -> Result<Vec<Pkg>> {
    let out = proc::output(
        APT_GET,
        &["--simulate", "--with-new-pkgs", "upgrade"],
        QUERY_TIMEOUT,
        "apt-get",
    )?;
    if !out.status.success() {
        bail!("apt-get: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(parse_simulation(&String::from_utf8_lossy(&out.stdout)))
}

/// Paketindex neu laden (root).
pub fn refresh() -> Result<()> {
    let st = proc::status(APT_GET, &["update", "-q"], QUERY_TIMEOUT, "apt-get update")?;
    if !st.success() {
        bail!("apt-get update fehlgeschlagen ({st})");
    }
    Ok(())
}

/// Genau diese Pakete aktualisieren (root). Namen müssen geprüft sein.
pub fn upgrade(names: &[String]) -> Result<()> {
    if let Some(bad) = names.iter().find(|n| !is_package_name(n)) {
        bail!("Ungültiger Paketname: {bad}");
    }
    let mut args = vec![
        "install",
        "--only-upgrade",
        "-y",
        "-q",
        "-o",
        "Dpkg::Options::=--force-confold",
        "--",
    ];
    args.extend(names.iter().map(String::as_str));
    let st = proc::status(APT_GET, &args, INSTALL_TIMEOUT, "apt-get install")?;
    if !st.success() {
        bail!("apt-get fehlgeschlagen ({st})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIM: &str = "\
NOTE: This is only a simulation!
      apt-get needs root privileges for real execution.
Reading package lists...
Calculating upgrade...
The following NEW packages will be installed:
  linux-image-6.8.0-52-generic
Inst linux-image-6.8.0-52-generic (6.8.0-52.53 Ubuntu:24.04/noble-updates [amd64])
Inst bash [5.2.21-2ubuntu4] (5.2.21-2ubuntu4.1 Ubuntu:24.04/noble-updates [amd64])
Inst libc6:i386 [2.39-0ubuntu8.3] (2.39-0ubuntu8.4 Ubuntu:24.04/noble-security [i386]) []
Conf bash (5.2.21-2ubuntu4.1 Ubuntu:24.04/noble-updates [amd64])
";

    #[test]
    fn parses_simulated_upgrade() {
        let p = parse_simulation(SIM);
        assert_eq!(p.len(), 2, "neue Abhängigkeiten zählen nicht");
        assert_eq!(p[0].id, "bash");
        assert_eq!(p[0].from, "5.2.21-2ubuntu4");
        assert_eq!(p[0].to, "5.2.21-2ubuntu4.1");
        assert_eq!(p[1].id, "libc6:i386");
        assert_eq!(p[1].to, "2.39-0ubuntu8.4");
    }

    #[test]
    fn checks_package_names() {
        for ok in ["bash", "libstdc++6", "g++-13", "python3.12", "libc6:i386", "0ad"] {
            assert!(is_package_name(ok), "{ok}");
        }
        for bad in ["", "a", "Bash", "-rf", "x; rm", "a b", "libc6:", "pkg/noble", "--yes"] {
            assert!(!is_package_name(bad), "{bad}");
        }
    }
}
