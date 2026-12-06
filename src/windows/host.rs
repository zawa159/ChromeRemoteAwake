use std::io;
use std::mem::size_of;
use std::ptr::null;

use chrome_remote_awake::state::HostEpoch;
use windows_sys::Win32::Foundation::{
    ERROR_NO_MORE_FILES, ERROR_SERVICE_DOES_NOT_EXIST, FILETIME, STILL_ACTIVE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::core::w;

use super::{KernelHandle, check, invalid_data};

pub enum ServiceStatus {
    Unavailable,
    Stopped,
    Changing,
    Running(u32),
}

struct ServiceHandle(SC_HANDLE);

impl ServiceHandle {
    fn new(raw: SC_HANDLE) -> io::Result<Self> {
        if raw.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for ServiceHandle {
    fn drop(&mut self) {
        // SAFETY: this owns a handle obtained from the service control manager.
        unsafe { CloseServiceHandle(self.0) };
    }
}

pub struct ServiceControl(ServiceHandle);

impl ServiceControl {
    pub fn open() -> io::Result<Self> {
        // SAFETY: null machine/database select the local active SCM.
        ServiceHandle::new(unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) }).map(Self)
    }

    pub fn status(&self) -> io::Result<ServiceStatus> {
        // SAFETY: the SCM handle and the null-terminated service name are valid.
        let service = match ServiceHandle::new(unsafe {
            OpenServiceW(self.0.0, w!("chromoting"), SERVICE_QUERY_STATUS)
        }) {
            Ok(service) => service,
            Err(error) if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => {
                return Ok(ServiceStatus::Unavailable);
            }
            Err(error) => return Err(error),
        };

        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        // SAFETY: status and needed are writable and sized for this query.
        check(unsafe {
            QueryServiceStatusEx(
                service.0,
                SC_STATUS_PROCESS_INFO,
                std::ptr::from_mut(&mut status).cast(),
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        })?;

        Ok(match status.dwCurrentState {
            SERVICE_STOPPED => ServiceStatus::Stopped,
            SERVICE_RUNNING if status.dwProcessId != 0 => {
                ServiceStatus::Running(status.dwProcessId)
            }
            _ => ServiceStatus::Changing,
        })
    }
}

pub struct Host {
    pub epoch: HostEpoch,
    service_process: KernelHandle,
    network_process: KernelHandle,
}

impl Host {
    pub fn discover(service_pid: u32) -> io::Result<Self> {
        let service_process = open_process(service_pid)?;
        let service_started = creation_time(&service_process)?;
        let network_pid = network_child(service_pid)?;
        let network_process = open_process(network_pid)?;
        let network_started = creation_time(&network_process)?;

        if network_started < service_started
            || !process_active(&service_process)?
            || !process_active(&network_process)?
        {
            return Err(invalid_data(
                "the Chrome Remote Desktop host changed during discovery",
            ));
        }

        Ok(Self {
            epoch: HostEpoch {
                service_pid,
                network_pid,
                started_at: network_started,
            },
            service_process,
            network_process,
        })
    }

    pub fn is_alive(&self) -> io::Result<bool> {
        Ok(process_active(&self.service_process)? && process_active(&self.network_process)?)
    }
}

fn open_process(pid: u32) -> io::Result<KernelHandle> {
    // SAFETY: asks only for read access to limited process metadata.
    KernelHandle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
}

fn process_active(handle: &KernelHandle) -> io::Result<bool> {
    let mut code = 0;
    // SAFETY: this handle has limited query access and the exit-code output is writable.
    check(unsafe { GetExitCodeProcess(handle.raw(), &mut code) })?;
    Ok(code == STILL_ACTIVE as u32)
}

fn creation_time(handle: &KernelHandle) -> io::Result<u64> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: the process handle is open and all four FILETIME outputs are writable.
    check(unsafe {
        GetProcessTimes(
            handle.raw(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    })?;
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

fn network_child(parent: u32) -> io::Result<u32> {
    // SAFETY: TH32CS_SNAPPROCESS takes a process-only snapshot; the second argument is unused.
    let snapshot = KernelHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })?;
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the snapshot is live and entry is initialized with its required size.
    check(unsafe { Process32FirstW(snapshot.raw(), &mut entry) })?;

    let mut match_pid = None;
    loop {
        if entry.th32ParentProcessID == parent {
            let len = entry
                .szExeFile
                .iter()
                .position(|&ch| ch == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len])
                .eq_ignore_ascii_case("remoting_network.exe")
                && match_pid.replace(entry.th32ProcessID).is_some()
            {
                return Err(invalid_data(
                    "more than one remoting_network.exe belongs to chromoting",
                ));
            }
        }
        // SAFETY: the same process snapshot and sized entry are valid throughout enumeration.
        if unsafe { Process32NextW(snapshot.raw(), &mut entry) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
                return Err(error);
            }
            break;
        }
    }
    match_pid
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "remoting_network.exe is not ready"))
}
