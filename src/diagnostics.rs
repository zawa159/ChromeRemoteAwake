use std::fmt::{self, Display};

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub struct LocalTimestamp(SYSTEMTIME);

impl LocalTimestamp {
    pub fn now() -> Self {
        let mut local = SYSTEMTIME::default();
        // SAFETY: Windows fills the valid, writable SYSTEMTIME for this call.
        unsafe { GetLocalTime(&mut local) };
        Self(local)
    }

    pub fn prefix_lines(&self, text: &str, newline: &str) -> String {
        let prefix = format!("[{self}] ");
        let mut formatted = String::new();
        for (index, line) in text.lines().enumerate() {
            if index != 0 {
                formatted.push_str(newline);
            }
            if !line.is_empty() {
                formatted.push_str(&prefix);
                formatted.push_str(line);
            }
        }
        formatted
    }
}

impl Display for LocalTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDay: day,
            wHour: hour,
            wMinute: minute,
            wSecond: second,
            ..
        } = self.0;
        write!(
            f,
            "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
        )
    }
}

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
        Self::at(LocalTimestamp::now(), level, message)
    }

    fn at(time: LocalTimestamp, level: Level, message: impl Display) -> Self {
        let label = match level {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        };
        let line = format!("[{time}] [{label}] {message}");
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
        transcript.log(Diagnostic::at(LocalTimestamp(before), Level::Info, "Started").line);
        transcript.log(Diagnostic::at(LocalTimestamp(after), Level::Warn, "Warning").line);
        transcript.log(Diagnostic::at(LocalTimestamp(after), Level::Error, "Error").line);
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
