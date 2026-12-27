//! Settings from the process environment and an optional config file.
//!
//! Real environment variables always take precedence over the file.

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::json::{Value, ValueExt};

#[derive(Debug, Clone)]
pub struct RedisConfig {
    pub host: String,
    pub port: u16,
    pub db: u32,
    pub password: Option<String>,
    pub username: Option<String>,
    pub timeout: Duration,
    pub connect_timeout: Duration,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub use_cache: bool,
    pub cache_dir: PathBuf,
    pub cache_expiry: Duration,
    pub use_redis: bool,
    pub redis_prefix: String,
    pub redis: RedisConfig,
    pub download_path: Option<PathBuf>,
    pub download_in_subfolder: bool,
    pub base_url: String,
    pub source: Option<PathBuf>,
}

fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn home() -> PathBuf {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// Config file locations, in priority order.
fn candidates() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut out = Vec::new();
    if cfg!(windows) {
        for var in ["APPDATA", "USERPROFILE"] {
            if let Some(v) = env::var_os(var) {
                dirs.push(PathBuf::from(v).join(".pypi_info"));
            }
        }
        out.extend(dirs.iter().map(|d| d.join(".env")));
    } else {
        let h = home();
        dirs = vec![
            h.join(".pypi_info"),
            h.join(".config/.pypi_info"),
            h.join(".config"),
        ];
        out.extend(dirs.iter().map(|d| d.join(".env")));
    }
    for ext in ["ini", "toml", "json", "yml"] {
        out.extend(dirs.iter().map(|d| d.join(format!("pipinfo.{ext}"))));
    }
    out
}

/// Read flat `KEY=value`, `key: value` or flat JSON settings.
pub fn parse_settings(text: &str, is_json: bool) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let text = text.trim_start_matches('\u{feff}');
    if is_json {
        if let Ok(v) = serde_json::from_str::<Value>(text) {
            for (k, v) in v.members() {
                let s = match v {
                    Value::String(s) => s.clone(),
                    Value::Bool(b) => b.to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                map.insert(k.to_ascii_uppercase(), s);
            }
        }
        return map;
    }
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';', '[']) {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some(i) = line.find(['=', ':']) else {
            continue;
        };
        let key = line[..i].trim().to_ascii_uppercase();
        let mut value = line[i + 1..].trim();
        let quoted = ['"', '\''].iter().find_map(|&q| {
            value
                .strip_prefix(q)
                .and_then(|r| r.split_once(q))
                .map(|(inner, _)| inner)
        });
        if let Some(inner) = quoted {
            value = inner;
        } else if let Some((v, _)) = value.split_once(" #") {
            value = v.trim_end();
        }
        map.insert(key, value.to_string());
    }
    map
}

/// Parse `redis://[[user]:password@|password@]host[:port][/db]` into `cfg`.
fn apply_redis_url(cfg: &mut RedisConfig, url: &str) -> bool {
    let Some(rest) = url.strip_prefix("redis://") else {
        return false;
    };
    let (auth, rest) = rest
        .rsplit_once('@')
        .map_or((None, rest), |(a, r)| (Some(a), r));
    let (addr, db) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match addr.rsplit_once(':') {
        Some((h, p)) if !p.ends_with(']') => match p.parse() {
            Ok(p) => (h, p),
            Err(_) => return false,
        },
        _ => (addr, 6379),
    };
    if host.is_empty() {
        return false;
    }
    cfg.host = host.trim_matches(['[', ']']).to_string();
    cfg.port = port;
    cfg.db = db.parse().unwrap_or(0);
    if let Some(auth) = auth {
        let (user, pass) = auth.split_once(':').unwrap_or(("", auth));
        cfg.username = (!user.is_empty()).then(|| user.to_string());
        cfg.password = (!pass.is_empty()).then(|| pass.to_string());
    }
    true
}

impl Config {
    /// Load settings from the environment and the first config file found.
    pub fn load() -> Self {
        let source = env::var_os("PIPINFO_CONFIG")
            .map(PathBuf::from)
            .or_else(|| candidates().into_iter().find(|p| p.is_file()));
        let file = source.as_deref().map(read_file).unwrap_or_default();
        let mut cfg = Self::from_lookup(|k| env::var(k).ok().or_else(|| file.get(k).cloned()));
        cfg.source = source;
        cfg
    }

    /// Build settings from any key lookup function.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());
        let flag = |k: &str, d: bool| get(k).map_or(d, |v| truthy(&v));
        let num = |k: &str, d: u64| get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(d);

        let mut redis = RedisConfig {
            host: get("PYPI_INFO_REDIS_HOST").unwrap_or_else(|| "127.0.0.1".into()),
            port: u16::try_from(num("PYPI_INFO_REDIS_PORT", 6379)).unwrap_or(6379),
            db: u32::try_from(num("PYPI_INFO_REDIS_DB", 0)).unwrap_or(0),
            password: get("PYPI_INFO_REDIS_PASSWORD"),
            username: None,
            timeout: Duration::from_secs(num("PYPI_INFO_REDIS_TIMEOUT", 5).max(1)),
            connect_timeout: Duration::from_secs(num("PYPI_INFO_REDIS_CONNECT_TIMEOUT", 5).max(1)),
        };
        if let Some(url) = get("PYPI_INFO_REDIS_URL") {
            apply_redis_url(&mut redis, &url);
        }

        Config {
            use_cache: flag("USE_CACHE", true),
            cache_dir: get("CACHE_DIR")
                .map_or_else(|| home().join(".pypi_info").join("cache"), PathBuf::from),
            cache_expiry: Duration::from_secs(num("CACHE_EXPIRY", 3600)),
            use_redis: flag("USE_REDIS", true),
            redis_prefix: get("REDIS_PREFIX").unwrap_or_else(|| "pipr_cache:".into()),
            redis,
            download_path: get("DOWNLOAD_PATH").map(PathBuf::from),
            download_in_subfolder: flag("DOWNLOAD_IN_SUBFOLDER", true),
            base_url: get("PIPINFO_BASE_URL")
                .unwrap_or_else(|| "https://pypi.org".into())
                .trim_end_matches('/')
                .to_string(),
            source: None,
        }
    }
}

fn read_file(path: &Path) -> HashMap<String, String> {
    let is_json = path.extension().is_some_and(|e| e == "json");
    std::fs::read_to_string(path)
        .map(|t| parse_settings(&t, is_json))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_env_yaml_and_json() {
        let m = parse_settings(
            "# c\nexport USE_CACHE='false'\ncache_expiry: 7 # s\n",
            false,
        );
        assert_eq!(m["USE_CACHE"], "false");
        assert_eq!(m["CACHE_EXPIRY"], "7");
        assert_eq!(
            parse_settings(r#"{"use_redis":false}"#, true)["USE_REDIS"],
            "false"
        );
    }

    #[test]
    fn redis_url_overrides_fields() {
        let c = Config::from_lookup(|k| {
            (k == "PYPI_INFO_REDIS_URL").then(|| "redis://s3cret@cache:7000/2".into())
        });
        assert_eq!(
            (c.redis.host.as_str(), c.redis.port, c.redis.db),
            ("cache", 7000, 2)
        );
        assert_eq!(c.redis.password.as_deref(), Some("s3cret"));
    }
}
