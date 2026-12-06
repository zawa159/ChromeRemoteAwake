#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Unavailable,
    Stopped,
    Idle,
    Connected,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostEpoch {
    pub service_pid: u32,
    pub network_pid: u32,
    pub started_at: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostStatus {
    Unavailable,
    Stopped,
    Changing,
    Running(HostEpoch),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventKind {
    Authenticated,
    Disconnected,
}

#[derive(Clone, Copy, Debug)]
pub struct Record {
    pub id: u64,
    pub created_at: u64,
    pub process_id: Option<u32>,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogBoundary {
    pub id: u64,
    pub created_at: u64,
}

pub fn covers_host_start(
    before: Option<LogBoundary>,
    after: Option<LogBoundary>,
    epoch: HostEpoch,
) -> bool {
    before == after && after.is_some_and(|oldest| oldest.created_at <= epoch.started_at)
}

#[derive(Default)]
struct Sessions {
    complete: bool,
    // With incomplete history this counts only clients proved active by the observed events.
    active: u32,
    last_record: Option<u64>,
}

pub struct Tracker {
    host: HostStatus,
    sessions: Sessions,
}

impl Default for Tracker {
    fn default() -> Self {
        Self {
            host: HostStatus::Changing,
            sessions: Sessions::default(),
        }
    }
}

impl Tracker {
    pub fn observe_host(&mut self, host: HostStatus) {
        if self.host != host {
            self.host = host;
            self.lose_history();
        }
    }

    pub fn begin_history(&mut self, complete: bool) {
        self.sessions = Sessions {
            complete,
            ..Sessions::default()
        };
    }

    pub fn lose_history(&mut self) {
        self.begin_history(false);
    }

    pub fn observe_record(&mut self, record: Record) {
        let HostStatus::Running(epoch) = self.host else {
            return;
        };
        if record.created_at < epoch.started_at
            || record
                .process_id
                .is_some_and(|pid| pid != epoch.service_pid)
        {
            return;
        }

        if let Some(last) = self.sessions.last_record {
            if record.id == last {
                return;
            }
            if record.id < last {
                self.sessions = Sessions {
                    last_record: Some(last),
                    ..Sessions::default()
                };
                return;
            }
        }
        self.sessions.last_record = Some(record.id);
        if record.process_id.is_none() {
            self.sessions = Sessions {
                last_record: Some(record.id),
                ..Sessions::default()
            };
            return;
        }

        match record.kind {
            EventKind::Authenticated => {
                if let Some(active) = self.sessions.active.checked_add(1) {
                    self.sessions.active = active;
                } else {
                    self.lose_history();
                }
            }
            EventKind::Disconnected if self.sessions.active > 0 => self.sessions.active -= 1,
            EventKind::Disconnected => self.sessions.complete = false,
        }
    }

    pub fn state(&self) -> State {
        match self.host {
            HostStatus::Unavailable => State::Unavailable,
            HostStatus::Stopped => State::Stopped,
            HostStatus::Running(_) if self.sessions.active > 0 => State::Connected,
            HostStatus::Running(_) if self.sessions.complete => State::Idle,
            HostStatus::Running(_) | HostStatus::Changing => State::Unknown,
        }
    }
}
