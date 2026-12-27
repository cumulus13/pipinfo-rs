//! A forgiving Markdown subset renderer for package descriptions.

use super::{line, style, Line, Span};

/// Remove HTML tags and comments.
fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = if tail.starts_with("<!--") {
            tail.find("-->").map(|e| e + 3)
        } else if tail[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            tail.find('>').map(|e| e + 1)
        } else {
            None
        };
        match end {
            Some(e) => rest = &tail[e..],
            None => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `[text](url)` at the start of `s`: (text, url, bytes consumed).
fn link(s: &str) -> Option<(&str, &str, usize)> {
    let inner = s.strip_prefix('[')?;
    let mut depth = 1;
    let close = inner.char_indices().find_map(|(i, c)| {
        depth += match c {
            '[' => 1,
            ']' => -1,
            _ => 0,
        };
        (depth == 0).then_some(i)
    })?;
    let after = inner[close + 1..].strip_prefix('(')?;
    let end = after.find(')')?;
    Some((&inner[..close], &after[..end], close + end + 4))
}

fn inline(s: &str, base: &'static str) -> Line {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = s;
    let flush = |plain: &mut String, out: &mut Line| {
        if !plain.is_empty() {
            out.push(Span::new(std::mem::take(plain), base));
        }
    };
    while let Some(c) = rest.chars().next() {
        if let Some(n) = rest.strip_prefix('!').and_then(link).map(|l| l.2 + 1) {
            rest = &rest[n..]; // images and badges have no terminal form
            continue;
        }
        if let Some((text, url, n)) = link(rest) {
            flush(&mut plain, &mut out);
            let label = inline(text, style::LINK);
            if !label.is_empty() {
                out.extend(label);
                if url.starts_with("http") {
                    out.push(Span::new(format!(" ({url})"), style::DIM));
                }
            }
            rest = &rest[n..];
            continue;
        }
        let delimited = [("**", style::BOLD), ("`", style::CYAN)]
            .iter()
            .find_map(|&(d, st)| {
                let body = rest.strip_prefix(d)?;
                let end = body.find(d)?;
                Some((&body[..end], st, end + 2 * d.len()))
            });
        if let Some((body, st, n)) = delimited {
            flush(&mut plain, &mut out);
            out.push(Span::new(body, st));
            rest = &rest[n..];
            continue;
        }
        plain.push(c);
        rest = &rest[c.len_utf8()..];
    }
    flush(&mut plain, &mut out);
    out
}

pub fn render(text: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut code = false;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            code = !code;
            continue;
        }
        if code {
            out.push(line(
                format!("    {}", raw.replace('\t', "    ")),
                style::CYAN,
            ));
            continue;
        }
        let clean = strip_html(trimmed);
        let t = clean.trim();
        let rendered = if t.is_empty() {
            Vec::new()
        } else if t.starts_with('#') {
            inline(t.trim_start_matches('#').trim(), style::MAGENTA)
        } else if t.len() >= 3 && t.chars().all(|c| "-=*_".contains(c)) {
            line("─".repeat(20), style::DIM)
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            let indent = raw.len() - raw.trim_start().len();
            let mut l = line(format!("{}• ", " ".repeat(indent.min(8))), style::YELLOW);
            l.extend(inline(item, style::PLAIN));
            l
        } else {
            inline(t, style::PLAIN)
        };
        if rendered.is_empty() && out.last().map_or(true, Vec::is_empty) {
            continue;
        }
        out.push(rendered);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_subset() {
        let out: Vec<String> = render(
            "# Title\n\n![b](x)\n<p align=\"c\">**Bold** [doc](https://d)</p>\n- a < b\n```\n<x>\n```",
        )
        .iter()
        .map(|l| l.iter().map(|s| s.text.as_str()).collect())
        .collect();
        assert_eq!(
            out,
            ["Title", "", "Bold doc (https://d)", "• a < b", "    <x>"]
        );
    }

    #[test]
    fn survives_malformed_input() {
        for s in ["[", "![", "**", "`", "<", "<a", "[a](", "é<é>"] {
            render(s);
        }
    }
}
