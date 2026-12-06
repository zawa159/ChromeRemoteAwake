use std::io;
use std::mem::size_of;
use std::ptr::null;

use chrome_remote_awake::state::{EventKind, LogBoundary, Record};
use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_TIMEOUT};
use windows_sys::Win32::System::EventLog::{
    EVT_HANDLE, EVT_VARIANT, EvtClose, EvtCreateRenderContext, EvtNext, EvtQuery,
    EvtQueryChannelPath, EvtQueryForwardDirection, EvtRender, EvtRenderContextValues,
    EvtRenderEventValues, EvtSubscribe, EvtSubscribeStartAtOldestRecord, EvtSubscribeStrict,
    EvtVarTypeFileTime, EvtVarTypeHexInt32 as TYPE_HEX32, EvtVarTypeNull as TYPE_NULL,
    EvtVarTypeUInt16, EvtVarTypeUInt32 as TYPE_U32, EvtVarTypeUInt64,
};
use windows_sys::Win32::System::Threading::ResetEvent;
use windows_sys::core::w;

use super::{KernelHandle, check, invalid_data};

struct EventHandle(EVT_HANDLE);

impl EventHandle {
    fn new(raw: EVT_HANDLE) -> io::Result<Self> {
        if raw == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: this owns the handle returned by a Windows Event Log API.
        unsafe { EvtClose(self.0) };
    }
}

fn next_event(result: &EventHandle, timeout_ms: u32) -> io::Result<Option<EventHandle>> {
    let mut raw = 0;
    let mut count = 0;
    // SAFETY: result is open and the output buffer holds exactly one event handle.
    if unsafe { EvtNext(result.0, 1, &mut raw, timeout_ms, 0, &mut count) } == 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_NO_MORE_ITEMS | ERROR_TIMEOUT) => Ok(None),
            _ => Err(error),
        };
    }
    EventHandle::new(raw).map(Some)
}

pub struct ApplicationLog {
    context: EventHandle,
}

impl ApplicationLog {
    pub fn open() -> io::Result<Self> {
        let paths = [
            w!("Event/System/EventRecordID"),
            w!("Event/System/TimeCreated/@SystemTime"),
            w!("Event/System/EventID"),
            w!("Event/System/Execution/@ProcessID"),
        ];
        // SAFETY: the array contains valid, static, null-terminated XPath expressions.
        let raw = unsafe {
            EvtCreateRenderContext(paths.len() as u32, paths.as_ptr(), EvtRenderContextValues)
        };
        Ok(Self {
            context: EventHandle::new(raw)?,
        })
    }

    pub fn oldest(&self) -> io::Result<Option<LogBoundary>> {
        // SAFETY: query the local Application channel in chronological order.
        let query = EventHandle::new(unsafe {
            EvtQuery(
                0,
                w!("Application"),
                w!("*"),
                EvtQueryChannelPath | EvtQueryForwardDirection,
            )
        })?;
        next_event(&query, 1000)?
            .map(|event| self.boundary(&event))
            .transpose()
    }

    fn system_values(&self, event: &EventHandle) -> io::Result<[EVT_VARIANT; 4]> {
        // These four selected fields are scalar values; the buffer holds one variant per field.
        let mut values = [EVT_VARIANT::default(); 4];
        let mut used = 0;
        let mut count = 0;
        // SAFETY: the context and event are live, and the aligned buffer is sized in bytes.
        check(unsafe {
            EvtRender(
                self.context.0,
                event.0,
                EvtRenderEventValues,
                size_of::<[EVT_VARIANT; 4]>() as u32,
                values.as_mut_ptr().cast(),
                &mut used,
                &mut count,
            )
        })?;
        if count != 4 {
            return Err(invalid_data("unexpected event metadata field count"));
        }
        Ok(values)
    }

    fn boundary(&self, event: &EventHandle) -> io::Result<LogBoundary> {
        boundary_from(&self.system_values(event)?)
    }

    fn record(&self, event: &EventHandle) -> io::Result<Record> {
        let values = self.system_values(event)?;
        let boundary = boundary_from(&values)?;
        if values[2].Type != EvtVarTypeUInt16 as u32 {
            return Err(invalid_data("unexpected EventID type"));
        }
        // SAFETY: EvtRender tagged this scalar as UInt16.
        let kind = match unsafe { values[2].Anonymous.UInt16Val } {
            1 => EventKind::Authenticated,
            2 => EventKind::Disconnected,
            _ => return Err(invalid_data("unexpected chromoting EventID")),
        };
        let process_id = match values[3].Type as i32 {
            TYPE_U32 | TYPE_HEX32 => {
                // SAFETY: both tags store an unsigned 32-bit scalar.
                match unsafe { values[3].Anonymous.UInt32Val } {
                    0 => None,
                    pid => Some(pid),
                }
            }
            TYPE_NULL => None,
            _ => return Err(invalid_data("unexpected event process ID type")),
        };
        Ok(Record {
            id: boundary.id,
            created_at: boundary.created_at,
            process_id,
            kind,
        })
    }
}

fn boundary_from(values: &[EVT_VARIANT; 4]) -> io::Result<LogBoundary> {
    if values[0].Type != EvtVarTypeUInt64 as u32 || values[1].Type != EvtVarTypeFileTime as u32 {
        return Err(invalid_data("unexpected event record number or time type"));
    }
    // SAFETY: both fields are scalars and their tags were checked above.
    Ok(unsafe {
        LogBoundary {
            id: values[0].Anonymous.UInt64Val,
            created_at: values[1].Anonymous.FileTimeVal,
        }
    })
}

pub struct Subscription {
    // Close the subscription before the signal it refers to.
    handle: EventHandle,
    pub signal: KernelHandle,
}

impl Subscription {
    pub fn open() -> io::Result<Self> {
        let signal = KernelHandle::event()?;
        // SAFETY: the callback is null for pull subscriptions and signal outlives the subscription.
        let handle = EventHandle::new(unsafe {
            EvtSubscribe(
                0,
                signal.raw(),
                w!("Application"),
                w!("*[System[Provider[@Name='chromoting'] and (EventID=1 or EventID=2)]]"),
                0,
                null(),
                None,
                EvtSubscribeStartAtOldestRecord | EvtSubscribeStrict,
            )
        })?;
        Ok(Self { handle, signal })
    }

    pub fn reset_signal(&self) -> io::Result<()> {
        // Reset before draining. A notification arriving while draining remains signaled.
        // SAFETY: signal is an open manual-reset event handle.
        check(unsafe { ResetEvent(self.signal.raw()) })
    }

    pub fn next(&self, log: &ApplicationLog) -> io::Result<Option<Record>> {
        next_event(&self.handle, 0)?
            .map(|event| log.record(&event))
            .transpose()
    }
}
