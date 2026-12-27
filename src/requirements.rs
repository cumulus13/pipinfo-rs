//! Parsing of requirement files and PEP 508 requirement strings.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Whether `name` is a valid distribution name (PEP 508).
pub fn is_valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 214
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(c))
}

/// PEP 503 normalised form.
pub fn normalize(name: &str) -> String {
    name.to_ascii_lowercase()
        .split(['-', '_', '.'])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn leading_name(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))
        .unwrap_or(s.len());
    &s[..end]
}

/// One `requires_dist` entry.
#[derive(Debug, PartialEq)]
pub struct Dependency {
    pub name: String,
    pub version: String,
    pub marker: String,
}

#[derive(Debug, Default)]
pub struct Grouped {
    pub core: Vec<Dependency>,
    pub optional: Vec<Dependency>,
    pub dev: Vec<Dependency>,
    pub test: Vec<Dependency>,
}

pub fn parse_dependency(req: &str) -> Dependency {
    let (package, marker) = req.split_once(';').unwrap_or((req, ""));
    let package = package.trim();
    let name = leading_name(package);
    let spec = package[name.len()..]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Dependency {
        name: if name.is_empty() { package } else { name }.to_string(),
        version: if spec.is_empty() { "any".into() } else { spec },
        marker: marker.trim().to_string(),
    }
}

/// Categorise dependencies by their `extra` marker.
pub fn group<'a>(reqs: impl Iterator<Item = &'a str>) -> Grouped {
    let mut g = Grouped::default();
    for req in reqs.filter(|r| !r.is_empty()) {
        let dep = parse_dependency(req);
        let marker: String = dep
            .marker
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| if c == '\'' { '"' } else { c })
            .collect();
        let has = |extra: &str| marker.contains(&format!("extra==\"{extra}\""));
        if has("dev") || has("development") {
            g.dev.push(dep);
        } else if has("test") || has("testing") || has("tests") {
            g.test.push(dep);
        } else if marker.contains("extra==") {
            g.optional.push(dep);
        } else {
            g.core.push(dep);
        }
    }
    g
}

/// Package names in a requirements file, following `-r` includes.
///
/// Names are de-duplicated; URL, path and option lines are skipped.
pub fn read_file(path: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    walk(path, &mut names, &mut HashSet::new(), &mut HashSet::new())?;
    Ok(names)
}

fn walk(
    path: &Path,
    names: &mut Vec<String>,
    seen: &mut HashSet<String>,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot read {}: {e}", path.display());
    if !visited.insert(fs::canonicalize(path).map_err(fail)?) {
        return Ok(());
    }
    let text = fs::read_to_string(path).map_err(fail)?;
    let text = text
        .trim_start_matches('\u{feff}')
        .replace("\\\r\n", " ")
        .replace("\\\n", " ");
    for raw in text.lines() {
        let line = raw
            .split_once(" #")
            .or_else(|| raw.split_once("\t#"))
            .map_or(raw, |(a, _)| a)
            .trim();
        let include = line
            .strip_prefix("--requirement")
            .or_else(|| line.strip_prefix("-r"));
        if let Some(target) = include {
            let target = target.trim_start_matches(['=', ' ', '\t']);
            if !target.is_empty() && !target.contains("://") {
                let base = path.parent().unwrap_or_else(|| Path::new("."));
                walk(&base.join(target), names, seen, visited)?;
            }
            continue;
        }
        if line.is_empty() || line.starts_with(['#', '-', '.', '/']) {
            continue;
        }
        let name = leading_name(line);
        let rest = line[name.len()..].trim_start();
        // `git+https://...`, `C:\...` and `dir/pkg` are not index requirements.
        if !is_valid_name(name) || rest.starts_with(['+', ':', '/', '\\']) {
            continue;
        }
        if seen.insert(normalize(name)) {
            names.push(name.to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_includes_and_skips_non_index_lines() {
        let dir = std::env::temp_dir().join(format!("pipinfo-req-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("a.txt"),
            "\u{feff}requests==2.0 # c\n-r b.txt\nrich[x]>=1 ; python_version>'3'\n-e .\n\
             git+https://x/y\nhttps://x/y.whl\n./local\nC:\\pkg\n--index-url x\n",
        )
        .unwrap();
        fs::write(dir.join("b.txt"), "-r a.txt\nFlask\nRequests\n").unwrap();
        assert_eq!(
            read_file(&dir.join("a.txt")).unwrap(),
            ["requests", "Flask", "rich"]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn groups_dependencies() {
        let g = group(
            [
                "idna (>=2,<4)",
                "pytest; extra == 'test'",
                "black; extra==\"dev\"",
                "PySocks!=1.5; extra == \"socks\"",
            ]
            .into_iter(),
        );
        assert_eq!(g.core[0].version, "(>=2,<4)");
        assert_eq!((g.test.len(), g.dev.len(), g.optional.len()), (1, 1, 1));
    }

    #[test]
    fn validates_names() {
        assert!(is_valid_name("zope.interface"));
        for bad in ["", "-a", "a/b", "a b", "..", "a?x"] {
            assert!(!is_valid_name(bad), "{bad}");
        }
        assert_eq!(normalize("A__b.-c"), "a-b-c");
    }
}
