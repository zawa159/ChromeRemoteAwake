use std::io;

use chrome_remote_awake::power::PowerRequests;
use windows_sys::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
};
use windows_sys::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows_sys::core::w;

use super::{KernelHandle, check};

pub struct WindowsPowerRequests;

impl PowerRequests for WindowsPowerRequests {
    type Request = KernelHandle;

    fn acquire_system_request(&mut self) -> io::Result<KernelHandle> {
        // Zero is POWER_REQUEST_CONTEXT_VERSION in the Windows SDK.
        let context = REASON_CONTEXT {
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: w!(
                    "ChromeRemoteAwake: Chrome Remote Desktop connection active"
                )
                .cast_mut(),
            },
        };
        // SAFETY: the structure and static UTF-16 reason are valid for the call.
        let request = KernelHandle::new(unsafe { PowerCreateRequest(&context) })
            .map_err(|error| api_error("PowerCreateRequest", error))?;
        // SAFETY: this is a live, uniquely owned request object.
        let result = check(unsafe { PowerSetRequest(request.raw(), PowerRequestSystemRequired) })
            .map_err(|error| api_error("PowerSetRequest", error));
        match result {
            Ok(()) => Ok(request),
            Err(error) => match close(request) {
                Ok(()) => Err(error),
                Err(close_error) => Err(io::Error::other(format!("{error} / {close_error}"))),
            },
        }
    }

    fn release_system_request(&mut self, request: KernelHandle) -> io::Result<()> {
        // SAFETY: the caller transfers a live request with exactly one successful registration.
        let cleared =
            check(unsafe { PowerClearRequest(request.raw(), PowerRequestSystemRequired) })
                .map_err(|error| api_error("PowerClearRequest", error));
        let closed = close(request);
        match (cleared, closed) {
            (Err(clear_error), Err(close_error)) => {
                Err(io::Error::other(format!("{clear_error} / {close_error}")))
            }
            (cleared, closed) => cleared.and(closed),
        }
    }
}

fn close(request: KernelHandle) -> io::Result<()> {
    request
        .close()
        .map_err(|error| api_error("CloseHandle", error))
}

fn api_error(api: &str, error: io::Error) -> io::Error {
    io::Error::other(format!("{api}: {error}"))
}
