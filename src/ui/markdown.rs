//! Renders package READMEs (`text/markdown`, `text/x-rst`, `text/plain`) for
//! the terminal. Unknown constructs fall back to readable text.

use std::collections::HashMap;

use super::widgets::{self, Column};
use super::{line, style, text_width, Line, Span};

const MAX_NESTING: usize = 6;
/// Longer paragraphs are shown without inline parsing to bound the work.
const MAX_INLINE: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Markdown,
    Rst,
    Plain,
}

/// PyPI treats a missing content type as reStructuredText, but many such
/// uploads are really Markdown, so the text decides.
fn detect(content_type: &str, text: &str) -> Format {
    let kind = content_type.split(';').next().unwrap_or("").trim();
    match kind.to_ascii_lowercase().as_str() {
        "text/markdown" => Format::Markdown,
        "text/x-rst" => Format::Rst,
        "text/plain" => Format::Plain,
        _ => {
            let markdown = text
                .lines()
                .any(|l| l.starts_with("```") || l.starts_with("## ") || l.starts_with("# "))
                || text.contains("](http");
            if markdown && !text.contains("\n.. ") {
                Format::Markdown
            } else {
                Format::Rst
            }
        }
    }
}

/// Render `text` as styled lines no wider than needed for `width` cells.
pub fn render(text: &str, content_type: &str, width: usize) -> Vec<Line> {
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    let lines: Vec<&str> = text.lines().collect();
    let mut r = Renderer {
        out: Vec::new(),
        refs: HashMap::new(),
        width: width.max(20),
    };
    match detect(content_type, &text) {
        Format::Plain => r.out.extend(lines.iter().map(|l| line(l, style::PLAIN))),
        Format::Markdown => {
            r.collect_markdown_refs(&lines);
            r.markdown(&lines, "", 0);
        }
        Format::Rst => {
            r.collect_rst_refs(&lines);
            r.rst(&lines, "", 0);
        }
    }
    while r.out.last().is_some_and(Vec::is_empty) {
        r.out.pop();
    }
    r.out
}

/// Keep roughly the first `max` visible characters, cutting between lines.
pub fn limit(mut lines: Vec<Line>, max: usize) -> Vec<Line> {
    let mut used = 0;
    let keep = lines.iter().position(|l| {
        used += l.iter().map(|s| s.text.chars().count()).sum::<usize>();
        used > max
    });
    if let Some(keep) = keep {
        lines.truncate(keep + 1);
        lines.push(line("... (use --full to read the rest)", style::DIM));
    }
    lines
}

fn indent_of(s: &str) -> usize {
    s.len() - s.trim_start_matches(' ').len()
}

fn strip_indent(s: &str, n: usize) -> &str {
    &s[indent_of(s).min(n)..]
}

/// A list marker: (bullet to print, text after it).
fn list_item(t: &str) -> Option<(String, &str)> {
    for marker in ["- ", "* ", "+ ", "• "] {
        if let Some(rest) = t.strip_prefix(marker) {
            let rest = rest.trim_start();
            return Some(match rest.get(..4) {
                Some("[ ] ") => ("☐ ".into(), &rest[4..]),
                Some("[x] " | "[X] ") => ("☑ ".into(), &rest[4..]),
                _ => ("• ".into(), rest),
            });
        }
    }
    let digits = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let number = if digits == 0 && t.starts_with('#') {
        1
    } else {
        digits
    };
    if number == 0 || number > 9 {
        return None;
    }
    let rest = t[number..]
        .strip_prefix(". ")
        .or_else(|| t[number..].strip_prefix(") "))?;
    let label = if digits == 0 { "•" } else { &t[..digits] };
    let dot = if digits == 0 { "" } else { "." };
    Some((format!("{label}{dot} "), rest))
}

fn is_rule(t: &str) -> bool {
    let compact: String = t.chars().filter(|c| *c != ' ').collect();
    compact.len() >= 3
        && ['-', '*', '_']
            .iter()
            .any(|&m| compact.chars().all(|c| c == m))
}

fn table_cells(t: &str) -> Vec<String> {
    let t = t.trim().trim_start_matches('|');
    let t = t.strip_suffix('|').unwrap_or(t);
    t.replace("\\|", "\u{1}")
        .split('|')
        .map(|c| c.trim().replace('\u{1}', "|"))
        .collect()
}

fn is_table_delimiter(t: &str) -> bool {
    t.contains('-') && t.contains('|') && t.chars().all(|c| "|-: ".contains(c))
}

fn entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = s.to_string();
    for (from, to) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&nbsp;", " "),
        ("&copy;", "©"),
        ("&mdash;", "—"),
        ("&ndash;", "–"),
        ("&rarr;", "→"),
        ("&amp;", "&"),
    ] {
        out = out.replace(from, to);
    }
    out
}

/// Length of an HTML tag or comment at the start of `s`.
fn html_tag(s: &str) -> Option<usize> {
    if s.starts_with("<!--") {
        return s.find("-->").map(|e| e + 3);
    }
    let name = s.strip_prefix('<')?;
    let name = name.strip_prefix('/').unwrap_or(name);
    let len = name
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(name.len());
    let boundary = name[len..].starts_with([' ', '>', '/', '\n']);
    if len == 0 || !name.starts_with(|c: char| c.is_ascii_alphabetic()) || !boundary {
        return None;
    }
    s.find('>').map(|e| e + 1)
}

/// The bracketed text starting at `s`, honouring nesting: (inside, length).
fn bracketed(s: &str, open: char, close: char) -> Option<(&str, usize)> {
    let inner = s.strip_prefix(open)?;
    let mut depth = 1usize;
    for (i, c) in inner.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some((&inner[..i], i + 2));
            }
        }
    }
    None
}

/// Text between `delimiter`s at the start of `s`: (inside, length).
fn delimited<'a>(s: &'a str, delimiter: &str) -> Option<(&'a str, usize)> {
    let body = s.strip_prefix(delimiter)?;
    if body.starts_with(char::is_whitespace) {
        return None;
    }
    let mut from = 0;
    loop {
        let at = from + body[from..].find(delimiter)?;
        if at > 0 && !body[..at].ends_with([' ', '\\']) {
            return Some((&body[..at], at + 2 * delimiter.len()));
        }
        from = at + delimiter.len();
    }
}

fn push_text(out: &mut Line, text: &str, st: &'static str) {
    if !text.is_empty() {
        out.push(Span::new(entities(text), st));
    }
}

fn push_link(out: &mut Line, label: Line, url: &str) {
    if label.iter().all(|s| s.text.trim().is_empty()) {
        return; // a badge: an image wrapped in a link
    }
    let shown: String = label.iter().map(|s| s.text.as_str()).collect();
    out.extend(label);
    if url.starts_with("http") && url != shown {
        out.push(Span::new(format!(" ({url})"), style::DIM));
    }
}

struct Renderer {
    out: Vec<Line>,
    /// Lower-cased reference name to URL.
    refs: HashMap<String, String>,
    width: usize,
}

impl Renderer {
    fn blank(&mut self) {
        if self.out.last().is_some_and(|l| !l.is_empty()) {
            self.out.push(Vec::new());
        }
    }

    fn emit(&mut self, prefix: &str, body: Line) {
        if body.iter().all(|s| s.text.trim().is_empty()) {
            return;
        }
        let mut l = Vec::new();
        if !prefix.is_empty() {
            l.push(Span::new(prefix, style::DIM));
        }
        l.extend(body);
        self.out.push(l);
    }

    fn heading(&mut self, prefix: &str, mut body: Line, level: usize) {
        if body.iter().all(|s| s.text.trim().is_empty()) {
            return;
        }
        for s in body.iter_mut().filter(|s| s.style != style::DIM) {
            s.style = if level <= 2 {
                style::MAGENTA
            } else {
                style::WHITE
            };
        }
        let width: usize = body.iter().map(|s| text_width(&s.text)).sum();
        self.blank();
        self.emit(prefix, body);
        if level <= 2 {
            let bar = if level == 1 { "═" } else { "─" };
            let room = self.width.saturating_sub(text_width(prefix));
            self.emit(prefix, line(bar.repeat(width.min(room)), style::DIM));
        }
        self.blank();
    }

    fn code(&mut self, prefix: &str, block: &[&str]) {
        let trimmed: Vec<&str> = {
            let start = block.iter().position(|l| !l.trim().is_empty());
            let end = block.iter().rposition(|l| !l.trim().is_empty());
            match (start, end) {
                (Some(a), Some(b)) => block[a..=b].to_vec(),
                _ => return,
            }
        };
        let base = trimmed
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| indent_of(l))
            .min()
            .unwrap_or(0);
        self.blank();
        for l in trimmed {
            let mut row = vec![Span::new(format!("{prefix}  ▏ "), style::DIM)];
            row.push(Span::new(strip_indent(l, base), style::CYAN));
            self.out.push(row);
        }
        self.blank();
    }

    fn table(&mut self, prefix: &str, header: &[String], rows: &[Vec<String>], rst: bool) {
        let parse = |cell: &String| {
            if rst {
                self.rst_inline(cell, style::PLAIN, 1)
            } else {
                self.md_inline(cell, style::PLAIN, 1)
            }
        };
        let head: Vec<Line> = header.iter().map(parse).collect();
        let columns: Vec<Column> = header
            .iter()
            .map(|_| widgets::col("", style::PLAIN))
            .collect();
        let mut body = vec![head
            .into_iter()
            .map(|mut c| {
                c.iter_mut().for_each(|s| s.style = style::BOLD);
                c
            })
            .collect::<Vec<_>>()];
        body.extend(rows.iter().map(|r| r.iter().map(parse).collect()));
        let width = self.width.saturating_sub(text_width(prefix));
        let mut lines = widgets::table(&columns, &body, width);
        if !lines.is_empty() {
            let total = lines[0].iter().map(|s| text_width(&s.text)).sum();
            lines.insert(1, line("─".repeat(total), style::DIM));
        }
        self.blank();
        for l in lines {
            self.emit(prefix, l);
        }
        self.blank();
    }

    // ---------------------------------------------------------------- Markdown

    fn collect_markdown_refs(&mut self, lines: &[&str]) {
        for l in lines {
            let t = l.trim();
            if let Some((name, n)) = bracketed(t, '[', ']') {
                if let Some(url) = t[n..].strip_prefix(':') {
                    let url = url.split_whitespace().next().unwrap_or("");
                    self.refs
                        .insert(name.to_lowercase(), url.trim_matches(['<', '>']).into());
                }
            }
        }
    }

    fn md_inline(&self, s: &str, base: &'static str, depth: usize) -> Line {
        let mut out = Vec::new();
        if depth > MAX_NESTING || s.len() > MAX_INLINE {
            push_text(&mut out, s, base);
            return out;
        }
        let mut plain = String::new();
        let mut rest = s;
        let mut previous = ' ';
        while let Some(c) = rest.chars().next() {
            let used = self.md_token(rest, previous, base, depth, &mut plain, &mut out);
            let used = used.unwrap_or_else(|| {
                plain.push(c);
                c.len_utf8()
            });
            previous = rest[..used].chars().next_back().unwrap_or(' ');
            rest = &rest[used..];
        }
        push_text(&mut out, &plain, base);
        out
    }

    /// Consume one inline construct at the start of `rest`, if there is one.
    fn md_token(
        &self,
        rest: &str,
        previous: char,
        base: &'static str,
        depth: usize,
        plain: &mut String,
        out: &mut Line,
    ) -> Option<usize> {
        let flush = |plain: &mut String, out: &mut Line| {
            push_text(out, plain, base);
            plain.clear();
        };
        if let Some(next) = rest.strip_prefix('\\') {
            let c = next.chars().next().filter(char::is_ascii_punctuation)?;
            plain.push(c);
            return Some(2);
        }
        if rest.starts_with('`') {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            let fence = &rest[..ticks];
            let end = rest[ticks..].find(fence)?;
            flush(plain, out);
            out.push(Span::new(rest[ticks..ticks + end].trim(), style::CYAN));
            return Some(2 * ticks + end);
        }
        if let Some(image) = rest.strip_prefix('!') {
            let (_, n) = bracketed(image, '[', ']')?;
            let target = &image[n..];
            let m = bracketed(target, '(', ')')
                .or_else(|| bracketed(target, '[', ']'))
                .map_or(0, |t| t.1);
            return Some(1 + n + m);
        }
        if rest.starts_with('[') {
            let (text, n) = bracketed(rest, '[', ']')?;
            let after = &rest[n..];
            let (url, m) = if let Some((target, m)) = bracketed(after, '(', ')') {
                let url = target.split_whitespace().next().unwrap_or("");
                (url.trim_matches(['<', '>']).to_string(), m)
            } else {
                let (name, m) = bracketed(after, '[', ']').unwrap_or(("", 0));
                let name = if name.is_empty() { text } else { name };
                (self.refs.get(&name.to_lowercase())?.clone(), m)
            };
            flush(plain, out);
            push_link(out, self.md_inline(text, style::LINK, depth + 1), &url);
            return Some(n + m);
        }
        if let Some(tag) = rest.strip_prefix('<') {
            if tag.starts_with("http") {
                let end = tag.find('>')?;
                flush(plain, out);
                out.push(Span::new(&tag[..end], style::LINK));
                return Some(end + 2);
            }
            let n = html_tag(rest)?;
            if tag.starts_with("br") {
                plain.push(' ');
            }
            return Some(n);
        }
        for (mark, st) in [
            ("**", style::BOLD),
            ("__", style::BOLD),
            ("~~", style::DIM),
            ("*", style::ITALIC_CYAN),
            ("_", style::ITALIC_CYAN),
        ] {
            // `snake_case` names are not emphasis.
            if mark.starts_with('_') && previous.is_alphanumeric() {
                continue;
            }
            if let Some((body, n)) = delimited(rest, mark) {
                if mark.starts_with('_') && rest[n..].starts_with(char::is_alphanumeric) {
                    continue;
                }
                flush(plain, out);
                out.extend(self.md_inline(body, st, depth + 1));
                return Some(n);
            }
        }
        // An unmatched run is literal, so `__init` is not re-read as `_init`.
        let mark = rest.chars().next().filter(|c| "*_~".contains(*c))?;
        let run = rest.len() - rest.trim_start_matches(mark).len();
        plain.push_str(&rest[..run]);
        Some(run)
    }

    fn markdown(&mut self, lines: &[&str], prefix: &str, depth: usize) {
        let mut paragraph = String::new();
        let mut in_list = false;
        let mut i = 0;
        macro_rules! flush {
            () => {
                if !paragraph.is_empty() {
                    let body = self.md_inline(&paragraph, style::PLAIN, 0);
                    self.emit(prefix, body);
                    paragraph.clear();
                }
            };
        }
        while i < lines.len() {
            let raw = lines[i];
            let t = raw.trim();
            let indent = indent_of(raw);
            i += 1;
            if t.is_empty() {
                flush!();
                self.blank();
                continue;
            }
            // Fenced code, possibly inside a list item.
            if let Some(mark) = ["```", "~~~"].iter().find(|m| t.starts_with(**m)) {
                flush!();
                let ch = mark.chars().next().unwrap_or('`');
                let len = t.len() - t.trim_start_matches(ch).len();
                let start = i;
                while i < lines.len() {
                    let end = lines[i].trim();
                    if end.len() >= len && end.chars().all(|c| c == ch) {
                        break;
                    }
                    i += 1;
                }
                let block: Vec<&str> = lines[start..i]
                    .iter()
                    .map(|l| strip_indent(l, indent))
                    .collect();
                self.code(prefix, &block);
                i += 1;
                continue;
            }
            if t.starts_with("<!--") {
                flush!();
                let mut end = i - 1;
                while end < lines.len() && !lines[end].contains("-->") {
                    end += 1;
                }
                i = end + 1;
                continue;
            }
            if indent >= 4 && paragraph.is_empty() && !in_list {
                let start = i - 1;
                while i < lines.len() && (lines[i].trim().is_empty() || indent_of(lines[i]) >= 4) {
                    i += 1;
                }
                self.code(prefix, &lines[start..i]);
                continue;
            }
            if t.starts_with('#') {
                let level = t.len() - t.trim_start_matches('#').len();
                if level <= 6 && t[level..].starts_with(' ') {
                    flush!();
                    let title = t[level..].trim().trim_end_matches('#').trim_end();
                    let body = self.md_inline(title, style::PLAIN, 0);
                    self.heading(prefix, body, level);
                    in_list = false;
                    continue;
                }
            }
            // Setext heading: a paragraph underlined by `=` or `-`.
            if !paragraph.is_empty() && !in_list && t.chars().all(|c| c == '=')
                || !paragraph.is_empty() && !in_list && t.len() >= 2 && t.chars().all(|c| c == '-')
            {
                let body = self.md_inline(&paragraph, style::PLAIN, 0);
                paragraph.clear();
                self.heading(prefix, body, if t.starts_with('=') { 1 } else { 2 });
                continue;
            }
            if is_rule(t) {
                flush!();
                self.emit(prefix, line("─".repeat(20), style::DIM));
                continue;
            }
            if let Some(quoted) = t.strip_prefix('>') {
                flush!();
                let mut block = vec![quoted.strip_prefix(' ').unwrap_or(quoted)];
                while let Some(q) = lines.get(i).and_then(|l| l.trim().strip_prefix('>')) {
                    block.push(q.strip_prefix(' ').unwrap_or(q));
                    i += 1;
                }
                if depth < MAX_NESTING {
                    let inner = format!("{prefix}▌ ");
                    self.markdown(&block, &inner, depth + 1);
                }
                continue;
            }
            if t.contains('|') && lines.get(i).is_some_and(|n| is_table_delimiter(n.trim())) {
                flush!();
                let header = table_cells(t);
                let mut rows = Vec::new();
                i += 1;
                while i < lines.len() && lines[i].contains('|') && !lines[i].trim().is_empty() {
                    let mut row = table_cells(lines[i]);
                    row.resize(header.len(), String::new());
                    rows.push(row);
                    i += 1;
                }
                self.table(prefix, &header, &rows, false);
                continue;
            }
            if let Some((bullet, item)) = list_item(t) {
                flush!();
                let mut text = item.to_string();
                while let Some(next) = lines.get(i) {
                    let n = next.trim();
                    let continues = indent_of(next) > indent
                        && !n.is_empty()
                        && list_item(n).is_none()
                        && !n.starts_with("```")
                        && !n.starts_with('>');
                    if !continues {
                        break;
                    }
                    text.push(' ');
                    text.push_str(n);
                    i += 1;
                }
                let mut body = vec![Span::new(
                    format!("{}{bullet}", " ".repeat(indent.min(12))),
                    style::YELLOW,
                )];
                body.extend(self.md_inline(&text, style::PLAIN, 0));
                self.emit(prefix, body);
                in_list = true;
                continue;
            }
            // Reference definitions were collected up front.
            if bracketed(t, '[', ']').is_some_and(|(_, n)| t[n..].starts_with(':')) {
                continue;
            }
            if indent == 0 {
                in_list = false;
            }
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(t.strip_suffix('\\').unwrap_or(t));
            if raw.ends_with("  ") || t.ends_with('\\') || t.ends_with("<br>") {
                flush!();
            }
        }
        flush!();
    }

    // -------------------------------------------------------- reStructuredText

    fn collect_rst_refs(&mut self, lines: &[&str]) {
        for l in lines {
            let t = l.trim();
            if let Some(target) = t.strip_prefix(".. _") {
                if let Some((name, url)) = target.split_once(": ") {
                    self.refs
                        .insert(name.trim_matches('`').to_lowercase(), url.trim().into());
                }
            }
            // Embedded targets: `name <url>`_
            let mut rest = t;
            while let Some((_, after)) = rest.split_once('`') {
                let Some((body, tail)) = after.split_once('`') else {
                    break;
                };
                if let Some((name, url)) = body.rsplit_once(" <") {
                    if tail.starts_with('_') {
                        self.refs
                            .insert(name.to_lowercase(), url.trim_end_matches('>').into());
                    }
                }
                rest = tail;
            }
        }
    }

    fn rst_inline(&self, s: &str, base: &'static str, depth: usize) -> Line {
        let mut out = Vec::new();
        if depth > MAX_NESTING || s.len() > MAX_INLINE {
            push_text(&mut out, s, base);
            return out;
        }
        let mut plain = String::new();
        let mut rest = s;
        let mut previous = ' ';
        while let Some(c) = rest.chars().next() {
            let used = self.rst_token(rest, previous, base, &mut plain, &mut out);
            let used = used.unwrap_or_else(|| {
                plain.push(c);
                c.len_utf8()
            });
            previous = rest[..used].chars().next_back().unwrap_or(' ');
            rest = &rest[used..];
        }
        push_text(&mut out, &plain, base);
        out
    }

    fn rst_token(
        &self,
        rest: &str,
        previous: char,
        base: &'static str,
        plain: &mut String,
        out: &mut Line,
    ) -> Option<usize> {
        let flush = |plain: &mut String, out: &mut Line| {
            push_text(out, plain, base);
            plain.clear();
        };
        if let Some((body, n)) = delimited(rest, "``") {
            flush(plain, out);
            out.push(Span::new(body, style::CYAN));
            return Some(n);
        }
        // Roles such as :class:`Name` or :py:func:`~a.b`.
        if rest.starts_with(':') && !previous.is_alphanumeric() {
            let tick = rest.find('`')?;
            let role = &rest[..tick];
            let valid = role.len() > 2
                && role.ends_with(':')
                && role
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ":-_".contains(c));
            if !valid {
                return None;
            }
            let (body, n) = delimited(&rest[tick..], "`")?;
            flush(plain, out);
            let shown = body.split(" <").next().unwrap_or(body);
            let shown = shown
                .strip_prefix('~')
                .map_or(shown, |s| s.rsplit('.').next().unwrap_or(s));
            out.push(Span::new(shown, style::CYAN));
            return Some(tick + n);
        }
        if let Some((body, n)) = delimited(rest, "`") {
            let link = rest[n..].starts_with('_');
            let n = n + rest[n..].len() - rest[n..].trim_start_matches('_').len();
            flush(plain, out);
            if !link {
                out.push(Span::new(body, style::CYAN));
            } else {
                let (label, url) = match body.rsplit_once(" <") {
                    Some((l, u)) => (l, u.trim_end_matches('>').to_string()),
                    None => (
                        body,
                        self.refs
                            .get(&body.to_lowercase())
                            .cloned()
                            .unwrap_or_default(),
                    ),
                };
                push_link(out, line(label, style::LINK), &url);
            }
            return Some(n);
        }
        // Substitutions are almost always badge images.
        if rest.starts_with('|') {
            let (body, n) = delimited(rest, "|")?;
            if body.contains(' ') && !rest[n..].starts_with('_') {
                return None;
            }
            return Some(n + rest[n..].len() - rest[n..].trim_start_matches('_').len());
        }
        for (mark, st) in [("**", style::BOLD), ("*", style::ITALIC_CYAN)] {
            if !previous.is_alphanumeric() {
                if let Some((body, n)) = delimited(rest, mark) {
                    flush(plain, out);
                    out.push(Span::new(body, st));
                    return Some(n);
                }
            }
        }
        // A bare reference: word_
        if rest.starts_with('_') && previous.is_alphanumeric() {
            let ends = rest[1..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric());
            let word: String = plain
                .rsplit(|c: char| !(c.is_alphanumeric() || "-.".contains(c)))
                .next()
                .unwrap_or("")
                .to_string();
            if ends {
                let url = self.refs.get(&word.to_lowercase())?.clone();
                plain.truncate(plain.len() - word.len());
                flush(plain, out);
                push_link(out, line(&word, style::LINK), &url);
                return Some(1);
            }
        }
        None
    }

    fn rst(&mut self, lines: &[&str], prefix: &str, depth: usize) {
        let adornment = |t: &str| {
            t.len() >= 2
                && t.chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_punctuation() && t.chars().all(|x| x == c))
        };
        // Title styles in order of first appearance give the heading level.
        let mut styles: Vec<(char, bool)> = Vec::new();
        let mut paragraph = String::new();
        let mut i = 0;
        macro_rules! flush {
            () => {
                if !paragraph.is_empty() {
                    let body = self.rst_inline(&paragraph, style::PLAIN, 0);
                    self.emit(prefix, body);
                    paragraph.clear();
                }
            };
        }
        // End of the block indented further than `indent`, starting at `from`.
        let block_end = |from: usize, indent: usize| {
            let mut j = from;
            while j < lines.len() && (lines[j].trim().is_empty() || indent_of(lines[j]) > indent) {
                j += 1;
            }
            j
        };
        while i < lines.len() {
            let raw = lines[i];
            let t = raw.trim();
            let indent = indent_of(raw);
            i += 1;
            if t.is_empty() {
                flush!();
                self.blank();
                continue;
            }
            // Section titles, with or without an overline.
            let over = adornment(t)
                && lines.get(i).is_some_and(|l| !l.trim().is_empty())
                && lines.get(i + 1).is_some_and(|l| l.trim() == t);
            let under = paragraph.is_empty()
                && !adornment(t)
                && lines.get(i).is_some_and(|l| {
                    let u = l.trim();
                    // A one-letter title may have a one-character underline.
                    let short = t.chars().count() == 1 && (u == "=" || u == "-");
                    (short || adornment(u))
                        && indent_of(l) == indent
                        && u.len() + 1 >= t.chars().count().min(4)
                });
            if over || under {
                flush!();
                let title = if over { lines[i].trim() } else { t };
                let mark = if over { t } else { lines[i].trim() };
                let key = (mark.chars().next().unwrap_or('='), over);
                let level = styles.iter().position(|s| *s == key).unwrap_or_else(|| {
                    styles.push(key);
                    styles.len() - 1
                });
                let body = self.rst_inline(title, style::PLAIN, 0);
                self.heading(prefix, body, level + 1);
                i += if over { 2 } else { 1 };
                continue;
            }
            // Grid and simple tables keep their own alignment.
            let grid = t.starts_with("+-") || t.starts_with("+=");
            let simple = t.starts_with("==") && t.contains(' ');
            if grid || simple {
                flush!();
                let start = i - 1;
                let mut borders = 1;
                while i < lines.len() && !lines[i].trim().is_empty() {
                    borders += usize::from(lines[i].trim() == t);
                    i += 1;
                }
                // A simple table may contain blank lines before its last border.
                while simple && borders < 3 {
                    let Some(next) = lines[i..].iter().position(|l| l.trim() == t) else {
                        break;
                    };
                    i += next + 1;
                    borders += 1;
                }
                self.code(prefix, &lines[start..i]);
                continue;
            }
            if adornment(t) && t.len() >= 4 {
                flush!();
                self.emit(prefix, line("─".repeat(20), style::DIM));
                continue;
            }
            // Directives, targets and comments.
            if t == ".." || t.starts_with(".. ") {
                flush!();
                let end = block_end(i, indent);
                let spec = t[2..].trim();
                let (name, argument) = spec.split_once("::").unwrap_or(("", ""));
                let name = if name.contains(' ') { "" } else { name };
                // Options such as `:alt:` belong to the directive, not its body.
                let mut start = i;
                while start < end && lines[start].trim().starts_with(':') {
                    start += 1;
                }
                let body = &lines[start..end];
                match name {
                    "code" | "code-block" | "sourcecode" | "doctest" | "math" => {
                        self.code(prefix, body);
                    }
                    "note" | "warning" | "tip" | "important" | "caution" | "attention"
                    | "danger" | "hint" | "seealso" | "deprecated" | "versionadded"
                    | "versionchanged" | "admonition"
                        if depth < MAX_NESTING =>
                    {
                        self.blank();
                        let label = format!("{} {}", name.to_uppercase(), argument.trim());
                        self.emit(prefix, line(label.trim(), style::YELLOW));
                        let base = body
                            .iter()
                            .filter(|l| !l.trim().is_empty())
                            .map(|l| indent_of(l))
                            .min()
                            .unwrap_or(0);
                        let inner: Vec<&str> = body
                            .iter()
                            .skip_while(|l| l.trim().is_empty())
                            .map(|l| strip_indent(l, base))
                            .collect();
                        self.rst(&inner, &format!("{prefix}▌ "), depth + 1);
                        self.blank();
                    }
                    // image, figure, raw, contents, toctree, comments, targets
                    _ => {}
                }
                i = end;
                continue;
            }
            if let Some((bullet, item)) = list_item(t) {
                flush!();
                let mut text = item.to_string();
                while let Some(next) = lines.get(i) {
                    let n = next.trim();
                    if indent_of(next) <= indent || n.is_empty() || list_item(n).is_some() {
                        break;
                    }
                    text.push(' ');
                    text.push_str(n);
                    i += 1;
                }
                let literal = text.ends_with("::");
                if literal {
                    text.pop();
                }
                let mut body = vec![Span::new(
                    format!("{}{bullet}", " ".repeat(indent.min(12))),
                    style::YELLOW,
                )];
                body.extend(self.rst_inline(&text, style::PLAIN, 0));
                self.emit(prefix, body);
                if literal {
                    let end = block_end(i, indent);
                    self.code(prefix, &lines[i..end]);
                    i = end;
                }
                continue;
            }
            // Interactive examples are literal up to the next blank line.
            if paragraph.is_empty() && t.starts_with(">>>") {
                let start = i - 1;
                while i < lines.len() && !lines[i].trim().is_empty() {
                    i += 1;
                }
                self.code(prefix, &lines[start..i]);
                continue;
            }
            // `::` introduces a literal block.
            if t.ends_with("::") {
                let lead = match t.strip_suffix(" ::") {
                    Some(before) => before.trim_end(),
                    None if t == "::" => "",
                    None => &t[..t.len() - 1],
                };
                if !lead.is_empty() {
                    if !paragraph.is_empty() {
                        paragraph.push(' ');
                    }
                    paragraph.push_str(lead);
                }
                flush!();
                let end = block_end(i, indent);
                self.code(prefix, &lines[i..end]);
                i = end;
                continue;
            }
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(t.strip_prefix("| ").unwrap_or(t));
            if t.starts_with("| ") {
                flush!();
            }
        }
        flush!();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str, kind: &str) -> Vec<String> {
        render(source, kind, 80)
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect())
            .collect()
    }

    fn md(source: &str) -> Vec<String> {
        text(source, "text/markdown")
    }

    fn rst(source: &str) -> Vec<String> {
        text(source, "text/x-rst; charset=UTF-8")
    }

    #[test]
    fn markdown_blocks() {
        assert_eq!(md("# Title\ntext"), ["Title", "═════", "", "text"]);
        assert_eq!(md("Sub\n---"), ["Sub", "───"]);
        assert_eq!(md("one\ntwo\n\n> quoted"), ["one two", "", "▌ quoted"]);
        assert_eq!(
            md("- a\n  more\n1. b\n- [x] c"),
            ["• a more", "1. b", "☑ c"]
        );
        assert_eq!(md("````\n```\n<b>\n````"), ["  ▏ ```", "  ▏ <b>"]);
        assert_eq!(md("<!--\nhidden\n-->\nshown"), ["shown"]);
    }

    #[test]
    fn markdown_inline() {
        assert_eq!(
            md("[![ci](a.svg)](https://ci) ![x](y)"),
            Vec::<String>::new()
        );
        assert_eq!(
            md("<p align=\"c\">**B** _i_ &amp; `<x>`</p>"),
            ["B i & <x>"]
        );
        assert_eq!(md("snake_case __init 2 * 3"), ["snake_case __init 2 * 3"]);
        assert_eq!(
            md("[d][r] a < b\n\n[r]: https://d"),
            ["d (https://d) a < b"]
        );
    }

    #[test]
    fn markdown_tables_are_aligned() {
        let out = md("| a | long |\n|---|---|\n| 1 | 2 |");
        assert_eq!(out, ["a  long", "───────", "1  2   "]);
    }

    #[test]
    fn rst_blocks() {
        assert_eq!(
            rst("=====\nTitle\n=====\n\nSub\n---\nbody"),
            ["Title", "═════", "", "Sub", "───", "", "body"]
        );
        assert_eq!(
            rst("Run::\n\n    pip install x\n\nok"),
            ["Run:", "", "  ▏ pip install x", "", "ok"]
        );
        assert_eq!(
            rst(".. code-block:: python\n   :linenos:\n\n   import x"),
            ["  ▏ import x"]
        );
        assert_eq!(
            rst(".. image:: a.png\n   :alt: b\n\n.. a comment\n\ntext"),
            ["text"]
        );
        assert_eq!(rst(".. note::\n\n   Careful."), ["NOTE", "▌ Careful."]);
    }

    #[test]
    fn rst_inline_markup() {
        assert_eq!(rst("``a`` :class:`~x.Y` |badge| **b**"), ["a Y  b"]);
        assert_eq!(
            rst("`doc <https://d>`_ and Home_\n\n.. _home: https://h"),
            ["doc (https://d) and Home (https://h)"]
        );
    }

    #[test]
    fn detects_format_without_content_type() {
        assert_eq!(text("## A\n\n**b**", ""), ["A", "─", "", "b"]);
        assert_eq!(text("A\n=\n\n``b``", ""), ["A", "═", "", "b"]);
    }

    #[test]
    fn limit_marks_truncation() {
        let lines = limit(render("abc\n\ndef\n\nghi", "text/plain", 80), 4);
        assert_eq!(lines.len(), 4);
    }

    #[test]
    fn survives_malformed_input() {
        let samples = [
            "[",
            "![",
            "**",
            "`",
            "``",
            "<",
            "<a",
            "[a](",
            "é<é>",
            "|",
            "::",
            ".. ",
            "_",
            "a_",
            "> > > > > > > > > > x",
            "```",
            "<!--",
            "| a |\n|--",
            ":x:`",
            "== ==",
            "+-",
        ];
        for s in samples {
            md(s);
            rst(s);
        }
    }
}
