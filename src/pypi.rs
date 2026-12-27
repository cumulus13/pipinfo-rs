//! PyPI client: metadata, search, existence checks and release files.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::cache::Cache;
use crate::config::Config;
use crate::http::Http;
use crate::json::{Value, ValueExt};
use crate::requirements::{is_valid_name, normalize};
use crate::ui;

#[derive(Debug, PartialEq)]
pub enum FetchError {
    NotFound,
    Other(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::NotFound => f.write_str("not found on PyPI"),
            FetchError::Other(e) => f.write_str(e),
        }
    }
}

pub struct Package {
    pub data: Value,
    /// The unmodified JSON document.
    pub raw: String,
}

impl Package {
    pub fn info(&self) -> &Value {
        &self.data["info"]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum State {
    #[serde(rename = "exist")]
    Found,
    #[serde(rename = "not_found")]
    Missing,
    #[serde(rename = "error")]
    Error,
}

#[derive(Debug, serde::Serialize)]
pub struct CheckResult {
    pub name: String,
    #[serde(rename = "status")]
    pub state: State,
    pub version: String,
    pub detail: String,
}

/// One distribution file of a release.
pub struct ReleaseFile<'a> {
    pub filename: &'a str,
    pub kind: &'a str,
    pub url: &'a str,
    pub size: u64,
    pub uploaded: &'a str,
    pub sha256: &'a str,
}

pub fn files(release: &Value) -> impl Iterator<Item = ReleaseFile<'_>> {
    release.items().iter().map(|f| ReleaseFile {
        filename: f["filename"].text(),
        kind: f["packagetype"].text(),
        url: f["url"].text(),
        size: f["size"].as_u64().unwrap_or(0),
        uploaded: f["upload_time_iso_8601"].text(),
        sha256: f["digests"]["sha256"].text(),
    })
}

pub struct ReleaseSummary<'a> {
    pub version: &'a str,
    pub uploaded: &'a str,
    pub count: usize,
    pub size: u64,
    pub kinds: Vec<&'a str>,
}

/// All releases, newest upload first.
pub fn release_summaries(data: &Value) -> Vec<ReleaseSummary<'_>> {
    let mut out: Vec<_> = data["releases"]
        .members()
        .map(|(version, list)| {
            let mut s = ReleaseSummary {
                version,
                uploaded: "",
                count: 0,
                size: 0,
                kinds: Vec::new(),
            };
            for f in files(list) {
                s.count += 1;
                s.size = s.size.saturating_add(f.size);
                if s.uploaded.is_empty() || (!f.uploaded.is_empty() && f.uploaded < s.uploaded) {
                    s.uploaded = f.uploaded;
                }
                if !s.kinds.contains(&f.kind) {
                    s.kinds.push(f.kind);
                }
            }
            s.kinds.sort_unstable();
            s
        })
        .collect();
    out.sort_by(|a, b| b.uploaded.cmp(a.uploaded));
    out
}

/// Higher is better; `None` means the wheel cannot run on this platform.
fn wheel_score(filename: &str, os: &str, arch: &str) -> Option<u8> {
    let platform = filename.strip_suffix(".whl")?.rsplit('-').next()?;
    if platform == "any" {
        return Some(3);
    }
    let os_ok = match os {
        "windows" => platform.starts_with("win"),
        "macos" => platform.starts_with("macosx"),
        "linux" => platform.contains("linux"),
        _ => false,
    };
    let arch_ok = match arch {
        "x86_64" => ["x86_64", "amd64", "universal2"]
            .iter()
            .any(|a| platform.contains(a)),
        "aarch64" => ["aarch64", "arm64", "universal2"]
            .iter()
            .any(|a| platform.contains(a)),
        "x86" => platform == "win32" || platform.contains("i686"),
        _ => false,
    };
    (os_ok && arch_ok).then_some(2)
}

/// Pick a universal or platform wheel, then an sdist, then anything.
pub fn select_file<'a>(release: &'a Value, os: &str, arch: &str) -> Option<ReleaseFile<'a>> {
    let mut best: Option<(u8, ReleaseFile<'a>)> = None;
    for f in files(release) {
        let score =
            wheel_score(f.filename, os, arch).unwrap_or_else(|| u8::from(f.kind == "sdist"));
        if best.as_ref().map_or(true, |(s, _)| score > *s) {
            best = Some((score, f));
        }
    }
    best.map(|(_, f)| f)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let next = (diagonal + usize::from(ca != cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// Rank index names against a query: exact, prefix, substring, all words, typo.
pub fn rank<'a>(names: impl Iterator<Item = &'a str>, query: &str, limit: usize) -> Vec<String> {
    let q = normalize(&query.split_whitespace().collect::<Vec<_>>().join("-"));
    if q.is_empty() {
        return Vec::new();
    }
    let words: Vec<&str> = q.split('-').collect();
    let fuzz = match q.len() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    let mut hits: Vec<(u8, usize, &str)> = names
        .filter_map(|name| {
            let n = normalize(name);
            let class = if n == q {
                0
            } else if fuzz > 0 && n.len().abs_diff(q.len()) <= fuzz && levenshtein(&n, &q) <= fuzz {
                1
            } else if n.starts_with(&q) {
                2
            } else if n.contains(&q) {
                3
            } else if words.len() > 1 && words.iter().all(|w| n.contains(w)) {
                4
            } else {
                return None;
            };
            Some((class, n.len(), name))
        })
        .collect();
    hits.sort_unstable();
    hits.into_iter()
        .take(limit)
        .map(|h| h.2.to_string())
        .collect()
}

#[derive(serde::Deserialize)]
struct Index {
    projects: Vec<Project>,
}

#[derive(serde::Deserialize)]
struct Project {
    name: String,
}

/// Newline-separated project names from the Simple API JSON.
fn index_names(body: &[u8]) -> Result<String, String> {
    let index: Index = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(index
        .projects
        .into_iter()
        .filter(|p| is_valid_name(&p.name))
        .map(|p| p.name + "\n")
        .collect())
}

/// Common naming conventions, used when the index is unavailable.
fn guesses(query: &str) -> Vec<String> {
    let q = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase();
    let mut out: Vec<String> = [
        "{}",
        "python-{}",
        "{}-python",
        "py{}",
        "py-{}",
        "{}py",
        "{}-py",
        "{}2",
        "{}3",
    ]
    .iter()
    .map(|p| p.replace("{}", &q))
    .collect();
    let alias: &[&str] = match q.as_str() {
        "bs4" | "beautifulsoup" => &["beautifulsoup4"],
        "pil" => &["pillow"],
        "cv2" => &["opencv-python", "opencv-contrib-python"],
        "skimage" => &["scikit-image"],
        "sklearn" => &["scikit-learn"],
        "pd" => &["pandas"],
        "np" => &["numpy"],
        "moviedb" => &["tmdbsimple", "themoviedb"],
        _ => &[],
    };
    out.extend(alias.iter().map(|s| (*s).to_string()));
    out
}

pub struct Client {
    pub http: Http,
    pub cache: Cache,
    base_url: String,
    pub debug: bool,
}

impl Client {
    pub fn new(cfg: &Config, cache: Cache, debug: bool) -> Result<Self, String> {
        Ok(Client {
            http: Http::new(&cfg.base_url)?,
            cache,
            base_url: cfg.base_url.clone(),
            debug,
        })
    }

    fn url(&self, name: &str) -> String {
        format!("{}/pypi/{name}/json", self.base_url)
    }

    /// Cached package metadata.
    pub fn package(&self, name: &str) -> Result<Package, FetchError> {
        if !is_valid_name(name) {
            return Err(FetchError::NotFound);
        }
        let key = format!("package_info:{}:{}", self.base_url, normalize(name));
        if let Some(raw) = self.cache.get(&key) {
            if let Ok(data) = serde_json::from_str(&raw) {
                return Ok(Package { data, raw });
            }
        }
        let res = self
            .http
            .get(&self.url(name), "application/json", Duration::from_secs(15))
            .map_err(FetchError::Other)?;
        match res.status {
            200 => {
                let raw = String::from_utf8(res.body)
                    .map_err(|_| FetchError::Other("response is not UTF-8".into()))?;
                let data =
                    serde_json::from_str(&raw).map_err(|e| FetchError::Other(e.to_string()))?;
                self.cache.put(&key, &raw);
                Ok(Package { data, raw })
            }
            404 => Err(FetchError::NotFound),
            s => Err(FetchError::Other(format!("HTTP {s}"))),
        }
    }

    /// Query PyPI directly (never cached), retrying transient failures.
    pub fn check(
        &self,
        name: &str,
        retries: u32,
        timeout: Duration,
        mut on_retry: impl FnMut(u32, &str),
    ) -> CheckResult {
        let result = |state, version: &str, detail| CheckResult {
            name: name.to_string(),
            state,
            version: version.to_string(),
            detail,
        };
        let retries = retries.max(1);
        let mut last = String::from("unknown error");
        for attempt in 1..=retries {
            let start = Instant::now();
            let secs = || start.elapsed().as_secs_f32();
            match self.http.get(&self.url(name), "application/json", timeout) {
                Ok(r) if r.status == 200 => match serde_json::from_slice::<Value>(&r.body) {
                    Ok(v) if !v["info"]["version"].text().is_empty() => {
                        let detail = format!(
                            "HTTP 200, {} KB, {:.2}s, attempt {attempt}",
                            r.body.len() / 1024,
                            secs()
                        );
                        return result(State::Found, v["info"]["version"].text(), detail);
                    }
                    Ok(_) => last = "response has no info.version".into(),
                    Err(e) => last = e.to_string(),
                },
                Ok(r) if r.status == 404 => {
                    return result(State::Missing, "-", format!("HTTP 404, {:.2}s", secs()));
                }
                Ok(r) => {
                    last = format!("HTTP {}", r.status);
                    if !matches!(r.status, 429 | 500 | 502 | 503 | 504) {
                        break;
                    }
                }
                Err(e) => last = e,
            }
            on_retry(attempt, &last);
            if attempt < retries {
                thread::sleep(Duration::from_secs(1 << attempt.min(3)));
            }
        }
        result(State::Error, "-", last)
    }

    /// Project names from the official Simple API, cached between runs.
    fn index(&self) -> Result<String, String> {
        let key = format!("simple_index:{}", self.base_url);
        if let Some(names) = self.cache.get(&key) {
            return Ok(names);
        }
        let url = format!("{}/simple/", self.base_url);
        let res = self.http.get(
            &url,
            "application/vnd.pypi.simple.v1+json",
            Duration::from_secs(120),
        )?;
        if res.status != 200 {
            return Err(format!("HTTP {} from the package index", res.status));
        }
        let names = index_names(&res.body)?;
        if names.is_empty() {
            return Err("package index returned no names".into());
        }
        self.cache.put(&key, &names);
        Ok(names)
    }

    /// Candidate package names for a query.
    pub fn search(&self, query: &str, limit: usize) -> Vec<String> {
        match self.index() {
            Ok(names) => rank(names.lines(), query, limit),
            Err(e) => {
                ui::warn(&format!("index unavailable ({e}); trying name patterns"));
                let mut found = Vec::new();
                for guess in guesses(query) {
                    if found.len() < limit
                        && self.package(&guess).is_ok()
                        && !found.contains(&guess)
                    {
                        found.push(guess);
                    }
                }
                found
            }
        }
    }

    /// Download `file` into `dir`, verifying its SHA-256 before publishing it.
    pub fn download(
        &self,
        file: &ReleaseFile,
        dir: &Path,
        progress: impl FnMut(u64),
    ) -> Result<PathBuf, String> {
        let name = file.filename;
        // The name comes from the server and must stay inside `dir`.
        if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':', '\0']) {
            return Err(format!("unsafe file name from server: {name:?}"));
        }
        if file.sha256.len() != 64 {
            return Err("server did not provide a SHA-256 digest".into());
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let dest = dir.join(name);
        let part = dir.join(format!("{name}.{}.part", std::process::id()));
        let outcome = self.fetch_to(file, &part, progress).and_then(|()| {
            std::fs::rename(&part, &dest).map_err(|e| format!("cannot save file: {e}"))
        });
        if outcome.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        outcome.map(|()| dest)
    }

    fn fetch_to(
        &self,
        file: &ReleaseFile,
        part: &Path,
        progress: impl FnMut(u64),
    ) -> Result<(), String> {
        let mut out = std::fs::File::create(part).map_err(|e| e.to_string())?;
        let digest = self.http.download(file.url, &mut out, progress)?;
        if !digest.eq_ignore_ascii_case(file.sha256) {
            return Err(format!(
                "SHA-256 mismatch: expected {}, got {digest}",
                file.sha256
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_matches() {
        let names = ["flask-login", "Flask", "aflask", "django", "flsk"];
        assert_eq!(
            rank(names.into_iter(), "flask", 10),
            ["Flask", "flsk", "aflask", "flask-login"]
        );
        assert_eq!(rank(names.into_iter(), "login flask", 10), ["flask-login"]);
        assert!(rank(names.into_iter(), "  ", 10).is_empty());
    }

    #[test]
    fn selects_compatible_wheel_then_sdist() {
        let v: Value = serde_json::from_str(
            r#"[{"filename":"a-1.tar.gz","packagetype":"sdist"},
                {"filename":"a-1-cp313-cp313-win_amd64.whl","packagetype":"bdist_wheel"},
                {"filename":"a-1-cp313-cp313-manylinux_2_28_x86_64.whl","packagetype":"bdist_wheel"}]"#,
        )
        .unwrap();
        let pick = |os, arch| select_file(&v, os, arch).unwrap().filename;
        assert!(pick("linux", "x86_64").contains("manylinux"));
        assert!(pick("windows", "x86_64").contains("win_amd64"));
        assert_eq!(pick("macos", "aarch64"), "a-1.tar.gz");
    }

    #[test]
    fn reads_index_names() {
        let body = r#"{"meta":{},"projects":[{"_last-serial":1,"name":"a"},{"name": "b-c"}]}"#;
        assert_eq!(index_names(body.as_bytes()).unwrap(), "a\nb-c\n");
    }
}
