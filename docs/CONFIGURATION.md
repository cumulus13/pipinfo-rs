# Configuration

Process environment variables override the config file.

## Config file

Only the first file found is used. `PIPINFO_CONFIG=/path/to/file` overrides the search.

| Linux / macOS | Windows |
|---|---|
| `~/.pypi_info/.env` | `%APPDATA%\.pypi_info\.env` |
| `~/.config/.pypi_info/.env` | `%USERPROFILE%\.pypi_info\.env` |
| `~/.config/.env` | |

Then `pipinfo.ini`, `.toml`, `.json` and `.yml` in the same directories.

Only **flat** settings are read: `KEY=value`, `key: value`, or a flat JSON object.
Section headers are ignored and nested structures are not supported. Keys are
case-insensitive in files.

Unlike the Python version, a `.env` next to the program is not loaded.

## Settings

| Variable | Default | Description |
|---|---|---|
| `USE_CACHE` | `true` | File cache |
| `CACHE_DIR` | `~/.pypi_info/cache` | Cache directory |
| `CACHE_EXPIRY` | `3600` | Lifetime in seconds; `0` disables writing |
| `USE_REDIS` | `true` | Use Redis when reachable |
| `REDIS_PREFIX` | `pipr_cache:` | Key prefix |
| `PYPI_INFO_REDIS_HOST` | `127.0.0.1` | |
| `PYPI_INFO_REDIS_PORT` | `6379` | |
| `PYPI_INFO_REDIS_DB` | `0` | |
| `PYPI_INFO_REDIS_PASSWORD` | empty | |
| `PYPI_INFO_REDIS_TIMEOUT` | `5` | Read/write timeout, seconds |
| `PYPI_INFO_REDIS_CONNECT_TIMEOUT` | `5` | Seconds |
| `PYPI_INFO_REDIS_URL` | empty | `redis://[[user]:password@]host[:port][/db]`; overrides the fields above. TLS (`rediss://`) is not supported |
| `DOWNLOAD_PATH` | unset | Overrides `-p` |
| `DOWNLOAD_IN_SUBFOLDER` | `true` | Per-package subdirectory |
| `PIPINFO_BASE_URL` | `https://pypi.org` | Mirror providing `/pypi/<name>/json` and `/simple/` |
| `PIPINFO_DEBUG` | unset | Same as `--debug` |
| `PIPINFO_GUI_PORT` | random | Web interface port |
| `PIPINFO_NO_BROWSER` | unset | Do not open a browser |

Boolean true values: `1`, `true`, `yes`, `on`.

Setting `PIPINFO_BASE_URL` to an `http://` address permits unencrypted traffic,
including downloads. Use it only for a mirror you trust on a trusted network.

## Example

```env
USE_CACHE=true
CACHE_EXPIRY=7200
USE_REDIS=false
DOWNLOAD_IN_SUBFOLDER=1
```

## Caching

Package documents and the search name list are cached in Redis (if available)
and as JSON files. Only fresh network responses are stored, so reading an entry
never extends its life. A cache failure never fails a command.
