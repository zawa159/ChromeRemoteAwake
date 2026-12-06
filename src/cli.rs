use std::ffi::OsString;

pub const VERSION: &str = concat!("ChromeRemoteAwake ", env!("CARGO_PKG_VERSION"));
pub const OPTIONS: &str = "Usage: chrome-remote-awake [OPTION]\n\
    Run without arguments to start in the notification area.\n\n\
    Options:\n  -h, --help       Show this help and exit\n  \
    -V, --version    Show the version and exit\n      \
    --console    Start monitoring in the console";

#[derive(Debug, PartialEq, Eq)]
pub enum Startup {
    Tray,
    Console,
    Help,
    Version,
}

pub fn startup(args: impl IntoIterator<Item = OsString>) -> Result<Startup, &'static str> {
    let mut args = args.into_iter();
    let Some(option) = args.next() else {
        return Ok(Startup::Tray);
    };
    if args.next().is_some() {
        return Err("Expected at most one startup option. See --help.");
    }
    match option.to_str() {
        Some("-h" | "--help") => Ok(Startup::Help),
        Some("-V" | "--version") => Ok(Startup::Version),
        Some("--console") => Ok(Startup::Console),
        _ => Err("Unknown startup option. See --help."),
    }
}

#[cfg(any(windows, test))]
pub mod interactive {
    use std::collections::VecDeque;

    use chrome_remote_awake::state::State;

    pub const PROMPT: &str = "cra>";
    const HISTORY_LIMIT: usize = 100;
    const LOG_LIMIT: usize = 1000;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Command {
        Help,
        Status,
        Version,
        Clear,
        Hide,
        Exit,
    }

    const COMMANDS: [(&str, Command, &str); 7] = [
        ("help", Command::Help, "List available commands"),
        (
            "status",
            Command::Status,
            "Show connection and SYSTEM request status",
        ),
        ("version", Command::Version, "Show the version"),
        ("clear", Command::Clear, "Clear the display"),
        ("hide", Command::Hide, "Hide the window and keep monitoring"),
        ("exit", Command::Exit, "Exit cleanly"),
        ("quit", Command::Exit, "Alias for exit"),
    ];

    pub fn help() -> String {
        let mut lines: Vec<_> = COMMANDS
            .iter()
            .map(|(name, _, description)| format!("{name:<8} {description}"))
            .collect();
        lines.push("Up/Down: history  Tab: complete  Ctrl+L: clear  Ctrl+C: cancel".into());
        lines.join("\r\n")
    }

    pub fn completions(line: &str) -> Vec<&'static str> {
        let prefix = line.trim();
        COMMANDS
            .iter()
            .map(|(name, _, _)| *name)
            .filter(|name| name.starts_with(prefix))
            .collect()
    }

    #[derive(Default)]
    pub struct History {
        entries: VecDeque<String>,
        position: Option<usize>,
        draft: String,
    }

    impl History {
        pub fn submit(&mut self, line: &str) -> Result<Option<Command>, &'static str> {
            self.cancel();
            let line = line.trim();
            if line.is_empty() {
                return Ok(None);
            }
            if self.entries.len() == HISTORY_LIMIT {
                self.entries.pop_front();
            }
            self.entries.push_back(line.into());
            COMMANDS
                .iter()
                .find(|(name, _, _)| *name == line)
                .map(|(_, command, _)| Some(*command))
                .ok_or("Unknown command. Type help for the command list.")
        }

        pub fn previous(&mut self, line: &str) -> Option<&str> {
            if self.entries.is_empty() {
                return None;
            }
            let position = match self.position {
                Some(position) => position.saturating_sub(1),
                None => {
                    self.draft = line.into();
                    self.entries.len() - 1
                }
            };
            self.position = Some(position);
            Some(&self.entries[position])
        }

        pub fn next(&mut self) -> Option<&str> {
            let position = self.position? + 1;
            if position == self.entries.len() {
                self.position = None;
                Some(&self.draft)
            } else {
                self.position = Some(position);
                Some(&self.entries[position])
            }
        }

        pub fn cancel(&mut self) {
            self.position = None;
            self.draft.clear();
        }
    }

    pub struct Status {
        pub connection: State,
        pub system_request: bool,
    }

    impl Default for Status {
        fn default() -> Self {
            Self {
                connection: State::Unknown,
                system_request: false,
            }
        }
    }

    impl Status {
        pub fn display(&self) -> String {
            let request = if self.system_request {
                "active"
            } else {
                "inactive"
            };
            format!(
                "Connection: {:?}\r\nSYSTEM request: {request}",
                self.connection
            )
        }
    }

    #[derive(Default)]
    pub struct Transcript {
        diagnostics: VecDeque<String>,
        visible: VecDeque<String>,
    }

    impl Transcript {
        pub fn log(&mut self, line: String) {
            if self.diagnostics.len() == LOG_LIMIT {
                self.diagnostics.pop_front();
            }
            self.diagnostics.push_back(line.clone());
            self.display(line);
        }

        pub fn display(&mut self, line: String) {
            if self.visible.len() == LOG_LIMIT {
                self.visible.pop_front();
            }
            self.visible.push_back(line);
        }

        pub fn clear_display(&mut self) {
            self.visible.clear();
        }

        pub fn show_diagnostics(&mut self) {
            self.visible.clone_from(&self.diagnostics);
        }

        pub fn text(&self) -> String {
            self.visible
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("\r\n")
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn commands_trim_input_and_distinguish_case_and_options() {
            let mut history = History::default();
            for (name, command, _) in COMMANDS {
                assert_eq!(history.submit(&format!("  {name}\t")), Ok(Some(command)));
                assert!(help().contains(name));
            }
            assert_eq!(history.submit("  "), Ok(None));
            for invalid in [
                "HELP",
                "--help",
                "status now",
                "status | help",
                "clear > file",
            ] {
                assert!(history.submit(invalid).unwrap_err().contains("Type help"));
            }
        }

        #[test]
        fn history_is_bounded_and_down_restores_the_draft() {
            let mut history = History::default();
            assert_eq!(history.previous("draft"), None);
            for index in 0..105 {
                let _ = history.submit(&format!("entry {index}"));
            }
            let _ = history.submit(" ");
            assert_eq!(history.previous("draft"), Some("entry 104"));
            for _ in 0..98 {
                history.previous("");
            }
            assert_eq!(history.previous(""), Some("entry 5"));
            assert_eq!(history.previous(""), Some("entry 5"));
            for _ in 0..99 {
                history.next();
            }
            assert_eq!(history.next(), Some("draft"));
            assert_eq!(history.next(), None);
        }

        #[test]
        fn cancellation_resets_navigation_without_losing_history() {
            let mut history = History::default();
            history.submit("status").unwrap();
            history.submit("version").unwrap();
            history.previous("unfinished");
            history.previous("");
            history.cancel();
            assert_eq!(history.next(), None);
            assert_eq!(history.previous(""), Some("version"));
        }

        #[test]
        fn completion_lists_prefix_matches_case_sensitively() {
            assert_eq!(completions("  st "), ["status"]);
            assert_eq!(completions("cl"), ["clear"]);
            assert_eq!(completions(""), COMMANDS.map(|(name, _, _)| name));
            assert!(completions("H").is_empty());
            assert!(completions("help x").is_empty());
        }

        #[test]
        fn clearing_display_leaves_diagnostics_intact() {
            let mut transcript = Transcript::default();
            transcript.log("diagnostic before clear".into());
            transcript.display("command output".into());
            transcript.clear_display();
            assert!(transcript.text().is_empty());
            transcript.log("diagnostic after clear".into());
            assert_eq!(transcript.text(), "diagnostic after clear");
            transcript.show_diagnostics();
            assert_eq!(
                transcript.text(),
                "diagnostic before clear\r\ndiagnostic after clear"
            );
        }

        #[test]
        fn status_uses_the_actual_system_request_flag() {
            assert_eq!(
                Status::default().display(),
                "Connection: Unknown\r\nSYSTEM request: inactive"
            );
            assert_eq!(
                Status {
                    connection: State::Connected,
                    system_request: false
                }
                .display(),
                "Connection: Connected\r\nSYSTEM request: inactive"
            );
            assert_eq!(
                Status {
                    connection: State::Connected,
                    system_request: true
                }
                .display(),
                "Connection: Connected\r\nSYSTEM request: active"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_accepts_only_the_documented_options() {
        fn parse(args: &[&str]) -> Result<Startup, &'static str> {
            startup(args.iter().map(OsString::from))
        }
        assert_eq!(parse(&[]), Ok(Startup::Tray));
        assert_eq!(parse(&["--console"]), Ok(Startup::Console));
        for option in ["-h", "--help"] {
            assert_eq!(parse(&[option]), Ok(Startup::Help));
        }
        for option in ["-V", "--version"] {
            assert_eq!(parse(&[option]), Ok(Startup::Version));
        }
        for option in ["-v", "help", "--Console", "--unknown", ""] {
            assert!(parse(&[option]).is_err());
        }
        assert!(parse(&["--console", "--help"]).is_err());
    }
}
