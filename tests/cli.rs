use std::process::{Command, Output};

fn run(option: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_chrome-remote-awake"))
        .arg(option)
        .output()
        .expect("run chrome-remote-awake")
}

#[test]
fn help_and_version_exit_with_only_the_requested_output() {
    for option in ["-h", "--help"] {
        let output = run(option);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.starts_with("Usage: chrome-remote-awake [OPTION]"));
        assert!(stdout.contains("--console"));
        assert!(!stdout.contains("[INFO]"));
    }

    for option in ["-V", "--version"] {
        let output = run(option);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            stdout.trim_end(),
            concat!("ChromeRemoteAwake ", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn invalid_startup_option_reports_help_and_exits() {
    let output = run("help");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("See --help."));

    #[cfg(windows)]
    {
        let (timestamp, _) = stderr.split_once("] [ERROR] ").expect("timestamped error");
        assert_eq!(timestamp.len(), 20);
        for (index, byte) in timestamp.bytes().enumerate() {
            match index {
                0 => assert_eq!(byte, b'['),
                5 | 8 => assert_eq!(byte, b'-'),
                11 => assert_eq!(byte, b' '),
                14 | 17 => assert_eq!(byte, b':'),
                _ => assert!(byte.is_ascii_digit()),
            }
        }
    }
}
