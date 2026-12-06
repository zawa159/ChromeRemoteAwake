use std::io;
use std::mem::size_of;
use std::ptr::null;

use chrome_remote_awake::state::State;
use windows_sys::Win32::Foundation::{HINSTANCE, HWND};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS,
    NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, FindWindowW, HICON, IMAGE_ICON, LoadIconW, LoadImageW, SM_CXSMICON, SM_CYSMICON,
};
use windows_sys::core::w;

use crate::cli::interactive::Status;

// These IDs match assets/icons.rc. Windows uses the first group as the EXE icon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IconKind {
    Connected = 101,
    Idle = 102,
    Unknown = 103,
}

impl IconKind {
    fn resource(self) -> *const u16 {
        // A resource ID uses the Win32 MAKEINTRESOURCE representation.
        self as usize as *const u16
    }
}

impl From<&Status> for IconKind {
    fn from(status: &Status) -> Self {
        match status.connection {
            State::Connected if status.system_request => Self::Connected,
            State::Idle if !status.system_request => Self::Idle,
            _ => Self::Unknown,
        }
    }
}

pub(super) fn application_icon(module: HINSTANCE) -> HICON {
    // SAFETY: the caller supplies this process's module. LoadIconW returns a shared icon.
    unsafe { LoadIconW(module, IconKind::Connected.resource()) }
}

pub(super) struct TrayIcon {
    module: HINSTANCE,
    data: NOTIFYICONDATAW,
    image: Icon,
    registered: bool,
}

impl TrayIcon {
    pub(super) fn new(hwnd: HWND, callback: u32) -> io::Result<Self> {
        // SAFETY: a null name selects the calling process's executable module.
        let module = unsafe { GetModuleHandleW(null()) };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        let image = Icon::load(module, IconKind::Unknown, taskbar_icon_size())?;
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: callback,
            hIcon: image.handle,
            ..Default::default()
        };
        for (slot, value) in data
            .szTip
            .iter_mut()
            .zip("ChromeRemoteAwake".encode_utf16())
        {
            *slot = value;
        }
        let mut tray = Self {
            module,
            data,
            image,
            registered: false,
        };
        tray.register()?;
        Ok(tray)
    }

    pub(super) fn restore(&mut self, kind: IconKind) -> io::Result<()> {
        // Explorer discarded its icon when it recreated the taskbar.
        self.registered = false;
        if let Some(image) = self.replacement(kind)? {
            self.data.hIcon = image.handle;
            self.image = image;
        }
        self.register()
    }

    pub(super) fn update(&mut self, kind: IconKind) -> io::Result<()> {
        if !self.registered {
            return self.restore(kind);
        }
        let Some(image) = self.replacement(kind)? else {
            return Ok(());
        };
        let data = NOTIFYICONDATAW {
            uFlags: NIF_ICON,
            hIcon: image.handle,
            ..self.data
        };
        // Keep the current icon alive until Explorer accepts the replacement.
        notify(
            NIM_MODIFY,
            &data,
            "Could not update the notification area icon.",
        )?;
        self.data.hIcon = image.handle;
        self.image = image;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn test_snapshot(&self) -> (NOTIFYICONDATAW, (i32, i32)) {
        (self.data, self.image.size)
    }

    pub(super) fn return_focus(&self) {
        // SAFETY: the icon is identified by the window and ID in data.
        unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &self.data) };
    }

    fn register(&mut self) -> io::Result<()> {
        notify(
            NIM_ADD,
            &self.data,
            "Could not add the notification area icon.",
        )?;
        self.registered = true;
        let mut data = self.data;
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        notify(
            NIM_SETVERSION,
            &data,
            "Could not set the notification area icon version.",
        )
    }

    fn replacement(&self, kind: IconKind) -> io::Result<Option<Icon>> {
        let size = taskbar_icon_size();
        if self.image.kind == kind && self.image.size == size {
            return Ok(None);
        }
        Icon::load(self.module, kind, size).map(Some)
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.registered {
            // SAFETY: unregister before the owned icon and its window are destroyed.
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data) };
        }
    }
}

fn notify(action: u32, data: &NOTIFYICONDATAW, message: &'static str) -> io::Result<()> {
    // SAFETY: the structure is initialized and its window and icon remain live for the call.
    if unsafe { Shell_NotifyIconW(action, data) } == 0 {
        Err(io::Error::other(message))
    } else {
        Ok(())
    }
}

struct Icon {
    handle: HICON,
    kind: IconKind,
    size: (i32, i32),
}

impl Icon {
    fn load(module: HINSTANCE, kind: IconKind, size: (i32, i32)) -> io::Result<Self> {
        // SAFETY: the icon ID belongs to this module. Without LR_SHARED the handle is owned.
        let handle = unsafe { LoadImageW(module, kind.resource(), IMAGE_ICON, size.0, size.1, 0) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { handle, kind, size })
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: LoadImageW returned a private HICON and this is its only owner.
        unsafe { DestroyIcon(self.handle) };
    }
}

fn taskbar_icon_size() -> (i32, i32) {
    // SAFETY: failing to locate Explorer or its window only requests the system DPI fallback.
    unsafe {
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), null());
        let dpi = if taskbar.is_null() {
            0
        } else {
            GetDpiForWindow(taskbar)
        };
        let dpi = if dpi == 0 { GetDpiForSystem() } else { dpi };
        (
            GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16),
            GetSystemMetricsForDpi(SM_CYSMICON, dpi).max(16),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_indicates_actual_system_request_success() {
        let cases = [
            (State::Connected, true, IconKind::Connected),
            (State::Connected, false, IconKind::Unknown),
            (State::Idle, false, IconKind::Idle),
            (State::Idle, true, IconKind::Unknown),
            (State::Unknown, false, IconKind::Unknown),
            (State::Unavailable, false, IconKind::Unknown),
            (State::Stopped, false, IconKind::Unknown),
        ];
        for (connection, system_request, expected) in cases {
            assert_eq!(
                IconKind::from(&Status {
                    connection,
                    system_request
                }),
                expected
            );
        }
    }
}
