use std::process::ExitCode;
use clap_version_flag::colorful_version;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 2 && (args[1] == "-V" && args[1] == "--version") {
        let version = colorful_version!();
        version.print_and_exit();
    }
    let os_args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    ExitCode::from(pipinfo::commands::run(&os_args))
}
