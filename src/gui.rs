//! Local web interface, the counterpart of the original PyQt5 window.
//!
//! The server listens on loopback only and validates the `Host` header to
//! block DNS rebinding. Package metadata is rendered as text, never as HTML.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::pypi::{Client, FetchError};
use crate::requirements::is_valid_name;
use crate::ui;

const PAGE: &str = include_str!("../assets/gui.html");
const CSP: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
                   connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Serve until interrupted.
pub fn serve(client: &Client, package: Option<&str>) -> io::Result<()> {
    let port = std::env::var("PIPINFO_GUI_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let port = listener.local_addr()?.port();
    let initial = package.filter(|p| is_valid_name(p)).unwrap_or("pip");
    let url = format!("http://127.0.0.1:{port}/#{initial}");
    ui::emit(&format!(
        "💻 Web interface: {url}\n   Press Ctrl+C to stop."
    ));
    if std::env::var_os("PIPINFO_NO_BROWSER").is_none() {
        open_browser(&url);
    }
    thread::scope(|scope| {
        for stream in listener.incoming().flatten() {
            scope.spawn(move || {
                // A dropped connection only affects that request.
                let _ = handle(client, stream, port);
            });
        }
    });
    Ok(())
}

/// The URL contains only a validated package name, so it is shell-safe.
fn open_browser(url: &str) {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("cmd", &["/C", "start", ""])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    let spawned = Command::new(program)
        .args(args)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = spawned {
        thread::spawn(move || child.wait());
    }
}

fn handle(client: &Client, mut stream: TcpStream, port: u16) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new((&stream).take(16 * 1024));
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut host = String::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = header.split_once(':') {
            if k.eq_ignore_ascii_case("host") {
                host = v.trim().to_string();
            }
        }
    }
    let mut parts = request.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (status, kind, body) = route(client, method, path, &host, port);
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\n\
         Content-Security-Policy: {CSP}\r\nX-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body.as_bytes())
}

fn route(
    client: &Client,
    method: &str,
    path: &str,
    host: &str,
    port: u16,
) -> (&'static str, &'static str, String) {
    let error = |status, message: &str| {
        (
            status,
            "application/json",
            serde_json::json!({ "error": message }).to_string(),
        )
    };
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return error("403 Forbidden", "forbidden host");
    }
    if method != "GET" {
        return error("405 Method Not Allowed", "only GET is supported");
    }
    if path == "/" {
        return ("200 OK", "text/html", PAGE.to_string());
    }
    match path.strip_prefix("/api/package/") {
        Some(name) if is_valid_name(name) => match client.package(name) {
            Ok(p) => ("200 OK", "application/json", p.raw),
            Err(FetchError::NotFound) => error("404 Not Found", "package not found on PyPI"),
            Err(FetchError::Other(e)) => error("502 Bad Gateway", &e),
        },
        Some(_) => error("400 Bad Request", "invalid package name"),
        None => error("404 Not Found", "not found"),
    }
}
