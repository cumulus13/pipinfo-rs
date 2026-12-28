# Changelog

## 1.0.6

- Rewritten package description renderer: reStructuredText and Markdown,
  chosen by `description_content_type`, with headings, code blocks, tables,
  lists, quotes, admonitions and links; badges and HTML are removed
- The 2000 character limit (without `--full`) now counts rendered text

## 1.0.1

- Coloured version banner
- Fix Clippy errors on current stable Rust
- Publish releases to crates.io

## 1.0.0

First Rust release, based on the Python `pypi_info` 0.61.20.

- All command line options of the original
- Local web interface replacing the PyQt5 GUI
- SHA-256 verified downloads and platform-aware wheel selection
- Parallel requirement checks with `-r` include support
- New: `--json`, `--jobs`, `--no-cache`, `--color`
