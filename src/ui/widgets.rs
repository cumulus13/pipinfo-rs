//! Panels, tables, trees and side-by-side layout.

use super::{line, line_width, style, wrap, Line, Span};

fn pad(mut l: Line, width: usize, right: bool) -> Line {
    let fill = width.saturating_sub(line_width(&l));
    if fill > 0 {
        let span = Span::new(" ".repeat(fill), style::PLAIN);
        if right {
            l.insert(0, span);
        } else {
            l.push(span);
        }
    }
    l
}

/// A rounded box with a title, `width` cells wide.
pub fn panel(title: &str, body: &[Line], color: &'static str, width: usize) -> Vec<Line> {
    let inner = width.saturating_sub(4).max(2);
    let title = wrap(&line(title, color), inner.saturating_sub(2))
        .into_iter()
        .next()
        .unwrap_or_default();
    let rest = (inner + 2).saturating_sub(line_width(&title) + 3);
    let mut top = vec![Span::new("╭─ ", color)];
    top.extend(title);
    top.push(Span::new(format!(" {}╮", "─".repeat(rest)), color));
    let mut out = vec![top];
    for l in body.iter().flat_map(|l| wrap(l, inner)) {
        let mut row = vec![Span::new("│ ", color)];
        row.extend(pad(l, inner, false));
        row.push(Span::new(" │", color));
        out.push(row);
    }
    out.push(line(format!("╰{}╯", "─".repeat(inner + 2)), color));
    out
}

/// Two panels side by side; stacked when the terminal is narrow.
pub fn columns(
    left: (&str, &[Line], &'static str),
    right: (&str, &[Line], &'static str),
    width: usize,
) -> Vec<Line> {
    if width < 100 {
        let mut out = panel(left.0, left.1, left.2, width);
        out.extend(panel(right.0, right.1, right.2, width));
        return out;
    }
    let (lw, rw) = (width / 2, width - width / 2 - 1);
    let height =
        |body: &[Line], w: usize| -> usize { body.iter().map(|l| wrap(l, w - 4).len()).sum() };
    let rows = height(left.1, lw).max(height(right.1, rw));
    let filled = |body: &[Line], w: usize| {
        let mut body = body.to_vec();
        body.resize(body.len() + rows - height(&body, w), Vec::new());
        body
    };
    let a = panel(left.0, &filled(left.1, lw), left.2, lw);
    let b = panel(right.0, &filled(right.1, rw), right.2, rw);
    a.into_iter()
        .zip(b)
        .map(|(mut a, b)| {
            a.push(Span::new(" ", style::PLAIN));
            a.extend(b);
            a
        })
        .collect()
}

pub struct Column {
    pub header: &'static str,
    pub style: &'static str,
    pub right: bool,
}

pub fn col(header: &'static str, style: &'static str) -> Column {
    Column {
        header,
        style,
        right: false,
    }
}

/// Column-aligned table that shrinks the widest columns to fit `width`.
/// Headers are omitted when all of them are empty.
pub fn table(cols: &[Column], rows: &[Vec<Line>], width: usize) -> Vec<Line> {
    let gap = 2;
    let mut widths: Vec<usize> = cols
        .iter()
        .enumerate()
        .map(|(i, c)| {
            rows.iter()
                .filter_map(|r| r.get(i).map(line_width))
                .chain([super::text_width(c.header)])
                .max()
                .unwrap_or(0)
        })
        .collect();
    let available = width.saturating_sub(gap * cols.len().saturating_sub(1));
    while widths.iter().sum::<usize>() > available {
        match widths.iter_mut().max() {
            Some(w) if *w > 4 => *w -= 1,
            _ => break,
        }
    }
    let row = |cells: Vec<Line>, out: &mut Vec<Line>| {
        let wrapped: Vec<Vec<Line>> = cells
            .iter()
            .zip(&widths)
            .map(|(c, &w)| wrap(c, w))
            .collect();
        let height = wrapped.iter().map(Vec::len).max().unwrap_or(1);
        for y in 0..height {
            let mut l = Vec::new();
            for (i, cell) in wrapped.iter().enumerate() {
                if i > 0 {
                    l.push(Span::new(" ".repeat(gap), style::PLAIN));
                }
                let part = cell.get(y).cloned().unwrap_or_default();
                l.extend(pad(part, widths[i], cols[i].right));
            }
            out.push(l);
        }
    };
    let mut out = Vec::new();
    if cols.iter().any(|c| !c.header.is_empty()) {
        row(
            cols.iter().map(|c| line(c.header, style::BOLD)).collect(),
            &mut out,
        );
        let total = widths.iter().sum::<usize>() + gap * cols.len().saturating_sub(1);
        out.push(line("─".repeat(total), style::DIM));
    }
    for r in rows {
        let cells = cols
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut cell = r.get(i).cloned().unwrap_or_default();
                for s in cell.iter_mut().filter(|s| s.style.is_empty()) {
                    s.style = c.style;
                }
                cell
            })
            .collect();
        row(cells, &mut out);
    }
    out
}

/// A two-level tree: categories with up to `limit` children each.
pub fn tree(groups: &[(String, Vec<String>)], limit: usize) -> Vec<Line> {
    let mut out = Vec::new();
    for (i, (name, items)) in groups.iter().enumerate() {
        let last_group = i + 1 == groups.len();
        let branch = if last_group {
            "└── "
        } else {
            "├── "
        };
        out.push(vec![
            Span::new(branch, style::DIM),
            Span::new(name, style::CYAN),
        ]);
        let stem = if last_group { "    " } else { "│   " };
        let shown = items.len().min(limit);
        let more = items.len() - shown;
        for (j, item) in items.iter().take(shown).enumerate() {
            let twig = if j + 1 == shown && more == 0 {
                "└── "
            } else {
                "├── "
            };
            out.push(vec![
                Span::new(format!("{stem}{twig}"), style::DIM),
                Span::new(item, style::PLAIN),
            ]);
        }
        if more > 0 {
            out.push(line(format!("{stem}└── ... and {more} more"), style::DIM));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_and_columns_have_uniform_width() {
        let body = vec![line("x".repeat(150), ""), line("📦 short", "")];
        for l in panel("ℹ Title", &body, "", 60) {
            assert_eq!(line_width(&l), 60);
        }
        for l in columns(("a", &body, ""), ("b", &body[1..], ""), 120) {
            assert_eq!(line_width(&l), 120);
        }
    }

    #[test]
    fn table_fits_width() {
        let rows = vec![vec![line("name", ""), line("d".repeat(200), "")]];
        let cols = [col("A", ""), col("B", "")];
        assert!(table(&cols, &rows, 50).iter().all(|l| line_width(l) <= 50));
    }
}
