//! Two-level cache: optional Redis in front of JSON files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use redis::Commands;

use crate::config::{Config, RedisConfig};
use crate::sha256;

pub struct Cache {
    dir: Option<PathBuf>,
    expiry: Duration,
    prefix: String,
    redis: Option<Mutex<redis::Connection>>,
}

fn connect(cfg: &RedisConfig) -> Result<redis::Connection, String> {
    let host = if cfg.host.contains(':') {
        format!("[{}]", cfg.host)
    } else {
        cfg.host.clone()
    };
    let mut url = reqwest::Url::parse(&format!("redis://{host}:{}/{}", cfg.port, cfg.db))
        .map_err(|e| e.to_string())?;
    if let Some(user) = &cfg.username {
        url.set_username(user).map_err(|()| "invalid Redis user")?;
    }
    if let Some(password) = &cfg.password {
        url.set_password(Some(password))
            .map_err(|()| "invalid Redis password")?;
    }
    let connection = redis::Client::open(url.as_str())
        .and_then(|c| c.get_connection_with_timeout(cfg.connect_timeout))
        .map_err(|e| e.to_string())?;
    connection
        .set_read_timeout(Some(cfg.timeout))
        .and_then(|()| connection.set_write_timeout(Some(cfg.timeout)))
        .map_err(|e| e.to_string())?;
    Ok(connection)
}

/// Write through a temporary file so readers never see partial content.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let mut tmp = path.as_os_str().to_owned();
    let unique = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    tmp.push(format!(".{}-{unique}.tmp", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

impl Cache {
    pub fn new(cfg: &Config, debug: bool) -> Self {
        let redis = cfg
            .use_redis
            .then(|| connect(&cfg.redis))
            .and_then(|r| match r {
                Ok(r) => Some(Mutex::new(r)),
                Err(e) => {
                    if debug {
                        eprintln!("debug: Redis unavailable, using file cache: {e}");
                    }
                    None
                }
            });
        Cache {
            dir: cfg.use_cache.then(|| cfg.cache_dir.clone()),
            expiry: cfg.cache_expiry,
            prefix: cfg.redis_prefix.clone(),
            redis,
        }
    }

    /// A cache that stores nothing.
    pub fn disabled() -> Self {
        Cache {
            dir: None,
            expiry: Duration::ZERO,
            prefix: String::new(),
            redis: None,
        }
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        let dir = self.dir.as_ref()?;
        Some(dir.join(format!("{}.json", &sha256::hex(key.as_bytes())[..32])))
    }

    pub fn get(&self, key: &str) -> Option<String> {
        let redis_key = format!("{}{key}", self.prefix);
        let cached = self.redis.as_ref().and_then(|r| {
            let mut connection = r.lock().ok()?;
            connection
                .get::<_, Option<String>>(&redis_key)
                .ok()
                .flatten()
        });
        if let Some(v) = cached {
            return Some(v);
        }
        let path = self.path(key)?;
        let age = fs::metadata(&path).ok()?.modified().ok()?.elapsed().ok()?;
        if age >= self.expiry {
            let _ = fs::remove_file(&path);
            return None;
        }
        fs::read_to_string(path).ok()
    }

    /// Store a fresh network result. Cache hits must not be re-saved.
    pub fn put(&self, key: &str, value: &str) {
        let ttl = self.expiry.as_secs();
        if ttl == 0 {
            return;
        }
        let redis_key = format!("{}{key}", self.prefix);
        if let Some(Ok(mut connection)) = self.redis.as_ref().map(Mutex::lock) {
            // Best effort: the file cache below still works if this fails.
            let _ = connection.set_ex::<_, _, ()>(&redis_key, value, ttl);
        }
        if let Some(path) = self.path(key) {
            // Caching is best effort; a read-only disk must not break lookups.
            let _ = write_atomic(&path, value.as_bytes());
        }
    }
}
