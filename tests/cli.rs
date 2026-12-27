//! End-to-end tests of the binary against a local mock of PyPI.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

const WHEEL: &[u8] = b"wheel-bytes";

fn mock() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let url = base.clone();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let url = url.clone();
            thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut header = String::new();
                while reader.read_line(&mut header).unwrap_or(0) > 2 {
                    header.clear();
                }
                let path = first.split(' ').nth(1).unwrap_or("");
                let (status, body) = route(path, &url);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            });
        }
    });
    base
}

fn package(name: &str, url: &str, digest: &str) -> Vec<u8> {
    format!(
        r#"{{"info":{{"name":"{name}","version":"1.2.0","summary":"A \u001b[31mdemo","author":"Ann",
"requires_python":">=3.8","requires_dist":["idna>=2","pytest; extra == \"test\""],
"classifiers":["Topic :: Internet"],"project_urls":{{"Homepage":"https://example.org"}}}},
"releases":{{"1.2.0":[{{"filename":"{name}-1.2.0-py3-none-any.whl","packagetype":"bdist_wheel",
"size":11,"url":"{url}/files/w","upload_time_iso_8601":"2026-01-02T00:00:00Z",
"digests":{{"sha256":"{digest}"}}}}]}}}}"#
    )
    .into_bytes()
}

fn route(path: &str, url: &str) -> (u16, Vec<u8>) {
    let good = pipinfo::sha256::hex(WHEEL);
    match path {
        "/pypi/demo/json" => (200, package("demo", url, &good)),
        "/pypi/tampered/json" => (200, package("tampered", url, &"0".repeat(64))),
        "/pypi/broken/json" => (503, Vec::new()),
        "/files/w" => (200, WHEEL.to_vec()),
        "/simple/" => (
            200,
            br#"{"projects":[{"name":"demo"},{"name":"demo-extra"}]}"#.to_vec(),
        ),
        _ => (404, b"{}".to_vec()),
    }
}

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pipinfo-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(base: &str, dir: &Path, args: &[&str]) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_pipinfo"))
        .args(args)
        .current_dir(dir)
        .env("PIPINFO_BASE_URL", base)
        .env("PIPINFO_CONFIG", dir.join("none.env"))
        .env("CACHE_DIR", dir.join("cache"))
        .env("USE_REDIS", "false")
        .env("COLUMNS", "100")
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("DOWNLOAD_PATH")
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (status.code().unwrap(), text(stdout), text(stderr))
}

#[test]
fn overview_sections_and_escape_stripping() {
    let (base, dir) = (mock(), workdir("overview"));
    let (code, out, _) = run(&base, &dir, &["demo"]);
    assert_eq!(code, 0);
    for expected in [
        "Package Information",
        "demo 1.2.0",
        "Recent Releases",
        "Statistics",
    ] {
        assert!(out.contains(expected), "missing {expected}:\n{out}");
    }
    assert!(!out.contains('\x1b'));
}

#[test]
fn requirements_export() {
    let (base, dir) = (mock(), workdir("export"));
    let (code, out, _) = run(&base, &dir, &["demo", "-re", "-E", "deps.txt"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Testing Dependencies (1)"));
    let exported = std::fs::read_to_string(dir.join("deps.txt")).unwrap();
    assert_eq!(exported, "idna>=2\npytest; extra == \"test\"\n");
}

#[test]
fn download_verifies_digest() {
    let (base, dir) = (mock(), workdir("download"));
    let (code, _, err) = run(&base, &dir, &["demo", "-d", "-p", "out"]);
    assert_eq!(code, 0, "{err}");
    let file = dir.join("out/demo/demo-1.2.0-py3-none-any.whl");
    assert_eq!(std::fs::read(file).unwrap(), WHEEL);

    let (code, _, err) = run(&base, &dir, &["tampered", "-d", "-p", "out"]);
    assert_eq!(code, 1);
    assert!(err.contains("SHA-256 mismatch"), "{err}");
    let left = std::fs::read_dir(dir.join("out/tampered")).unwrap().count();
    assert_eq!(left, 0, "no partial or unverified files may remain");
}

#[test]
fn check_exit_codes_and_json() {
    let (base, dir) = (mock(), workdir("check"));
    let check = |content: &str| {
        std::fs::write(dir.join("r.txt"), content).unwrap();
        run(&base, &dir, &["-c", "r.txt", "--retries", "1", "--json"])
    };
    assert_eq!(check("demo\n").0, 0);
    assert_eq!(check("demo\nnope\n").0, 1);
    let (code, out, _) = check("demo\nnope\nbroken\n");
    assert_eq!(code, 2);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let states: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["status"].as_str())
        .collect();
    assert_eq!(states, ["exist", "not_found", "error"]);
}

#[test]
fn unknown_name_lists_matches_without_choosing() {
    let (base, dir) = (mock(), workdir("search"));
    let (code, out, err) = run(&base, &dir, &["dem"]);
    assert_eq!(code, 1);
    assert!(out.contains("demo-extra"), "{out}");
    assert!(err.contains("not running interactively"), "{err}");
}

#[test]
fn usage_errors() {
    let dir = workdir("usage");
    assert_eq!(run("http://127.0.0.1:1", &dir, &["--bogus"]).0, 2);
    assert_eq!(run("http://127.0.0.1:1", &dir, &["-V"]).0, 0);
    assert_eq!(run("http://127.0.0.1:1", &dir, &["-c", "missing.txt"]).0, 1);
}
