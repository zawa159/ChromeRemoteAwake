#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use std::slice;

use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW, LoadResource, LockResource,
    SizeofResource,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{RT_GROUP_ICON, RT_ICON};
use windows_sys::core::w;

struct Resources(HMODULE);

impl Resources {
    fn executable() -> Self {
        let path: Vec<_> = OsStr::new(env!("CARGO_BIN_EXE_chrome-remote-awake"))
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: the executable path is NUL terminated and stays alive for the call.
        let module = unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_AS_DATAFILE) };
        assert!(!module.is_null(), "open executable resources");
        Self(module)
    }

    fn get(&self, kind: *const u16, name: *const u16) -> &[u8] {
        // SAFETY: the resource memory is valid until the data-file module is released.
        unsafe {
            let resource = FindResourceW(self.0, name, kind);
            assert!(!resource.is_null(), "resource missing");
            let size = SizeofResource(self.0, resource);
            let loaded = LoadResource(self.0, resource);
            assert!(!loaded.is_null(), "load resource");
            let bytes = LockResource(loaded);
            assert!(!bytes.is_null(), "read resource");
            slice::from_raw_parts(bytes.cast(), size as usize)
        }
    }
}

impl Drop for Resources {
    fn drop(&mut self) {
        // SAFETY: this value owns a data-file module reference.
        unsafe { FreeLibrary(self.0) };
    }
}

fn id(value: u16) -> *const u16 {
    value as usize as *const u16
}

#[test]
fn executable_contains_all_tray_icon_sizes_and_the_upstream_license() {
    let exe = Resources::executable();
    let expected_sizes = [16, 20, 24, 32, 48, 64, 0]; // ICO encodes 256 as 0.
    for group in [101, 102, 103] {
        let resource = exe.get(RT_GROUP_ICON, id(group));
        assert_eq!(&resource[..6], &[0, 0, 1, 0, 7, 0]);
        assert_eq!(resource.len(), 6 + 14 * expected_sizes.len());
        for (entry, size) in resource[6..].as_chunks::<14>().0.iter().zip(expected_sizes) {
            assert_eq!(&entry[..2], &[size, size]);
            let image_id = u16::from_le_bytes([entry[12], entry[13]]);
            let image = exe.get(RT_ICON, id(image_id));
            assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert_eq!(image[25], 6, "PNG must preserve RGBA transparency");
        }
    }
    assert_eq!(
        exe.get(id(10), w!("LUCIDE_LICENSE")), // RT_RCDATA
        include_bytes!("../assets/icons/LICENSE.txt")
    );
}
