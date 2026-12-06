use std::fmt::Display;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub enum Level {
    Info,
    Warn,
    Error,
}

pub struct Diagnostic {
    pub level: Level,
    pub line: String,
}

impl Diagnostic {
    pub fn new(level: Level, message: impl Display) -> Self {
        let mut local = SYSTEMTIME::default();
        // SAFETY: Windows fills the valid, writable SYSTEMTIME for this call.
        unsafe { GetLocalTime(&mut local) };
        Self::at(local, level, message)
    }

    fn at(local: SYSTEMTIME, level: Level, message: impl Display) -> Self {
        let label = match level {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        };
        let SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDay: day,
            wHour: hour,
            wMinute: minute,
            wSecond: second,
            ..
        } = local;
        let line = format!(
            "[{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}] [{label}] {message}"
        );
        Self { level, line }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::interactive::Transcript;

    #[test]
    fn retained_diagnostics_keep_their_original_timestamps_across_midnight() {
        let before = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 31,
            wHour: 23,
            wMinute: 59,
            wSecond: 59,
            wMilliseconds: 999,
            ..Default::default()
        };
        let after = SYSTEMTIME {
            wYear: 2027,
            wMonth: 1,
            wDay: 1,
            ..Default::default()
        };

        let mut transcript = Transcript::default();
        transcript.log(Diagnostic::at(before, Level::Info, "Started").line);
        transcript.log(Diagnostic::at(after, Level::Warn, "Warning").line);
        transcript.log(Diagnostic::at(after, Level::Error, "Error").line);
        let expected = concat!(
            "[2026-12-31 23:59:59] [INFO] Started\r\n",
            "[2027-01-01 00:00:00] [WARN] Warning\r\n",
            "[2027-01-01 00:00:00] [ERROR] Error"
        );
        assert_eq!(transcript.text(), expected);

        transcript.display("cra> clear".into());
        transcript.clear_display();
        assert!(transcript.text().is_empty());
        transcript.show_diagnostics();
        assert_eq!(transcript.text(), expected);
    }
}
