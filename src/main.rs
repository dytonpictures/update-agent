#[cfg(any(windows, target_os = "linux"))]
mod kern;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win;

/// Versionsanzeige; der Debug-Build ist daran erkennbar.
const VERSION: &str = if cfg!(feature = "debug-tools") {
    concat!(env!("CARGO_PKG_VERSION"), "+debug")
} else {
    env!("CARGO_PKG_VERSION")
};

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    win::cli::main()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn main() {
    eprintln!("Der Update-Agent läuft bisher nur unter Windows und Linux (Ubuntu). macOS folgt später.");
    std::process::exit(2);
}
