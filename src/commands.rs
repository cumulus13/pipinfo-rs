//! Command execution and presentation.

use std::collections::BTreeMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::cache::Cache;
use crate::cli::{self, Args, ColorChoice};
use crate::config::Config;
use crate::json::{Value, ValueExt};
use crate::pypi::{self, CheckResult, Client, FetchError, Package, State};
use crate::requirements;
use crate::ui::widgets::{self, col, Column};
use crate::ui::{self, line, markdown, style, Line, Span};

const OK: u8 = 0;
const FAIL: u8 = 1;
const UNCHECKED: u8 = 2;
const USAGE: u8 = 2;

/// Entry point; returns the process exit code.
pub fn run(argv: &[String]) -> u8 {
    let args = match cli::parse(argv) {
        Ok(a) => a,
        Err(e) => {
            // Help and version arrive here too; clap picks the stream and code.
            let _ = e.print();
            return u8::try_from(e.exit_code()).unwrap_or(USAGE);
        }
    };
    ui::init_color(match args.color {
        ColorChoice::Always => "always",
        ColorChoice::Never => "never",
        ColorChoice::Auto => "auto",
    });
    if args.packages.is_empty() && args.check.is_none() && !args.gui {
        cli::print_help();
        return OK;
    }

    let cfg = Config::load();
    let debug = args.debug || std::env::var("PIPINFO_DEBUG").is_ok_and(|v| v == "1" || v == "true");
    if debug {
        eprintln!("debug: config file: {:?}", cfg.source);
    }
    let cache = if args.no_cache {
        Cache::disabled()
    } else {
        Cache::new(&cfg, debug)
    };
    let client = match Client::new(&cfg, cache, debug) {
        Ok(c) => c,
        Err(e) => {
            ui::error(&format!("cannot initialise the HTTP client: {e}"));
            return FAIL;
        }
    };

    if args.gui {
        return match crate::gui::serve(&client, args.packages.first().map(String::as_str)) {
            Ok(()) => OK,
            Err(e) => {
                ui::error(&format!("cannot start the web interface: {e}"));
                FAIL
            }
        };
    }

    let mut code = OK;
    if let Some(file) = &args.check {
        code = check(&client, &args, Path::new(file));
        if args.packages.is_empty() {
            return code;
        }
    }

    if args.search_only {
        for query in &args.packages {
            code = code.max(search_only(&client, &args, query));
        }
        return code;
    }

    let mut documents = Vec::new();
    for query in &args.packages {
        let package = match resolve(&client, &args, query) {
            Ok(Some(p)) => p,
            Ok(None) => {
                code = code.max(FAIL);
                continue;
            }
            Err(e) => {
                ui::error(&format!("cannot fetch '{query}': {e}"));
                code = code.max(FAIL);
                continue;
            }
        };
        if args.json {
            documents.push(package.raw);
        } else {
            code = code.max(show(&client, &cfg, &args, &package));
        }
    }
    if args.json {
        ui::emit(&format!("[{}]", documents.join(",")));
    }
    code
}

/// Exact lookup, falling back to search and an interactive choice.
fn resolve(client: &Client, args: &Args, query: &str) -> Result<Option<Package>, FetchError> {
    ui::status(&format!("🔍 Fetching details for '{query}'..."));
    let first = client.package(query);
    ui::clear_status();
    match first {
        Ok(p) => return Ok(Some(p)),
        Err(FetchError::NotFound) => {}
        Err(e) => return Err(e),
    }
    if args.json {
        ui::error(&format!("package '{query}' not found"));
        return Ok(None);
    }
    ui::warn(&format!(
        "package '{query}' not found, searching for similar packages..."
    ));
    let names = client.search(query, 30);
    let chosen = match names.len() {
        0 => {
            ui::error(&format!("no packages found matching '{query}'"));
            return Ok(None);
        }
        // Never act on a guess: downloading a look-alike name is a typosquat risk.
        _ => select(query, &names),
    };
    chosen.map(|n| client.package(&n)).transpose()
}

fn select(query: &str, names: &[String]) -> Option<String> {
    ui::say(
        format!("\n🔍 Found {} packages matching '{query}':", names.len()),
        style::YELLOW,
    );
    let rows: Vec<Vec<Line>> = names
        .iter()
        .enumerate()
        .map(|(i, n)| vec![line((i + 1).to_string(), ""), line(n, "")])
        .collect();
    ui::print(&widgets::table(
        &[col("#", style::CYAN), col("Package Name", style::GREEN)],
        &rows,
        ui::term_width(),
    ));
    if !std::io::stdin().is_terminal() {
        ui::error("not running interactively; re-run with an exact package name");
        return None;
    }
    print!("Select a package number (or 0 to cancel) [0]: ");
    std::io::stdout().flush().ok()?;
    let mut input = String::new();
    std::io::stdin().lock().read_line(&mut input).ok()?;
    let choice: usize = input.trim().parse().unwrap_or(0);
    let picked = choice.checked_sub(1).and_then(|i| names.get(i)).cloned();
    if picked.is_none() {
        ui::warn("selection cancelled");
    }
    picked
}

fn search_only(client: &Client, args: &Args, query: &str) -> u8 {
    ui::status(&format!("🔍 Searching PyPI for '{query}'..."));
    let names = client.search(query, 50);
    ui::clear_status();
    if args.json {
        ui::emit(&serde_json::json!(names).to_string());
        return if names.is_empty() { FAIL } else { OK };
    }
    if names.is_empty() {
        ui::error(&format!("no packages found matching '{query}'"));
        return FAIL;
    }
    // Details are fetched for the best matches only, to stay polite to PyPI.
    let rows: Vec<Vec<Line>> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let details = (i < 15).then(|| client.package(n).ok()).flatten();
            let field = |k: &str| {
                details
                    .as_ref()
                    .map_or("-".to_string(), |p| p.info()[k].text().to_string())
            };
            vec![
                line(n, ""),
                line(field("version"), ""),
                line(truncate(&field("summary"), 100), ""),
            ]
        })
        .collect();
    ui::say(format!("\n🔍 Search Results for '{query}'"), style::BOLD);
    ui::print(&widgets::table(
        &[
            col("Package Name", style::GREEN),
            col("Version", style::YELLOW),
            col("Description", ""),
        ],
        &rows,
        ui::term_width(),
    ));
    OK
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 3).collect::<String>() + "..."
    }
}

fn show(client: &Client, cfg: &Config, args: &Args, package: &Package) -> u8 {
    let info = package.info();
    let mut code = OK;
    let mut acted = false;
    if args.author {
        acted = true;
        show_field("👤 Author", info["author"].text());
        show_field("📧 Email", info["author_email"].text());
    }
    if args.home {
        acted = true;
        let home = [
            info["home_page"].text(),
            info["project_urls"]["Homepage"].text(),
            info["project_urls"]["homepage"].text(),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("");
        show_field("🏠 Home Page", home);
    }
    if args.tags {
        acted = true;
        ui::say("🔖 Package Tags/Classifiers:", style::YELLOW);
        for c in info["classifiers"].items() {
            ui::say(format!("  • {}", c.text()), style::PLAIN);
        }
    }
    if args.urls {
        acted = true;
        ui::say("🔗 Project URLs:", style::YELLOW);
        // Printed unwrapped so URLs stay clickable and copyable.
        for (kind, url) in info["project_urls"].members() {
            ui::print(&[vec![
                Span::new(format!("  🌐 {kind}: "), style::CYAN),
                Span::new(url.text(), style::PLAIN),
            ]]);
        }
    }
    if args.all_versions {
        acted = true;
        show_all_versions(package);
    }
    if args.requirements {
        acted = true;
        code = code.max(show_requirements(info, args));
    }
    if args.download {
        acted = true;
        code = code.max(download(client, cfg, args, package));
    }
    if !acted {
        show_overview(package, args.last, args.full);
    }
    code
}

fn show_field(label: &str, value: &str) {
    let value = if value.is_empty() { "N/A" } else { value };
    ui::print(&[vec![
        Span::new(format!("{label}: "), style::YELLOW),
        Span::new(value, style::PLAIN),
    ]]);
}

pub fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < 3 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", ["B", "KB", "MB", "GB"][unit])
}

/// `2024-05-29T15:37:49Z` to `May 29, 2024`; other input is returned as is.
pub fn format_date(iso: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut parts = iso.get(..10).unwrap_or("").split('-');
    let parsed = (|| {
        let y: u16 = parts.next()?.parse().ok()?;
        let m: usize = parts.next()?.parse().ok()?;
        let d: u8 = parts.next()?.parse().ok()?;
        Some(format!("{} {d:02}, {y}", MONTHS.get(m.checked_sub(1)?)?))
    })();
    parsed.unwrap_or_else(|| {
        if iso.is_empty() {
            "Unknown".into()
        } else {
            iso.into()
        }
    })
}

fn releases_table(package: &Package, latest: &str, limit: usize, all: bool) -> Vec<Line> {
    let summaries = pypi::release_summaries(&package.data);
    let rows: Vec<Vec<Line>> = summaries
        .iter()
        .filter(|r| all || r.count > 0)
        .take(limit)
        .enumerate()
        .map(|(i, r)| {
            let mut version = line(r.version, "");
            if r.version == latest {
                version.push(Span::new(" ◀ latest", style::RED));
            }
            let size = if r.size == 0 {
                "—".into()
            } else {
                format_size(r.size)
            };
            let mut row = vec![
                version,
                line(format_date(r.uploaded), ""),
                line(r.count.to_string(), ""),
                line(size, ""),
            ];
            if all {
                row.insert(0, line((i + 1).to_string(), ""));
                let kinds: Vec<&str> = r
                    .kinds
                    .iter()
                    .map(|k| if *k == "bdist_wheel" { "wheel" } else { k })
                    .collect();
                row.push(line(kinds.join("  "), ""));
            }
            row
        })
        .collect();
    let right = |header, st| Column {
        header,
        style: st,
        right: true,
    };
    let mut cols = vec![
        col("Version", style::GREEN),
        col("Release Date", style::CYAN),
        right("Files", style::YELLOW),
        right("Size", style::MAGENTA),
    ];
    if all {
        cols.insert(0, right("#", style::DIM));
        cols.push(col("Types", style::BLUE));
    }
    widgets::table(&cols, &rows, ui::term_width())
}

fn show_all_versions(package: &Package) {
    let total = package.data["releases"].members().count();
    if total == 0 {
        ui::warn("no releases found for this package");
        return;
    }
    ui::blank();
    ui::say(
        format!(
            "📦 All Versions — {}  ({total} total)",
            package.info()["name"].text()
        ),
        style::BOLD,
    );
    ui::print(&releases_table(
        package,
        package.info()["version"].text(),
        usize::MAX,
        true,
    ));
    ui::blank();
    ui::say(
        "💡 Use -v <version> with --download for a specific version",
        style::DIM,
    );
}

fn pairs(
    items: &[(&str, &str)],
    key_style: &'static str,
    value_style: &'static str,
    width: usize,
) -> Vec<Line> {
    let rows: Vec<Vec<Line>> = items
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| vec![line(k, ""), line(v, "")])
        .collect();
    widgets::table(&[col("", key_style), col("", value_style)], &rows, width)
}

fn classifier_groups(info: &Value) -> Vec<(String, Vec<String>)> {
    let mut groups: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for c in info["classifiers"].items() {
        if let Some((head, tail)) = c.text().split_once(" :: ") {
            groups.entry(head).or_default().push(tail.to_string());
        }
    }
    groups
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

fn show_overview(package: &Package, last_only: bool, full: bool) {
    let info = package.info();
    let width = ui::term_width();
    let text = |k: &str| info[k].text();
    let version = text("version");
    let print_panel = |title: &str, body: &[Line], color| {
        ui::print(&widgets::panel(title, body, color, width));
        ui::blank();
    };

    ui::blank();
    print_panel(
        "📋 Package Information",
        &[
            Vec::new(),
            vec![
                Span::new("📦 ", style::BLUE),
                Span::new(text("name"), style::WHITE),
                Span::new(format!(" {version}"), style::GREEN),
            ],
            Vec::new(),
            line(text("summary"), style::ITALIC_CYAN),
            Vec::new(),
        ],
        style::BLUE,
    );

    let releases = &package.data["releases"];
    if last_only {
        let rows: Vec<Vec<Line>> = pypi::files(&releases[version])
            .map(|f| {
                vec![
                    line(f.filename, ""),
                    line(f.kind, ""),
                    line(format_size(f.size), ""),
                    line(format_date(f.uploaded), ""),
                ]
            })
            .collect();
        if rows.is_empty() {
            ui::warn("no files found for the latest version");
            return;
        }
        ui::say(format!("📦 Latest Version ({version})"), style::BOLD);
        ui::print(&widgets::table(
            &[
                col("File", style::GREEN),
                col("Type", style::CYAN),
                col("Size", style::YELLOW),
                col("Upload Date", style::MAGENTA),
            ],
            &rows,
            width,
        ));
        return;
    }

    let half = if width >= 100 {
        width / 2 - 4
    } else {
        width - 4
    };
    let license = if text("license_expression").is_empty() {
        text("license")
    } else {
        text("license_expression")
    };
    let license = truncate(license.lines().next().unwrap_or(""), 120);
    let basic = pairs(
        &[
            ("🔖 Name", text("name")),
            ("🔢 Version", version),
            ("👤 Author", text("author")),
            ("📧 Author Email", text("author_email")),
            ("🏠 Home Page", text("home_page")),
            ("🔧 Maintainer", text("maintainer")),
            ("📨 Maintainer Email", text("maintainer_email")),
            ("📄 License", &license),
            ("🐍 Python Requires", text("requires_python")),
        ],
        style::YELLOW,
        style::PLAIN,
        half,
    );
    let urls: Vec<Line> = info["project_urls"]
        .members()
        .map(|(k, v)| {
            vec![
                Span::new(format!("🌐 {k}: "), style::CYAN),
                Span::new(v.text(), style::LINK),
            ]
        })
        .collect();
    if urls.is_empty() {
        print_panel("💡 Basic Information", &basic, style::GREEN);
    } else {
        ui::print(&widgets::columns(
            ("💡 Basic Information", &basic, style::GREEN),
            ("🔗 Links", &urls, style::BLUE),
            width,
        ));
        ui::blank();
    }

    let groups = classifier_groups(info);
    if !groups.is_empty() {
        print_panel("🔖 Categories", &widgets::tree(&groups, 5), style::YELLOW);
    }

    let description = text("description").trim();
    if description.len() > 100 {
        let mut body = markdown::render(description, text("description_content_type"), width - 4);
        if !full {
            body = markdown::limit(body, 2000);
        }
        print_panel("📖 Description", &body, style::CYAN);
    }

    if releases.members().next().is_some() {
        ui::say("📦 Recent Releases", style::BOLD);
        ui::print(&releases_table(package, version, 10, false));
        ui::blank();
    }

    let summaries = pypi::release_summaries(&package.data);
    let files: usize = summaries.iter().map(|r| r.count).sum();
    let size: u64 = summaries.iter().map(|r| r.size).sum();
    let stats = pairs(
        &[
            ("📊 Total Versions", &summaries.len().to_string()),
            ("📁 Total Files", &files.to_string()),
            ("💾 Total Size", &format_size(size)),
        ],
        style::YELLOW,
        style::WHITE,
        width - 4,
    );
    ui::print(&widgets::panel(
        "📈 Statistics",
        &stats,
        style::MAGENTA,
        width,
    ));
}

fn show_requirements(info: &Value, args: &Args) -> u8 {
    let name = info["name"].text();
    let python = info["requires_python"].text();
    let requires: Vec<&str> = info["requires_dist"]
        .items()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if requires.is_empty() && python.is_empty() {
        ui::say(
            format!("📋 No dependencies found for {name}"),
            style::YELLOW,
        );
        return OK;
    }
    if args.export {
        let target = args.export_name.as_deref().unwrap_or("requirements.txt");
        let content: String = requires.iter().map(|r| ui::sanitize(r) + "\n").collect();
        if let Err(e) = std::fs::write(target, content) {
            ui::error(&format!("cannot write {target}: {e}"));
            return FAIL;
        }
        ui::say(
            format!("✅ Exported requirements to {target}"),
            style::YELLOW,
        );
    }
    let width = ui::term_width();
    let show = |title: String, body: &[Line], color| {
        ui::print(&widgets::panel(&title, body, color, width));
        ui::blank();
    };
    ui::blank();
    show(
        "📋 Package Dependencies".into(),
        &[line(format!("📋 Requirements for {name}"), style::WHITE)],
        style::BLUE,
    );
    if !python.is_empty() {
        let body = pairs(
            &[("🐍 Python Version", python)],
            style::YELLOW,
            style::GREEN,
            width - 4,
        );
        show("🐍 Python Requirements".into(), &body, style::GREEN);
    }
    let groups = requirements::group(requires.iter().copied());
    for (title, deps, color) in [
        ("📦 Core Dependencies", &groups.core, style::BLUE),
        ("🔩 Optional Dependencies", &groups.optional, style::YELLOW),
        ("🔧 Development Dependencies", &groups.dev, style::MAGENTA),
        ("🧪 Testing Dependencies", &groups.test, style::CYAN),
    ] {
        if deps.is_empty() {
            continue;
        }
        let rows: Vec<Vec<Line>> = deps
            .iter()
            .map(|d| {
                let marker = if d.marker.is_empty() {
                    "always"
                } else {
                    &d.marker
                };
                vec![line(&d.name, ""), line(&d.version, ""), line(marker, "")]
            })
            .collect();
        let body = widgets::table(
            &[
                col("Package", style::GREEN),
                col("Version", style::YELLOW),
                col("Condition", style::CYAN),
            ],
            &rows,
            width - 4,
        );
        show(format!("{title} ({})", deps.len()), &body, color);
    }
    ui::say(
        format!("💡 Total dependencies: {}", requires.len()),
        style::DIM,
    );
    OK
}

fn download(client: &Client, cfg: &Config, args: &Args, package: &Package) -> u8 {
    let info = package.info();
    let name = info["name"].text();
    let version = match args.version_download.as_deref() {
        None | Some("latest") => info["version"].text(),
        Some(v) => v,
    };
    let release = &package.data["releases"][version];
    let Some(file) = pypi::select_file(release, std::env::consts::OS, std::env::consts::ARCH)
    else {
        ui::error(&format!("no files available for {name} {version}"));
        return FAIL;
    };
    let mut dir = cfg
        .download_path
        .clone()
        .unwrap_or_else(|| PathBuf::from(&args.path));
    if cfg.download_in_subfolder && requirements::is_valid_name(name) {
        dir.push(name);
    }
    ui::say(
        format!("\n📥 Downloading {name} (version: {version})..."),
        style::GREEN,
    );
    let total = file.size;
    let result = client.download(&file, &dir, |done| {
        let ratio = if total == 0 {
            0.0
        } else {
            (done as f64 / total as f64).min(1.0)
        };
        let filled = (ratio * 30.0) as usize;
        ui::status(&format!(
            "📥 {}{} {:5.1}%  {} / {}",
            "━".repeat(filled),
            "╌".repeat(30 - filled),
            ratio * 100.0,
            format_size(done),
            format_size(total),
        ));
    });
    ui::clear_status();
    match result {
        Ok(path) => {
            ui::say(format!("✅ Downloaded: {}", path.display()), style::GREEN);
            ui::say("🔒 SHA-256 verified", style::DIM);
            OK
        }
        Err(e) => {
            ui::error(&format!("download failed: {e}"));
            FAIL
        }
    }
}

fn status_line(r: &CheckResult) -> Line {
    let (icon, label, color) = match r.state {
        State::Found => ("✅", "EXIST", style::GREEN),
        State::Missing => ("❌", "NOT FOUND", style::RED),
        State::Error => ("⚠ ", "ERROR", style::YELLOW),
    };
    let mut l = vec![
        Span::new(format!("{icon} "), color),
        Span::new("check ", style::YELLOW),
        Span::new(format!("'{}' ", r.name), style::CYAN),
        Span::new(label, color),
    ];
    if r.state == State::Error {
        l.push(Span::new(format!(" {}", r.detail), style::DIM));
    }
    l
}

/// Check names in parallel; results are reported and returned in file order.
fn check_all(client: &Client, args: &Args, names: &[String]) -> Vec<CheckResult> {
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    let mut results: Vec<Option<CheckResult>> = names.iter().map(|_| None).collect();
    thread::scope(|scope| {
        for _ in 0..usize::from(args.jobs).min(names.len()) {
            let tx = tx.clone();
            let next = &next;
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(name) = names.get(i) else { break };
                let result = client.check(
                    name,
                    args.retries,
                    Duration::from_secs(args.timeout),
                    |attempt, why| {
                        if args.verbose {
                            ui::warn(&format!(
                                "{name}: attempt {attempt}/{} failed: {why}",
                                args.retries
                            ));
                        }
                    },
                );
                if tx.send((i, result)).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        let mut shown = 0;
        for (i, result) in rx {
            results[i] = Some(result);
            if args.json {
                continue;
            }
            ui::clear_status();
            while let Some(Some(r)) = results.get(shown) {
                ui::print(&[status_line(r)]);
                if args.verbose {
                    ui::say(format!("  {}: {}", r.name, r.detail), style::DIM);
                }
                shown += 1;
            }
            if let Some(waiting) = names.get(shown) {
                ui::status(&format!("❓ check '{waiting}' ({shown}/{})", names.len()));
            }
        }
        ui::clear_status();
    });
    results.into_iter().flatten().collect()
}

fn check(client: &Client, args: &Args, file: &Path) -> u8 {
    let names = match requirements::read_file(file) {
        Ok(n) => n,
        Err(e) => {
            ui::error(&e);
            return FAIL;
        }
    };
    let results = check_all(client, args, &names);
    let count = |s| results.iter().filter(|r| r.state == s).count();
    let code = if count(State::Error) > 0 {
        UNCHECKED
    } else if count(State::Missing) > 0 {
        FAIL
    } else {
        OK
    };
    if args.json {
        match serde_json::to_string(&results) {
            Ok(text) => ui::emit(&text),
            Err(e) => {
                ui::error(&format!("cannot encode results: {e}"));
                return FAIL;
            }
        }
        return code;
    }
    let rows: Vec<Vec<Line>> = results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let status = match r.state {
                State::Found => line("✅ EXIST", style::GREEN),
                State::Missing => line("❌ NOT FOUND", style::RED),
                State::Error => line("⚠  ERROR", style::YELLOW),
            };
            let mut row = vec![
                line((i + 1).to_string(), ""),
                line(&r.name, ""),
                status,
                line(&r.version, ""),
            ];
            if args.verbose {
                row.push(line(&r.detail, ""));
            }
            row
        })
        .collect();
    let mut cols = vec![
        col("#", style::DIM),
        col("Package Name", style::CYAN),
        col("Status", style::BOLD),
        col("Latest Version", style::YELLOW),
    ];
    if args.verbose {
        cols.push(col("Detail", style::DIM));
    }
    ui::blank();
    ui::say(
        format!("📋 Check Results from {}", file.display()),
        style::BOLD,
    );
    ui::print(&widgets::table(&cols, &rows, ui::term_width()));
    let unchecked: Vec<&str> = results
        .iter()
        .filter(|r| r.state == State::Error)
        .map(|r| r.name.as_str())
        .collect();
    if !unchecked.is_empty() {
        ui::warn(&format!(
            "{} package(s) could not be checked (not necessarily missing): {}",
            unchecked.len(),
            unchecked.join(", ")
        ));
        ui::say(
            "💡 Re-run with --verbose, or raise --timeout / --retries",
            style::DIM,
        );
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes_and_dates() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_date("2024-05-09T15:37:49.1Z"), "May 09, 2024");
        assert_eq!(format_date("junk"), "junk");
        assert_eq!(format_date("2024-00-01"), "2024-00-01");
    }
}
