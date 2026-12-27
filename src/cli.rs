//! Command line interface, defined with `clap`.

use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{CommandFactory, Parser, ValueEnum};

const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Magenta.on_default())
    .usage(AnsiColor::Magenta.on_default())
    .literal(AnsiColor::Yellow.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Magenta.on_default().effects(Effects::BOLD));

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Parser)]
#[command(
    name = "pipinfo",
    version,
    about = "🐍 PyPI Package Information Tool - Get detailed info about Python packages",
    styles = STYLES
)]
pub struct Args {
    /// 📦 Package names or search queries
    #[arg(value_name = "PACKAGE")]
    pub packages: Vec<String>,
    /// ❓ Check packages from a requirements file exist
    #[arg(short, long, value_name = "FILE")]
    pub check: Option<String>,
    /// 🔍 Show only the latest version's files
    #[arg(short, long)]
    pub last: bool,
    /// 📋 Show all available versions
    #[arg(short = 'A', long)]
    pub all_versions: bool,
    /// 📥 Download the package (SHA-256 verified)
    #[arg(short, long)]
    pub download: bool,
    /// 📁 Download directory
    #[arg(short, long, default_value = ".")]
    pub path: String,
    /// 🔢 Version to download (default: latest)
    #[arg(short, long, value_name = "VERSION")]
    pub version_download: Option<String>,
    /// 👤 Show author information
    #[arg(short, long)]
    pub author: bool,
    /// 🏠 Show the home page URL
    #[arg(short = 'H', long)]
    pub home: bool,
    /// 🔖 Show classifiers
    #[arg(short, long)]
    pub tags: bool,
    /// 🔗 Show all project URLs
    #[arg(short, long)]
    pub urls: bool,
    /// 🔍 Show search results only
    #[arg(short, long)]
    pub search_only: bool,
    /// 📋 Show dependencies
    #[arg(short, long)]
    pub requirements: bool,
    /// 💢 With -r: export dependencies to a file
    #[arg(short, long)]
    pub export: bool,
    /// 🐜 Export file name (default: requirements.txt)
    #[arg(short = 'E', long, value_name = "NAME")]
    pub export_name: Option<String>,
    /// 💻 Open the local web interface
    #[arg(short, long)]
    pub gui: bool,
    /// 🚿 Show the full description
    #[arg(short, long)]
    pub full: bool,
    /// 🐞 Print diagnostic messages
    #[arg(long)]
    pub debug: bool,
    /// 🔊 With -c: show status, size, timing and retries
    #[arg(long)]
    pub verbose: bool,
    /// 🔁 With -c: attempts per package
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=20))]
    pub retries: u32,
    /// ⏳ With -c: request timeout in seconds
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub timeout: u64,
    /// 🚀 With -c: parallel checks
    #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u8).range(1..=32))]
    pub jobs: u8,
    /// 📄 Machine-readable JSON output
    #[arg(long)]
    pub json: bool,
    /// 🚫 Do not read or write any cache
    #[arg(long)]
    pub no_cache: bool,
    /// 🎨 When to use colour
    #[arg(long, value_name = "WHEN", value_enum, default_value_t = ColorChoice::Auto)]
    pub color: ColorChoice,
}

/// Parse arguments that exclude the program name.
pub fn parse(argv: &[String]) -> Result<Args, clap::Error> {
    Args::try_parse_from(std::iter::once("pipinfo").chain(argv.iter().map(String::as_str)))
}

pub fn print_help() {
    // A closed stdout is not worth reporting.
    let _ = Args::command().print_help();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Args, clap::Error> {
        parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn definition_is_consistent() {
        Args::command().debug_assert();
    }

    #[test]
    fn parses_bundles_values_and_terminator() {
        let a = p("celery -re -Edeps.txt --jobs=2 -v 1.0 -- -x").unwrap();
        assert!(a.requirements && a.export);
        assert_eq!(a.export_name.as_deref(), Some("deps.txt"));
        assert_eq!((a.jobs, a.version_download.as_deref()), (2, Some("1.0")));
        assert_eq!(a.packages, ["celery", "-x"]);
    }

    #[test]
    fn rejects_bad_input() {
        for bad in ["--nope", "-z", "-c", "--retries 0", "--last=1", "--color x"] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }
}
