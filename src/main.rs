use std::process::ExitCode;

#[cfg(windows)]
mod windows;

fn main() -> ExitCode {
    #[cfg(windows)]
    {
        match windows::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("[ERROR] {error}");
                ExitCode::FAILURE
            }
        }
    }

    #[cfg(not(windows))]
    {
        eprintln!("[ERROR] ChromeRemoteAwake requires Windows.");
        ExitCode::FAILURE
    }
}
