//! HTTP(S) through `reqwest` with rustls.

use std::error::Error as _;
use std::io::{Read, Write};
use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::header::ACCEPT;
use sha2::{Digest, Sha256};

use crate::sha256;

pub const USER_AGENT: &str = concat!(
    "pipinfo/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/cumulus13/pipinfo-rs)"
);

/// Upper bound for a metadata or index response.
const MAX_BODY: u64 = 256 * 1024 * 1024;
/// Upper bound for one whole file download.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Http {
    client: Client,
}

/// `reqwest` errors hide their cause, so include the whole source chain.
fn describe(error: reqwest::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    message
}

impl Http {
    /// Plain HTTP is only permitted when the base URL itself is `http://`.
    pub fn new(base_url: &str) -> Result<Self, String> {
        Client::builder()
            .user_agent(USER_AGENT)
            .https_only(!base_url.starts_with("http://"))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map(|client| Http { client })
            .map_err(describe)
    }

    pub fn get(&self, url: &str, accept: &str, timeout: Duration) -> Result<Response, String> {
        let response = self
            .client
            .get(url)
            .header(ACCEPT, accept)
            .timeout(timeout)
            .send()
            .map_err(describe)?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        response
            .take(MAX_BODY + 1)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
        if body.len() as u64 > MAX_BODY {
            return Err("response is too large".into());
        }
        Ok(Response { status, body })
    }

    /// Stream `url` into `out` and return the SHA-256 of the bytes written.
    pub fn download(
        &self,
        url: &str,
        out: &mut impl Write,
        mut progress: impl FnMut(u64),
    ) -> Result<String, String> {
        let mut response = self
            .client
            .get(url)
            .timeout(DOWNLOAD_TIMEOUT)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(describe)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        loop {
            let n = match response.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.to_string()),
            };
            hasher.update(&buffer[..n]);
            out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(done);
        }
        out.flush().map_err(|e| e.to_string())?;
        Ok(sha256::to_hex(&hasher.finalize()))
    }
}
