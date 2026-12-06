use std::fmt::Display;
use std::process::ExitCode;

mod cli;
#[cfg(windows)]
mod diagnostics;
#[cfg(windows)]
mod windows;

fn main() -> ExitCode {
    let mode = match cli::startup(std::env::args_os().skip(1)) {
        Ok(mode) => mode,
        Err(error) => {
            report_error(error);
            return ExitCode::FAILURE;
        }
    };
    match mode {
        cli::Startup::Help => print_response(cli::OPTIONS),
        cli::Startup::Version => print_response(cli::VERSION),
        cli::Startup::Console | cli::Startup::Tray => return run(mode),
    }
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn run(mode: cli::Startup) -> ExitCode {
    let _instance = match windows::single_instance() {
        Ok(instance) => instance,
        Err(error) => {
            report_error(error);
            return ExitCode::FAILURE;
        }
    };
    let result = match mode {
        cli::Startup::Console => windows::run_console(),
        cli::Startup::Tray => return windows::run_tray(),
        _ => unreachable!("startup information was already handled"),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report_error(error);
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn run(_: cli::Startup) -> ExitCode {
    report_error("ChromeRemoteAwake requires Windows.");
    ExitCode::FAILURE
}

fn print_response(response: &str) {
    #[cfg(windows)]
    println!(
        "{}",
        diagnostics::LocalTimestamp::now().prefix_lines(response, "\n")
    );
    #[cfg(not(windows))]
    println!("{response}");
}

fn report_error(error: impl Display) {
    #[cfg(windows)]
    eprintln!(
        "{}",
        diagnostics::Diagnostic::new(diagnostics::Level::Error, error).line
    );
    #[cfg(not(windows))]
    eprintln!("[ERROR] {error}");
}
