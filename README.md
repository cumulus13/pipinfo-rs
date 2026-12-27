# pipinfo

Inspect, search, download and verify PyPI packages from the terminal.
A Rust rewrite of [cumulus13/pipinfo](https://github.com/cumulus13/pipinfo)
with the same layout and options.

- **Self-contained.** Native HTTPS with `reqwest` and rustls; no external programs for network access.
- **Safe by default.** Downloads are SHA-256 verified, metadata is stripped of
  terminal escape sequences, and a guessed package is never used without your choice.
- **CI friendly.** Parallel requirement checks, stable exit codes and `--json`.

## Requirements

- A recent stable Rust and a C compiler to build from source (the TLS library needs one)
- Optional: a Redis server

Python is not needed.

## Install

Download an archive from the Releases page, verify it against `SHA256SUMS`,
and put `pipinfo` on your `PATH`. Or build it:

```bash
cargo install pipinfo      # from crates.io, after the first release
cargo install --path .     # from a checkout
```

The Python tool also installed the aliases `pypinfo` and `pypi-info`. If you want them:

```bash
ln -s "$(command -v pipinfo)" ~/.local/bin/pypinfo          # Linux / macOS
doskey pypinfo=pipinfo $*                                   # Windows cmd
```

## Usage

```text
pipinfo [options] [package ...]
```

```bash
pipinfo requests                      # full overview
pipinfo requests --last               # files of the latest version
pipinfo django --all-versions         # every release
pipinfo celery -r                     # dependencies, grouped
pipinfo celery -re -E celery-deps.txt # ...and export them
pipinfo requests -d -p downloads      # download to downloads/requests/
pipinfo requests -d -v 2.31.0         # a specific version
pipinfo rich --author --home --urls   # quick facts
pipinfo "movie db" --search-only      # search by name
pipinfo -c requirements.txt           # check that every package exists
pipinfo requests -g                   # local web interface
pipinfo requests --json               # raw PyPI metadata
```

## Options

| Option | Description |
|---|---|
| `package ...` | Package names or search queries |
| `-c, --check FILE` | Check that each package in a requirements file exists |
| `-l, --last` | Show only the latest version's files |
| `-A, --all-versions` | Show every release with date, files, size and types |
| `-d, --download` | Download a distribution file |
| `-p, --path PATH` | Download directory (default `.`) |
| `-v, --version-download VERSION` | Version to download (default: latest) |
| `-a, --author` | Author information |
| `-H, --home` | Home page URL |
| `-t, --tags` | Classifiers |
| `-u, --urls` | Project URLs |
| `-s, --search-only` | Show search results only |
| `-r, --requirements` | Dependencies (core, optional, development, testing) |
| `-e, --export` | With `-r`: write the dependency list to a file |
| `-E, --export-name NAME` | Export file name (default `requirements.txt`) |
| `-g, --gui` | Local web interface |
| `-f, --full` | Full description instead of the first 2000 characters |
| `-V, --version` | Version |
| `-h, --help` | Help |
| `--debug` | Diagnostic messages |
| `--verbose` | With `-c`: status, size, timing and retry reasons |
| `--retries N` | With `-c`: attempts per package, 1-20 (default 3) |
| `--timeout S` | With `-c`: request timeout in seconds (default 30) |
| `--jobs N` | With `-c`: parallel checks, 1-32 (default 8) |
| `--json` | JSON output (lookup, search and check) |
| `--no-cache` | Bypass the file and Redis caches |
| `--color WHEN` | `auto`, `always`, `never`. `NO_COLOR` is honoured |

Short switches can be bundled (`-re`). Several section options can be combined,
and each applies to every package given.

With `--json`, a lookup prints an array of PyPI documents and ignores the display
and download options.

## Checking a requirements file

```bash
pipinfo -c requirements.txt --verbose
```

| State | Meaning |
|---|---|
| `EXIST` | PyPI returned the package |
| `NOT FOUND` | PyPI answered HTTP 404 |
| `ERROR` | Could not be checked (network, timeout, 429, 5xx). **Not proof it is missing** |

The check never reads the cache. Results are printed in file order.

Parsing rules: names are de-duplicated using PyPI normalisation; `-r` /
`--requirement` includes are followed (cycles are ignored); comments, other
options, local paths and URLs are skipped. Only existence is checked, not
version specifiers.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Package not found, or an operation failed |
| `2` | Invalid usage, or `--check` could not check at least one package |

## Search

If a name does not exist, pipinfo searches the official
[Simple API](https://docs.pypi.org/api/index-api/) index: exact, near-typo,
prefix, substring and all-words matches, in that order. It matches **names only**,
not descriptions. The index is large, so the first search takes longer; the name
list is then cached. If the index cannot be fetched, common naming patterns
(`python-X`, `X-python`, `pyX`, ...) are tried.

Matches are listed for you to choose from. When not run in a terminal, nothing
is chosen and the exit code is `1`.

## Downloads

Order of preference: a universal (`any`) wheel, a wheel for this OS and CPU,
the source distribution, then the first file. Wheel Python/ABI tags and the
glibc or macOS level are **not** evaluated; use `pip download` when you need an
installer-grade resolution.

Files go to `<path>/<package>/`. The data is written to a `.part` file and only
renamed after its SHA-256 matches the digest published by PyPI.

## Web interface

`-g` starts a server on `127.0.0.1` and opens your browser. It has the four tabs
of the original window (Description, Basic Info, Classifiers, Recent Releases).
Shortcuts: `Alt+1..4`, `Ctrl+F`, `Ctrl+R`. Stop it with `Ctrl+C`. The description
is shown as plain Markdown text.

`PIPINFO_GUI_PORT` fixes the port and `PIPINFO_NO_BROWSER=1` skips opening a browser.

## Documentation

- [Configuration and caching](docs/CONFIGURATION.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Migrating from the Python version](docs/MIGRATION.md)
- [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

## Troubleshooting

| Symptom | Action |
|---|---|
| TLS certificate error | Make sure the proxy or company CA is in the system trust store |
| `ERROR` in `--check` | Use `--verbose`; raise `--timeout` or `--retries`; lower `--jobs` on HTTP 429 |
| Behind a proxy | Set `HTTPS_PROXY` / `NO_PROXY`; they are honoured |
| Stale data | `--no-cache`, or delete the cache directory |
| Wrong width | Set `COLUMNS` |

## Author and license

[Hadi Cahyadi](mailto:cumulus13@gmail.com) · [MIT](LICENSE)

[Buy Me a Coffee](https://www.buymeacoffee.com/cumulus13) ·
[Ko-fi](https://ko-fi.com/cumulus13) ·
[Patreon](https://www.patreon.com/cumulus13)
