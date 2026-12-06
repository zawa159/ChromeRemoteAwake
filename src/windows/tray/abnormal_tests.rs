use std::mem::size_of;

use chrome_remote_awake::power::{Change, SleepPrevention};
use chrome_remote_awake::state::{EventKind, HostEpoch, HostStatus, Record, State, Tracker};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACKNESS, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetPixel, PatBlt, SelectObject,
};
use windows_sys::Win32::UI::Shell::{NIF_TIP, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};

use super::*;

#[path = "../../../tests/support/power.rs"]
mod fake_power;

#[test]
#[ignore = "requires an interactive Windows desktop and briefly registers a test tray icon"]
fn simulated_abnormal_states_render_and_exit_cleanly() -> io::Result<()> {
    let backend = fake_power::Backend::default();
    let calls = backend.calls.clone();
    let fail_set = backend.fail_set.clone();
    let mut power = SleepPrevention::new(backend);
    let mut tracker = Tracker::default();
    tracker.observe_host(HostStatus::Running(HostEpoch {
        service_pid: 1,
        network_pid: 2,
        started_at: 100,
    }));
    let connect = |tracker: &mut Tracker, id| {
        tracker.observe_record(Record {
            id,
            created_at: 100 + id,
            process_id: Some(1),
            kind: EventKind::Authenticated,
        });
    };

    let window = TrayWindow::new()?;
    let mut icon = TrayIcon::new(window.hwnd, ICON_MESSAGE)?;
    let input = unsafe { GetDlgItem(window.hwnd, INPUT_ID) };
    let log = unsafe { GetDlgItem(window.hwnd, LOG_ID) };
    let mut shell = Shell::default();
    let (send, receive) = mpsc::channel();

    let diagnostic = Diagnostic::new(Level::Error, "simulated monitor error");
    let error_line = diagnostic.line.clone();
    send.send(Update::Log(diagnostic))
        .expect("deliver mock log");
    assert!(shell.drain(window.hwnd, &receive));
    assert_eq!(read_window(log), error_line);

    shell.report_icon_result(window.hwnd, Err(io::Error::other("simulated tray warning")));
    let rendered = read_window(log);
    let warning_line = rendered.lines().last().expect("rendered warning");
    assert_eq!(&warning_line[20..], "] [WARN] simulated tray warning");
    assert!(matches!(
        shell.key(window.hwnd, input, VK_L, true),
        KeyResult::Handled
    ));
    assert!(read_window(log).is_empty());
    shell.transcript.show_diagnostics();
    shell.render(window.hwnd);
    assert_eq!(read_window(log), rendered);

    set_input(input, "h");
    assert!(matches!(
        shell.key(window.hwnd, input, VK_TAB, false),
        KeyResult::Handled
    ));
    assert_timestamped_output(&read_window(log), &["help  hide"]);
    for (command, response) in [
        ("help", help()),
        ("version", VERSION.to_string()),
        (
            "bad",
            "Unknown command. Type help for the command list.".into(),
        ),
    ] {
        set_input(input, command);
        assert!(matches!(
            shell.key(window.hwnd, input, VK_RETURN, false),
            KeyResult::Handled
        ));
        let prompt = format!("{PROMPT} {command}");
        let expected: Vec<_> = std::iter::once(prompt.as_str())
            .chain(response.lines())
            .collect();
        assert_timestamped_output(&read_window(log), &expected);
    }
    set_input(input, "clear");
    assert!(matches!(
        shell.key(window.hwnd, input, VK_RETURN, false),
        KeyResult::Handled
    ));
    assert!(read_window(log).is_empty());
    shell.transcript.show_diagnostics();
    shell.render(window.hwnd);
    assert_eq!(read_window(log), rendered);

    let mut verify = |icon: &mut TrayIcon,
                      state,
                      system_request,
                      output: &str,
                      color|
     -> io::Result<()> {
        send.send(Update::Status(Status {
            connection: state,
            system_request,
        }))
        .expect("deliver mock status");
        assert!(shell.drain(window.hwnd, &receive));
        icon.update(IconKind::from(&shell.status))?;
        let (data, size) = icon.test_snapshot();
        let tip = String::from_utf16_lossy(data.szTip.split(|&ch| ch == 0).next().unwrap());
        assert_eq!(tip, "ChromeRemoteAwake");
        assert_ne!(data.uFlags & NIF_TIP, 0);
        assert!(contains_rendered_color(data.hIcon, size, color)?);

        set_input(input, "status");
        assert!(matches!(
            shell.key(window.hwnd, input, VK_RETURN, false),
            KeyResult::Handled
        ));
        let expected: Vec<_> = std::iter::once("cra> status")
            .chain(output.lines())
            .collect();
        assert_timestamped_output(&read_window(log), &expected);

        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: data.hWnd,
            uID: data.uID,
            ..Default::default()
        };
        let mut rect = RECT::default();
        let hr = unsafe { Shell_NotifyIconGetRect(&identifier, &mut rect) };
        assert!(
            hr >= 0 && rect.right > rect.left && rect.bottom > rect.top,
            "Explorer did not report the registered test icon: {hr:#x}"
        );
        println!(
            "{state:?}, request={system_request}, tooltip={tip}, Shell_NotifyIconGetRect={hr:#x}"
        );
        Ok(())
    };

    const GREEN: u32 = 0x4AA316;
    const YELLOW: u32 = 0x08B3EA;

    connect(&mut tracker, 1);
    assert_eq!(power.update(tracker.state())?, Change::Enabled);
    verify(
        &mut icon,
        tracker.state(),
        power.is_active(),
        "Connection: Connected\r\nSYSTEM request: active",
        GREEN,
    )?;

    tracker.lose_history();
    assert_eq!(tracker.state(), State::Unknown);
    assert_eq!(power.update(tracker.state())?, Change::Disabled);
    assert_eq!(&*calls.borrow(), &["create", "set", "clear", "close"]);
    verify(
        &mut icon,
        tracker.state(),
        power.is_active(),
        "Connection: Unknown\r\nSYSTEM request: inactive",
        YELLOW,
    )?;

    fail_set.set(true);
    connect(&mut tracker, 2);
    assert_eq!(tracker.state(), State::Connected);
    assert_eq!(
        power.update(tracker.state()).unwrap_err().to_string(),
        "set failed"
    );
    assert_eq!(&calls.borrow()[4..], &["create", "set", "close"]);
    verify(
        &mut icon,
        tracker.state(),
        power.is_active(),
        "Connection: Connected\r\nSYSTEM request: inactive",
        YELLOW,
    )?;

    quit_window(
        &window,
        &mut icon,
        &send,
        &receive,
        Status {
            connection: tracker.state(),
            system_request: power.is_active(),
        },
    )?;
    assert_eq!(power.update(State::Unknown)?, Change::Unchanged);

    tracker.lose_history();
    assert_eq!(power.update(tracker.state())?, Change::Unchanged);
    fail_set.set(false);
    connect(&mut tracker, 3);
    assert_eq!(power.update(tracker.state())?, Change::Enabled);
    verify(
        &mut icon,
        tracker.state(),
        power.is_active(),
        "Connection: Connected\r\nSYSTEM request: active",
        GREEN,
    )?;

    tracker.lose_history();
    assert_eq!(power.update(tracker.state())?, Change::Disabled);
    verify(
        &mut icon,
        tracker.state(),
        power.is_active(),
        "Connection: Unknown\r\nSYSTEM request: inactive",
        YELLOW,
    )?;
    quit_window(
        &window,
        &mut icon,
        &send,
        &receive,
        Status {
            connection: tracker.state(),
            system_request: power.is_active(),
        },
    )?;
    assert_eq!(power.update(State::Unknown)?, Change::Unchanged);
    assert_eq!(
        &*calls.borrow(),
        &[
            "create", "set", "clear", "close", "create", "set", "close", "create", "set", "clear",
            "close"
        ]
    );
    Ok(())
}

fn quit_window(
    window: &TrayWindow,
    icon: &mut TrayIcon,
    send: &mpsc::Sender<Update>,
    receive: &Receiver<Update>,
    status: Status,
) -> io::Result<()> {
    send.send(Update::Status(status))
        .expect("deliver final mock status");
    let input = unsafe { GetDlgItem(window.hwnd, INPUT_ID) };
    set_input(input, "quit");
    check(unsafe { PostMessageW(input, WM_KEYDOWN, VK_RETURN.into(), 1) })?;
    window.messages(receive, icon)?;
    assert!(
        input_text(input).is_empty(),
        "quit was handled by the window loop"
    );
    Ok(())
}

fn assert_timestamped_output(text: &str, expected: &[&str]) {
    let lines: Vec<_> = text.lines().collect();
    let lines = &lines[lines.len() - expected.len()..];
    let (time, _) = lines[0].split_once("] ").expect("timestamped command");
    assert_eq!(time.len(), 20);
    assert!(time.starts_with('['));
    for (line, expected) in lines.iter().zip(expected) {
        assert_eq!(line.split_once("] "), Some((time, *expected)));
    }
}

fn read_window(hwnd: HWND) -> String {
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
        let length = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) as usize;
        String::from_utf16_lossy(&text[..length])
    }
}

fn contains_rendered_color(
    icon: HICON,
    (width, height): (i32, i32),
    color: u32,
) -> io::Result<bool> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // Draw the same HICON sent to Explorer into an offscreen DIB.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut pixels = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        if bitmap.is_null() {
            let error = io::Error::last_os_error();
            DeleteDC(dc);
            return Err(error);
        }
        let previous = SelectObject(dc, bitmap);
        let result = (|| {
            if previous.is_null() || previous as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            check(PatBlt(dc, 0, 0, width, height, BLACKNESS))?;
            check(DrawIconEx(
                dc,
                0,
                0,
                icon,
                width,
                height,
                0,
                null_mut(),
                DI_NORMAL,
            ))?;
            Ok((0..height).any(|y| (0..width).any(|x| GetPixel(dc, x, y) == color)))
        })();
        if !previous.is_null() && previous as isize != -1 {
            SelectObject(dc, previous);
        }
        DeleteObject(bitmap);
        DeleteDC(dc);
        result
    }
}
