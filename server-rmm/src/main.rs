//! Update-Agent RMM – Gerüst für die geplante Serverversion (zentrale Übersicht über alle Agenten).
//!
//! **Noch nicht benutzbar.** Der Dienst beantwortet nur `/health` (für Docker und Überwachung) und zeigt
//! auf `/` einen Hinweis. Es gibt noch keine Anmeldung, keine Daten und keine Verbindung zu Agenten.
//! Plan und Sicherheitsregeln: `server-rmm/README.md`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Standard-Port im Container (über `RMM_ADDR` änderbar, z. B. `127.0.0.1:8080`).
const DEFAULT_ADDR: &str = "0.0.0.0:8080";
/// Größe der gelesenen Anfrage – mehr als die erste Zeile brauchen wir nicht.
const MAX_REQUEST: usize = 8 * 1024;

/// Antwort auf eine Anfragezeile wie `GET /health HTTP/1.1`: (Status, Inhaltstyp, Text).
fn respond(request_line: &str) -> (u16, &'static str, String) {
    let mut parts = request_line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    match (method, path) {
        ("GET" | "HEAD", "/health") => (200, "text/plain; charset=utf-8", "ok\n".into()),
        ("GET" | "HEAD", "/") => (
            200,
            "text/plain; charset=utf-8",
            format!(
                "Update-Agent RMM {VERSION}\n\nNoch nicht benutzbar – dies ist nur das Gerüst der geplanten Serverversion.\n"
            ),
        ),
        ("GET" | "HEAD", _) => (404, "text/plain; charset=utf-8", "Nicht gefunden\n".into()),
        _ => (405, "text/plain; charset=utf-8", "Methode nicht erlaubt\n".into()),
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Bad Request",
    }
}

fn handle(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut buf = vec![0u8; MAX_REQUEST];
    let n = stream.read(&mut buf).unwrap_or(0);
    let text = String::from_utf8_lossy(&buf[..n]);
    let first = text.lines().next().unwrap_or("");
    let (status, kind, body) = respond(first);
    let head = first.starts_with("HEAD ");
    let mut out = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\
         X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\r\n",
        reason(status),
        body.len()
    );
    if !head {
        out.push_str(&body);
    }
    let _ = stream.write_all(out.as_bytes());
}

/// `update-agent-rmm healthcheck`: für Docker (`HEALTHCHECK`) – das Abbild hat kein curl.
fn healthcheck(addr: &str) -> bool {
    let port = addr.rsplit(':').next().unwrap_or("8080");
    let Ok(mut s) = TcpStream::connect(format!("127.0.0.1:{port}")) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    if s.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n").is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = s.read_to_string(&mut answer);
    answer.starts_with("HTTP/1.1 200")
}

fn main() -> std::process::ExitCode {
    let addr = std::env::var("RMM_ADDR").unwrap_or_else(|_| DEFAULT_ADDR.into());
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return if healthcheck(&addr) {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        };
    }
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Kann {addr} nicht öffnen: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    println!("Update-Agent RMM {VERSION} – Gerüst, noch nicht benutzbar. Lauscht auf {addr}.");
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || handle(stream));
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_health_and_hint_only() {
        assert_eq!(respond("GET /health HTTP/1.1").0, 200);
        let (status, _, body) = respond("GET / HTTP/1.1");
        assert_eq!(status, 200);
        assert!(body.contains("Noch nicht benutzbar"));
        assert_eq!(respond("GET /agents HTTP/1.1").0, 404);
        assert_eq!(respond("POST /health HTTP/1.1").0, 405);
        assert_eq!(respond("").0, 405);
    }
}
