use std::process::ExitCode;

use clap_version_flag::colorful_version;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // A lone version flag gets the coloured banner; anything else goes to clap.
    if matches!(args.as_slice(), [flag] if flag == "-V" || flag == "--version") {
        colorful_version!().print_and_exit();
    }
    ExitCode::from(pipinfo::commands::run(&args))
}
