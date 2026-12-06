mod event_log;
mod host;
mod power;
mod tray;
mod tray_icon;

use std::fmt::Display;
use std::io;
use std::ptr::null;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::cli::interactive::Status;
use crate::diagnostics::{Diagnostic, Level};
use chrome_remote_awake::power::{Change, SleepPrevention};
use chrome_remote_awake::state::{HostStatus, State, Tracker, covers_host_start};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, SetLastError,
    WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, SetEvent, WaitForMultipleObjects,
};
use windows_sys::core::{BOOL, PCWSTR, w};

use event_log::{ApplicationLog, Subscription};
use host::{Host, ServiceControl, ServiceStatus};
use power::WindowsPowerRequests;

const RETRY_MS: u32 = 5_000;
const HEALTH_INTERVAL: Duration = Duration::from_secs(5);
const LOG_CHECK_INTERVAL: Duration = Duration::from_secs(15);

pub fn single_instance() -> io::Result<KernelHandle> {
    instance_guard(w!("Local\\ChromeRemoteAwake.Monitor"))
}

fn instance_guard(name: PCWSTR) -> io::Result<KernelHandle> {
    // SAFETY: callers supply a NUL-terminated name. Windows keeps the mutex
    // object alive for as long as our non-inheritable handle is open.
    let (raw, status) = unsafe {
        SetLastError(0);
        let raw = CreateMutexW(null(), 0, name);
        (raw, GetLastError())
    };
    if raw.is_null() {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let handle = KernelHandle::new(raw)?;
    if status == ERROR_ALREADY_EXISTS {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "ChromeRemoteAwake is already running in this Windows session.",
        ));
    }
    Ok(handle)
}

pub fn run_console() -> io::Result<()> {
    let stop = ConsoleStop::install()?;
    monitor(&stop.0, |update| {
        if let Update::Log(log) = update {
            match log.level {
                Level::Info => println!("{}", log.line),
                Level::Warn | Level::Error => eprintln!("{}", log.line),
            }
        }
    })
}

pub fn run_tray() -> std::process::ExitCode {
    match tray::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
            let log = Diagnostic::new(Level::Error, error);
            let message: Vec<_> = log.line.encode_utf16().chain([0]).collect();
            // SAFETY: the UTF-16 message and title remain valid until the dialog closes.
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    message.as_ptr(),
                    windows_sys::core::w!("ChromeRemoteAwake"),
                    MB_ICONERROR,
                );
            }
            std::process::ExitCode::FAILURE
        }
    }
}

enum Update {
    Log(Diagnostic),
    Status(Status),
}

fn monitor(stop: &KernelHandle, mut publish: impl FnMut(Update)) -> io::Result<()> {
    let mut reporter = Reporter {
        last_state: None,
        last_error: None,
        power: SleepPrevention::new(WindowsPowerRequests),
        publish: &mut publish,
    };
    reporter.log(Level::Info, "ChromeRemoteAwake started");
    let result = supervise(stop, &mut reporter);
    let shutdown = reporter.update_power(State::Unknown);
    if let (Err(_), Err(error)) = (&result, &shutdown) {
        reporter.log(Level::Error, error);
    }
    reporter.log(Level::Info, "ChromeRemoteAwake stopped");
    result.and(shutdown)
}

fn supervise(stop: &KernelHandle, reporter: &mut Reporter<'_>) -> io::Result<()> {
    let mut tracker = Tracker::default();
    let mut service_control = None;

    while !stop.ready()? {
        let service = match &service_control {
            Some(service) => service,
            None => match ServiceControl::open() {
                Ok(service) => service_control.insert(service),
                Err(error) => {
                    tracker.observe_host(HostStatus::Unavailable);
                    reporter.state(tracker.state())?;
                    reporter.warn("cannot open the local service manager", &error);
                    wait(&[stop.raw()], RETRY_MS)?;
                    continue;
                }
            },
        };

        match service.status() {
            Ok(ServiceStatus::Unavailable) => tracker.observe_host(HostStatus::Unavailable),
            Ok(ServiceStatus::Stopped) => tracker.observe_host(HostStatus::Stopped),
            Ok(ServiceStatus::Changing) => tracker.observe_host(HostStatus::Changing),
            Ok(ServiceStatus::Running(pid)) => match Host::discover(pid) {
                Ok(host) => {
                    tracker.observe_host(HostStatus::Running(host.epoch));
                    match watch_host(stop, service, &host, &mut tracker, reporter) {
                        Ok(WatchEnd::Stopped) => break,
                        Ok(WatchEnd::HostChanged) => {
                            tracker.observe_host(HostStatus::Changing);
                            reporter.state(tracker.state())?;
                            continue;
                        }
                        Err(WatchError::Power(error)) => return Err(error),
                        Err(WatchError::Monitoring(error)) => {
                            tracker.lose_history();
                            reporter.state(tracker.state())?;
                            reporter.warn("Application event monitoring interrupted", &error);
                        }
                    }
                }
                Err(error) => {
                    tracker.observe_host(HostStatus::Changing);
                    reporter.warn(
                        "cannot verify the current Chrome Remote Desktop host",
                        &error,
                    );
                }
            },
            Err(error) => {
                tracker.observe_host(HostStatus::Unavailable);
                reporter.warn("cannot query chromoting", &error);
                service_control = None;
            }
        }

        reporter.state(tracker.state())?;
        wait(&[stop.raw()], RETRY_MS)?;
    }
    Ok(())
}

enum WatchEnd {
    Stopped,
    HostChanged,
}

enum WatchError {
    Monitoring(io::Error),
    Power(io::Error),
}

impl From<io::Error> for WatchError {
    fn from(error: io::Error) -> Self {
        Self::Monitoring(error)
    }
}

fn watch_host(
    stop: &KernelHandle,
    service: &ServiceControl,
    host: &Host,
    tracker: &mut Tracker,
    reporter: &mut Reporter<'_>,
) -> Result<WatchEnd, WatchError> {
    let log = ApplicationLog::open()?;
    let before = log.oldest()?;
    let subscription = Subscription::open()?;
    let oldest = log.oldest()?;
    tracker.begin_history(covers_host_start(before, oldest, host.epoch));

    // A single subscription supplies both retained and new events. Publish only
    // the final state after replay, then report individual live transitions.
    drain(stop, &log, &subscription, tracker, None)?;
    if stop.ready()? {
        return Ok(WatchEnd::Stopped);
    }
    if !same_host(service, host)? {
        return Ok(WatchEnd::HostChanged);
    }
    if log.oldest()? != oldest {
        return Err(invalid_data("the retained Application log changed during replay").into());
    }
    reporter.last_error = None;
    reporter.state(tracker.state()).map_err(WatchError::Power)?;

    let handles = [stop.raw(), subscription.signal.raw()];
    let mut next_health = Instant::now() + HEALTH_INTERVAL;
    let mut next_log_check = Instant::now() + LOG_CHECK_INTERVAL;
    loop {
        let timeout = next_health
            .min(next_log_check)
            .saturating_duration_since(Instant::now())
            .as_millis() as u32
            + 1;
        match wait(&handles, timeout)? {
            Some(0) => return Ok(WatchEnd::Stopped),
            Some(1) => {
                if !same_host(service, host)? {
                    return Ok(WatchEnd::HostChanged);
                }
                drain(stop, &log, &subscription, tracker, Some(reporter))?;
            }
            None => {}
            _ => return Err(invalid_data("unexpected monitor wait result").into()),
        }
        if Instant::now() >= next_health {
            if !same_host(service, host)? {
                return Ok(WatchEnd::HostChanged);
            }
            next_health = Instant::now() + HEALTH_INTERVAL;
        }
        if Instant::now() >= next_log_check {
            if log.oldest()? != oldest {
                return Err(invalid_data("the retained Application log changed").into());
            }
            next_log_check = Instant::now() + LOG_CHECK_INTERVAL;
        }
    }
}

fn same_host(service: &ServiceControl, host: &Host) -> io::Result<bool> {
    Ok(
        matches!(service.status()?, ServiceStatus::Running(pid) if pid == host.epoch.service_pid)
            && host.is_alive()?,
    )
}

fn drain(
    stop: &KernelHandle,
    log: &ApplicationLog,
    subscription: &Subscription,
    tracker: &mut Tracker,
    mut reporter: Option<&mut Reporter<'_>>,
) -> Result<(), WatchError> {
    subscription.reset_signal()?;
    while !stop.ready()? {
        let Some(record) = subscription.next(log)? else {
            break;
        };
        tracker.observe_record(record);
        if let Some(reporter) = reporter.as_deref_mut() {
            reporter.state(tracker.state()).map_err(WatchError::Power)?;
        }
    }
    Ok(())
}

struct Reporter<'a> {
    last_state: Option<State>,
    last_error: Option<String>,
    power: SleepPrevention<WindowsPowerRequests>,
    publish: &'a mut dyn FnMut(Update),
}

impl Reporter<'_> {
    fn state(&mut self, state: State) -> io::Result<()> {
        match self.last_state {
            None => self.log(Level::Info, format_args!("State: {state:?}")),
            Some(previous) if previous != state => {
                self.log(
                    Level::Info,
                    format_args!("State changed: {previous:?} -> {state:?}"),
                );
            }
            _ => return Ok(()),
        }
        self.last_state = Some(state);
        let result = self.update_power(state);
        (self.publish)(Update::Status(Status {
            connection: state,
            system_request: self.power.is_active(),
        }));
        result
    }

    fn log(&mut self, level: Level, message: impl Display) {
        (self.publish)(Update::Log(Diagnostic::new(level, message)));
    }

    fn update_power(&mut self, state: State) -> io::Result<()> {
        match self.power.update(state) {
            Ok(Change::Unchanged) => {}
            Ok(Change::Enabled) => self.log(Level::Info, "Sleep prevention enabled"),
            Ok(Change::Disabled) => self.log(Level::Info, "Sleep prevention disabled"),
            Err(error) if state == State::Connected => {
                self.log(
                    Level::Error,
                    format_args!("Sleep prevention could not be enabled: {error}"),
                );
            }
            Err(error) => {
                return Err(io::Error::other(format!(
                    "Sleep prevention could not be disabled cleanly: {error}"
                )));
            }
        }
        Ok(())
    }

    fn warn(&mut self, context: &str, error: &io::Error) {
        let message = format!("{context}: {error}");
        if self.last_error.as_ref() != Some(&message) {
            self.log(Level::Warn, &message);
            self.last_error = Some(message);
        }
    }
}

pub struct KernelHandle(HANDLE);

// SAFETY: Windows kernel handles can be used by multiple threads in the same
// process. A shared borrow keeps the owned handle open for the entire operation.
unsafe impl Sync for KernelHandle {}

impl KernelHandle {
    fn new(raw: HANDLE) -> io::Result<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }

    fn event() -> io::Result<Self> {
        // SAFETY: create an unnamed, initially unsignaled manual-reset event.
        Self::new(unsafe { CreateEventW(null(), 1, 0, null()) })
    }

    fn raw(&self) -> HANDLE {
        self.0
    }

    fn close(self) -> io::Result<()> {
        // SAFETY: this handle is owned by self. A failed close leaves Drop as a fallback.
        check(unsafe { CloseHandle(self.0) })?;
        std::mem::forget(self);
        Ok(())
    }

    fn ready(&self) -> io::Result<bool> {
        Ok(wait(&[self.0], 0)?.is_some())
    }
}

impl Drop for KernelHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and uniquely owned by this value.
        unsafe { CloseHandle(self.0) };
    }
}

fn wait(handles: &[HANDLE], timeout_ms: u32) -> io::Result<Option<usize>> {
    // SAFETY: all call sites pass one or two live waitable event handles.
    let result =
        unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, timeout_ms) };
    match result {
        WAIT_TIMEOUT => Ok(None),
        WAIT_FAILED => Err(io::Error::last_os_error()),
        index if index < WAIT_OBJECT_0 + handles.len() as u32 => {
            Ok(Some((index - WAIT_OBJECT_0) as usize))
        }
        _ => Err(invalid_data("unexpected Windows wait result")),
    }
}

fn check(result: BOOL) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// Guard the callback's borrowed handle so closing it cannot race SetEvent.
static STOP_EVENT: Mutex<Option<usize>> = Mutex::new(None);

struct ConsoleStop(KernelHandle);

impl ConsoleStop {
    fn install() -> io::Result<Self> {
        let event = KernelHandle::event()?;
        *STOP_EVENT.lock().expect("stop event lock") = Some(event.raw() as usize);
        // SAFETY: console_control has the Win32 callback ABI and a static lifetime.
        if let Err(error) = check(unsafe { SetConsoleCtrlHandler(Some(console_control), 1) }) {
            *STOP_EVENT.lock().expect("stop event lock") = None;
            return Err(error);
        }
        Ok(Self(event))
    }
}

impl Drop for ConsoleStop {
    fn drop(&mut self) {
        // SAFETY: remove the callback registered by install before releasing its handle.
        unsafe { SetConsoleCtrlHandler(Some(console_control), 0) };
        *STOP_EVENT.lock().expect("stop event lock") = None;
    }
}

unsafe extern "system" fn console_control(event: u32) -> BOOL {
    if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
        return 0;
    }
    let Ok(saved) = STOP_EVENT.lock() else {
        return 0;
    };
    match *saved {
        // SAFETY: the lock keeps the event alive while SetEvent is in progress.
        Some(handle) => unsafe { SetEvent(handle as HANDLE) },
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_guard_blocks_duplicates_until_the_first_instance_exits() -> io::Result<()> {
        let name: Vec<_> = format!("Local\\ChromeRemoteAwake.Test.{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let first = instance_guard(name.as_ptr())?;
        assert!(
            matches!(instance_guard(name.as_ptr()), Err(error) if error.kind() == io::ErrorKind::AlreadyExists)
        );
        drop(first);
        let _next = instance_guard(name.as_ptr())?;
        Ok(())
    }

    #[test]
    fn console_stop_signal_takes_precedence_over_log_signal() -> io::Result<()> {
        let stop = KernelHandle::event()?;
        let log = KernelHandle::event()?;
        // SAFETY: both test event handles are valid and stay alive through the wait.
        check(unsafe { SetEvent(log.raw()) })?;
        *STOP_EVENT.lock().expect("stop event lock") = Some(stop.raw() as usize);
        // SAFETY: the test installed a live handle for the callback.
        let result = unsafe { console_control(CTRL_C_EVENT) };
        *STOP_EVENT.lock().expect("stop event lock") = None;
        assert_ne!(result, 0);
        assert_eq!(wait(&[stop.raw(), log.raw()], 0)?, Some(0));
        Ok(())
    }
}
