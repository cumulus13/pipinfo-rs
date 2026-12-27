//! Terminal rendering: styled text, wrapping and output helpers.
//!
//! Every string passes through [`Span::new`], which strips control characters,
//! so package metadata cannot inject terminal escape sequences.

pub mod markdown;
pub mod widgets;

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use unicode_width::UnicodeWidthChar;

/// SGR parameter strings.
pub mod style {
    pub const PLAIN: &str = "";
    pub const BOLD: &str = "1";
    pub const DIM: &str = "2";
    pub const ITALIC_CYAN: &str = "3;36";
    pub const RED: &str = "1;31";
    pub const GREEN: &str = "1;32";
    pub const YELLOW: &str = "1;33";
    pub const BLUE: &str = "1;34";
    pub const MAGENTA: &str = "1;35";
    pub const CYAN: &str = "1;36";
    pub const WHITE: &str = "1;37";
    pub const LINK: &str = "4;34";
}

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: &'static str,
}

impl Span {
    pub fn new(text: impl AsRef<str>, style: &'static str) -> Self {
        Span {
            text: sanitize(text.as_ref()),
            style,
        }
    }
}

pub type Line = Vec<Span>;

/// A single-span line.
pub fn line(text: impl AsRef<str>, style: &'static str) -> Line {
    vec![Span::new(text, style)]
}

/// Replace whitespace controls with spaces and drop all other controls,
/// including bidirectional overrides.
pub fn sanitize(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// Number of terminal cells used by a character.
pub fn char_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

pub fn text_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

pub fn line_width(l: &Line) -> usize {
    l.iter().map(|s| text_width(&s.text)).sum()
}

/// Word-wrap a styled line to `width` cells, hard-breaking long words.
pub fn wrap(source: &Line, width: usize) -> Vec<Line> {
    let width = width.max(2);
    let chars: Vec<(char, &'static str)> = source
        .iter()
        .flat_map(|s| s.text.chars().map(move |c| (c, s.style)))
        .collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let (mut end, mut used, mut space) = (start, 0, None);
        while end < chars.len() && used + char_width(chars[end].0) <= width {
            used += char_width(chars[end].0);
            if chars[end].0 == ' ' {
                space = Some(end);
            }
            end += 1;
        }
        let mut next = end;
        if end < chars.len() {
            if chars[end].0 == ' ' {
                next = end + 1;
            } else if let Some(s) = space.filter(|&s| s > start) {
                end = s;
                next = s + 1;
            }
        }
        let mut l: Line = Vec::new();
        for &(c, style) in &chars[start..end] {
            match l.last_mut() {
                Some(last) if last.style == style => last.text.push(c),
                _ => l.push(Span {
                    text: c.to_string(),
                    style,
                }),
            }
        }
        out.push(l);
        start = next;
    }
    if out.is_empty() {
        out.push(Vec::new());
    }
    out
}

static COLOR: AtomicBool = AtomicBool::new(false);

/// Decide on colour: `always`, `never`, or `auto` (terminal and no `NO_COLOR`).
pub fn init_color(mode: &str) {
    let on = match mode {
        "always" => true,
        "never" => false,
        _ => {
            std::io::stdout().is_terminal()
                && std::env::var_os("NO_COLOR").map_or(true, |v| v.is_empty())
                && std::env::var_os("TERM").map_or(true, |v| v != "dumb")
        }
    };
    if on {
        enable_virtual_terminal();
    }
    COLOR.store(on, Ordering::Relaxed);
}

#[cfg(windows)]
fn enable_virtual_terminal() {
    use std::os::windows::io::AsRawHandle;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleMode(handle: *mut core::ffi::c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut core::ffi::c_void, mode: u32) -> i32;
        fn SetConsoleOutputCP(code_page: u32) -> i32;
    }
    let handle = std::io::stdout().as_raw_handle();
    let mut mode = 0;
    // SAFETY: the handle is owned by std for the life of the process and
    // `mode` is a valid output pointer. Failures leave the console unchanged.
    unsafe {
        if GetConsoleMode(handle, &mut mode) != 0 {
            SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            SetConsoleOutputCP(65001);
        }
    }
}

#[cfg(not(windows))]
fn enable_virtual_terminal() {}

/// Terminal width from `COLUMNS` or the OS, defaulting to 100 and clamped.
pub fn term_width() -> usize {
    static WIDTH: OnceLock<usize> = OnceLock::new();
    *WIDTH.get_or_init(|| {
        std::env::var("COLUMNS")
            .ok()
            .and_then(|v| v.parse().ok())
            .or_else(detect_width)
            .unwrap_or(100)
            .clamp(40, 200)
    })
}

fn detect_width() -> Option<usize> {
    terminal_size::terminal_size().map(|(w, _)| usize::from(w.0))
}

pub fn render(l: &Line) -> String {
    let color = COLOR.load(Ordering::Relaxed);
    let mut out = String::new();
    for s in l {
        if color && !s.style.is_empty() {
            out.push_str(&format!("\x1b[{}m{}\x1b[0m", s.style, s.text));
        } else {
            out.push_str(&s.text);
        }
    }
    out
}

/// Write one line to stdout. A closed pipe ends the process quietly.
pub fn emit(text: &str) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{text}").is_err() {
        std::process::exit(0);
    }
}

pub fn print(lines: &[Line]) {
    for l in lines {
        emit(render(l).trim_end());
    }
}

pub fn say(text: impl AsRef<str>, style: &'static str) {
    print(&wrap(&line(text, style), term_width()));
}

pub fn blank() {
    emit("");
}

pub fn warn(message: &str) {
    eprintln!("⚠  {}", sanitize(message));
}

pub fn error(message: &str) {
    eprintln!("❌ {}", sanitize(message));
}

/// Redraw a transient status line on stderr (terminals only).
pub fn status(text: &str) {
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[2K{}", sanitize(text));
        let _ = std::io::stderr().flush();
    }
}

pub fn clear_status() {
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[2K");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_escape_sequences() {
        assert_eq!(Span::new("a\x1b]0;x\x07\u{202e}b\n", "").text, "a]0;xb ");
    }

    #[test]
    fn wraps_on_words_and_breaks_long_ones() {
        let texts: Vec<String> = wrap(&line("aaa bbb cccccccc", ""), 5)
            .iter()
            .map(render)
            .collect();
        assert_eq!(texts, ["aaa", "bbb", "ccccc", "ccc"]);
        assert!(wrap(&line("📦📦📦", ""), 4)
            .iter()
            .all(|l| line_width(l) <= 4));
    }
}
