use std::io;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, GetStockObject, SYSTEM_FIXED_FONT};
use windows_sys::Win32::System::Console::FreeConsole;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::SetEvent;
use windows_sys::Win32::UI::Controls::{EM_SCROLLCARET, EM_SETLIMITTEXT, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_C, VK_CONTROL, VK_DOWN, VK_L, VK_RETURN, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETFOCUS, NIM_SETVERSION,
    NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use crate::cli::VERSION;
use crate::cli::interactive::{Command, History, PROMPT, Status, Transcript, completions, help};

use super::{KernelHandle, Update, check, monitor};

const ICON_MESSAGE: u32 = WM_APP + 1;
const MONITOR_MESSAGE: u32 = WM_APP + 2;
const TRAY_ACTION: u32 = WM_APP + 3;
const RESTORE_ICON: u32 = WM_APP + 4;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const LOG_ID: i32 = 1;
const PROMPT_ID: i32 = 2;
const INPUT_ID: i32 = 3;
const OPEN: u32 = 1;
const DIAGNOSTICS: u32 = 2;
const EXIT: u32 = 3;
const INPUT_LIMIT: usize = 1024;

pub fn run() -> io::Result<()> {
    // The console subsystem keeps argument output and Ctrl+C behavior native.
    // Detach the tray instance before it starts monitoring.
    check(unsafe { FreeConsole() })?;
    let window = TrayWindow::new()?;
    let stop = KernelHandle::event()?;
    let (sender, receiver) = mpsc::channel();
    let hwnd = window.hwnd as usize;
    thread::scope(|scope| {
        let stop = &stop;
        let worker = thread::Builder::new()
            .name("cra-monitor".into())
            .spawn_scoped(scope, move || {
                let result = std::panic::catch_unwind(|| {
                    monitor(stop, |update| {
                        if sender.send(update).is_ok() {
                            // The window is kept alive until the scoped worker is joined.
                            unsafe { PostMessageW(hwnd as HWND, MONITOR_MESSAGE, 0, 0) };
                        }
                    })
                });
                drop(sender);
                unsafe { PostMessageW(hwnd as HWND, MONITOR_MESSAGE, 0, 0) };
                result.map_err(|_| io::Error::other("Monitor thread panicked."))?
            })?;

        let ui_result = window.messages(&receiver);
        let stop_result = check(unsafe { SetEvent(stop.raw()) });
        let monitor_result = worker
            .join()
            .map_err(|_| io::Error::other("Monitor thread panicked."))?;
        ui_result.and(stop_result).and(monitor_result)
    })
}

struct TrayWindow {
    hwnd: HWND,
    icon: NOTIFYICONDATAW,
}

impl TrayWindow {
    fn new() -> io::Result<Self> {
        // All UI handles below belong to the calling GUI thread.
        unsafe {
            let instance = GetModuleHandleW(null());
            if instance.is_null() {
                return Err(io::Error::last_os_error());
            }
            let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
            if taskbar_created == 0 {
                return Err(io::Error::last_os_error());
            }
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as _,
                lpszClassName: w!("ChromeRemoteAwake.Tray"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                w!("ChromeRemoteAwake"),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                720,
                440,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, taskbar_created as isize);
            let mut window = Self {
                hwnd,
                icon: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
                    uCallbackMessage: ICON_MESSAGE,
                    hIcon: class.hIcon,
                    ..Default::default()
                },
            };
            for (slot, value) in window
                .icon
                .szTip
                .iter_mut()
                .zip("ChromeRemoteAwake".encode_utf16())
            {
                *slot = value;
            }
            let log = window.control(
                w!("EDIT"),
                w!(""),
                LOG_ID,
                WS_EX_CLIENTEDGE,
                WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32,
            )?;
            let prompt = wide(PROMPT);
            window.control(w!("STATIC"), prompt.as_ptr(), PROMPT_ID, 0, 0)?;
            let input = window.control(
                w!("EDIT"),
                w!(""),
                INPUT_ID,
                WS_EX_CLIENTEDGE,
                ES_AUTOHSCROLL as u32,
            )?;
            SendMessageW(log, EM_SETLIMITTEXT, 2_000_000, 0);
            SendMessageW(input, EM_SETLIMITTEXT, INPUT_LIMIT, 0);
            layout(hwnd);
            window.add_icon()?;
            Ok(window)
        }
    }

    unsafe fn control(
        &self,
        class: *const u16,
        text: *const u16,
        id: i32,
        ex_style: u32,
        style: u32,
    ) -> io::Result<HWND> {
        unsafe {
            let control = CreateWindowExW(
                ex_style,
                class,
                text,
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                self.hwnd,
                id as usize as HMENU,
                null_mut(),
                null(),
            );
            if control.is_null() {
                return Err(io::Error::last_os_error());
            }
            SendMessageW(
                control,
                WM_SETFONT,
                GetStockObject(SYSTEM_FIXED_FONT) as WPARAM,
                1,
            );
            Ok(control)
        }
    }

    fn add_icon(&self) -> io::Result<()> {
        if unsafe { Shell_NotifyIconW(NIM_ADD, &self.icon) } == 0 {
            return Err(io::Error::other(
                "Could not add the notification area icon.",
            ));
        }
        let mut data = self.icon;
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        if unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) } == 0 {
            return Err(io::Error::other(
                "Could not set the notification area icon version.",
            ));
        }
        Ok(())
    }

    fn show(&self, input: HWND) {
        unsafe {
            ShowWindow(self.hwnd, SW_RESTORE);
            SetForegroundWindow(self.hwnd);
            SetFocus(input);
        }
    }

    fn menu(&self, anchor: WPARAM, input: HWND, shell: &mut Shell) -> io::Result<()> {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return Err(io::Error::last_os_error());
            }
            let result: io::Result<u32> = (|| {
                check(AppendMenuW(menu, MF_STRING, OPEN as usize, w!("Open log")))?;
                check(AppendMenuW(
                    menu,
                    MF_STRING,
                    DIAGNOSTICS as usize,
                    w!("Show retained diagnostics"),
                ))?;
                check(AppendMenuW(menu, MF_SEPARATOR, 0, null()))?;
                check(AppendMenuW(menu, MF_STRING, EXIT as usize, w!("Exit")))?;
                let mut point = POINT {
                    x: anchor as i16 as i32,
                    y: (anchor >> 16) as i16 as i32,
                };
                if point.x == -1 && point.y == -1 {
                    check(GetCursorPos(&mut point))?;
                }
                SetForegroundWindow(self.hwnd);
                let choice = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON,
                    point.x,
                    point.y,
                    0,
                    self.hwnd,
                    null(),
                ) as u32;
                PostMessageW(self.hwnd, WM_NULL, 0, 0);
                Shell_NotifyIconW(NIM_SETFOCUS, &self.icon);
                Ok(choice)
            })();
            DestroyMenu(menu);
            match result? {
                OPEN => self.show(input),
                DIAGNOSTICS => {
                    shell.transcript.show_diagnostics();
                    shell.render(self.hwnd);
                    self.show(input);
                }
                EXIT => PostQuitMessage(0),
                _ => {}
            }
        }
        Ok(())
    }

    fn messages(&self, receiver: &Receiver<Update>) -> io::Result<()> {
        let mut shell = Shell::default();
        let input = unsafe { GetDlgItem(self.hwnd, INPUT_ID) };
        let mut message = MSG::default();
        loop {
            if !shell.drain(self.hwnd, receiver) {
                return Ok(());
            }
            match unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Ok(()),
                _ => {}
            }
            if message.message == RESTORE_ICON {
                // Explorer may recreate the notification area during monitoring.
                // If it is not ready, keep the log and the exit control reachable.
                if let Err(error) = self.add_icon() {
                    shell.transcript.log(format!("[WARN] {error}"));
                    shell.render(self.hwnd);
                    self.show(input);
                }
            } else if message.message == TRAY_ACTION {
                match message.lParam as u16 as u32 {
                    NIN_SELECT | NIN_KEYSELECT => self.show(input),
                    WM_CONTEXTMENU => self.menu(message.wParam, input, &mut shell)?,
                    _ => {}
                }
            } else if message.message == WM_KEYDOWN {
                let key = message.wParam as u16;
                let control = unsafe { GetKeyState(VK_CONTROL.into()) } < 0;
                let log = unsafe { GetDlgItem(self.hwnd, LOG_ID) };
                if message.hwnd != input
                    && !(message.hwnd == log && control && matches!(key, VK_C | VK_L))
                {
                    dispatch(&message);
                    continue;
                }
                match shell.key(self.hwnd, input, key, control) {
                    KeyResult::Exit => return Ok(()),
                    KeyResult::Handled => continue,
                    KeyResult::Default => dispatch(&message),
                }
            } else {
                dispatch(&message);
            }
        }
    }
}

impl Drop for TrayWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.icon.hWnd.is_null() {
                Shell_NotifyIconW(NIM_DELETE, &self.icon);
            }
            DestroyWindow(self.hwnd);
        }
    }
}

fn dispatch(message: &MSG) {
    unsafe {
        TranslateMessage(message);
        DispatchMessageW(message);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_SIZE => {
                layout(hwnd);
                0
            }
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            ICON_MESSAGE => {
                PostMessageW(hwnd, TRAY_ACTION, wparam, lparam);
                0
            }
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION if wparam != 0 => {
                PostQuitMessage(0);
                0
            }
            _ if message != 0 && message == GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32 => {
                PostMessageW(hwnd, RESTORE_ICON, 0, 0);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

unsafe fn layout(hwnd: HWND) {
    let mut client = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut client);
        let width = (client.right - 16).max(0);
        let log_height = (client.bottom - 48).max(0);
        for (id, x, y, width, height) in [
            (LOG_ID, 8, 8, width, log_height),
            (PROMPT_ID, 8, log_height + 16, 40, 24),
            (INPUT_ID, 48, log_height + 16, (width - 40).max(0), 24),
        ] {
            let control = GetDlgItem(hwnd, id);
            if !control.is_null() {
                MoveWindow(control, x, y, width, height, 1);
            }
        }
    }
}

#[derive(Default)]
struct Shell {
    status: Status,
    transcript: Transcript,
    history: History,
}

enum KeyResult {
    Default,
    Handled,
    Exit,
}

impl Shell {
    fn drain(&mut self, hwnd: HWND, receiver: &Receiver<Update>) -> bool {
        let mut changed = false;
        loop {
            match receiver.try_recv() {
                Ok(Update::Log(level, message)) => {
                    self.transcript.log(format!("[{level}] {message}"));
                    changed = true;
                }
                Ok(Update::Status(status)) => self.status = status,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        if changed {
            self.render(hwnd);
        }
        true
    }

    fn render(&self, hwnd: HWND) {
        let text = wide(&self.transcript.text());
        unsafe {
            let log = GetDlgItem(hwnd, LOG_ID);
            SetWindowTextW(log, text.as_ptr());
            let end = text.len() - 1;
            SendMessageW(log, EM_SETSEL, end, end as LPARAM);
            SendMessageW(log, EM_SCROLLCARET, 0, 0);
        }
    }

    fn key(&mut self, hwnd: HWND, input: HWND, key: u16, control: bool) -> KeyResult {
        match (control, key) {
            (true, VK_C) => {
                self.history.cancel();
                set_input(input, "");
            }
            (true, VK_L) => {
                self.transcript.clear_display();
                self.render(hwnd);
            }
            (false, VK_UP) => {
                if let Some(line) = self.history.previous(&input_text(input)) {
                    set_input(input, line);
                }
            }
            (false, VK_DOWN) => {
                if let Some(line) = self.history.next() {
                    set_input(input, line);
                }
            }
            (false, VK_TAB) => {
                let matches = completions(&input_text(input));
                match matches.as_slice() {
                    [name] => set_input(input, name),
                    [] => {}
                    _ => {
                        self.transcript.display(matches.join("  "));
                        self.render(hwnd);
                    }
                }
            }
            (false, VK_RETURN) => return self.submit(hwnd, input),
            _ => return KeyResult::Default,
        }
        KeyResult::Handled
    }

    fn submit(&mut self, hwnd: HWND, input: HWND) -> KeyResult {
        let line = input_text(input);
        set_input(input, "");
        let command = self.history.submit(&line);
        if command == Ok(None) {
            return KeyResult::Handled;
        }
        self.transcript.display(format!("{PROMPT} {}", line.trim()));
        match command {
            Ok(Some(Command::Help)) => self.transcript.display(help()),
            Ok(Some(Command::Status)) => self.transcript.display(self.status.display()),
            Ok(Some(Command::Version)) => self.transcript.display(VERSION.into()),
            Ok(Some(Command::Clear)) => self.transcript.clear_display(),
            Ok(Some(Command::Hide)) => {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
            Ok(Some(Command::Exit)) => return KeyResult::Exit,
            Err(message) => self.transcript.display(message.into()),
            Ok(None) => unreachable!("empty input was handled earlier"),
        }
        self.render(hwnd);
        KeyResult::Handled
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn input_text(input: HWND) -> String {
    let mut text = [0; INPUT_LIMIT + 1];
    let count = unsafe { GetWindowTextW(input, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..count as usize])
}

fn set_input(input: HWND, line: &str) {
    let text = wide(line);
    let end = text.len() - 1;
    unsafe {
        SetWindowTextW(input, text.as_ptr());
        SendMessageW(input, EM_SETSEL, end, end as LPARAM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_control_keys_clear_the_view_or_cancel_only_the_input() -> io::Result<()> {
        // Hidden controls exercise the key handlers without starting monitoring or
        // adding an icon to the user's notification area.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!(""),
                WS_OVERLAPPED,
                0,
                0,
                320,
                160,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let window = TrayWindow {
            hwnd,
            icon: NOTIFYICONDATAW::default(),
        };
        let log = unsafe { window.control(w!("EDIT"), w!(""), LOG_ID, 0, ES_MULTILINE as u32)? };
        let input = unsafe { window.control(w!("EDIT"), w!(""), INPUT_ID, 0, 0)? };
        let mut shell = Shell::default();
        shell.transcript.log("retained diagnostic".into());
        shell.render(hwnd);
        shell.history.submit("status").unwrap();
        set_input(input, "unfinished");

        assert!(matches!(
            shell.key(hwnd, input, VK_L, true),
            KeyResult::Handled
        ));
        assert_eq!(unsafe { GetWindowTextLengthW(log) }, 0);
        assert_eq!(input_text(input), "unfinished");
        shell.transcript.show_diagnostics();
        assert_eq!(shell.transcript.text(), "retained diagnostic");

        assert!(matches!(
            shell.key(hwnd, input, VK_C, true),
            KeyResult::Handled
        ));
        assert!(input_text(input).is_empty());
        assert!(matches!(
            shell.key(hwnd, input, VK_UP, false),
            KeyResult::Handled
        ));
        assert_eq!(input_text(input), "status");
        Ok(())
    }
}
