use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use chrome_remote_awake::power::{Change, PowerRequests, SleepPrevention};
use chrome_remote_awake::state::{EventKind, HostEpoch, HostStatus, Record, State, Tracker};

type Calls = Rc<RefCell<Vec<&'static str>>>;

struct Request(Calls);

impl Drop for Request {
    fn drop(&mut self) {
        self.0.borrow_mut().push("close");
    }
}

#[derive(Default)]
struct Backend {
    calls: Calls,
    fail_create: bool,
    fail_set: bool,
    fail_clear: bool,
}

impl PowerRequests for Backend {
    type Request = Request;

    fn acquire_system_request(&mut self) -> io::Result<Request> {
        self.calls.borrow_mut().push("create");
        if self.fail_create {
            return Err(io::Error::other("create failed"));
        }
        let request = Request(self.calls.clone());
        self.calls.borrow_mut().push("set");
        if self.fail_set {
            return Err(io::Error::other("set failed"));
        }
        Ok(request)
    }

    fn release_system_request(&mut self, _request: Request) -> io::Result<()> {
        self.calls.borrow_mut().push("clear");
        if self.fail_clear {
            return Err(io::Error::other("clear failed"));
        }
        Ok(())
    }
}

fn controller(backend: Backend) -> (SleepPrevention<Backend>, Calls) {
    let calls = backend.calls.clone();
    (SleepPrevention::new(backend), calls)
}

#[test]
fn starting_idle_does_not_create_a_request() {
    let (mut power, calls) = controller(Backend::default());
    assert_eq!(power.update(State::Idle).unwrap(), Change::Unchanged);
    assert!(calls.borrow().is_empty());
}

#[test]
fn starting_connected_acquires_once_even_if_notified_repeatedly() {
    let (mut power, calls) = controller(Backend::default());
    assert_eq!(power.update(State::Connected).unwrap(), Change::Enabled);
    assert_eq!(power.update(State::Connected).unwrap(), Change::Unchanged);
    assert_eq!(&*calls.borrow(), &["create", "set"]);
}

#[test]
fn all_non_connected_states_clear_the_request_once() {
    for state in [
        State::Idle,
        State::Unavailable,
        State::Stopped,
        State::Unknown,
    ] {
        let (mut power, calls) = controller(Backend::default());
        power.update(State::Connected).unwrap();
        assert_eq!(power.update(state).unwrap(), Change::Disabled);
        assert_eq!(power.update(state).unwrap(), Change::Unchanged);
        assert_eq!(&*calls.borrow(), &["create", "set", "clear", "close"]);
    }
}

#[test]
fn rapid_reconnects_do_not_share_or_accumulate_requests() {
    let (mut power, calls) = controller(Backend::default());
    for _ in 0..5 {
        assert_eq!(power.update(State::Connected).unwrap(), Change::Enabled);
        assert_eq!(power.update(State::Idle).unwrap(), Change::Disabled);
    }
    assert_eq!(
        &*calls.borrow(),
        &["create", "set", "clear", "close"].repeat(5)
    );
}

const EPOCH: HostEpoch = HostEpoch {
    service_pid: 10,
    network_pid: 20,
    started_at: 100,
};

fn record(id: u64, kind: EventKind) -> Record {
    Record {
        id,
        created_at: 100 + id,
        process_id: Some(10),
        kind,
    }
}

#[test]
fn existing_session_and_duplicate_events_drive_only_one_request() {
    let (mut power, calls) = controller(Backend::default());
    let mut tracker = Tracker::default();
    tracker.observe_host(HostStatus::Running(EPOCH));
    tracker.begin_history(true);
    for event in [
        record(1, EventKind::Authenticated),
        record(1, EventKind::Authenticated),
    ] {
        tracker.observe_record(event);
        power.update(tracker.state()).unwrap();
    }
    assert_eq!(&*calls.borrow(), &["create", "set"]);
    for event in [
        record(2, EventKind::Disconnected),
        record(2, EventKind::Disconnected),
    ] {
        tracker.observe_record(event);
        power.update(tracker.state()).unwrap();
    }
    assert_eq!(&*calls.borrow(), &["create", "set", "clear", "close"]);
}

#[test]
fn lost_history_and_host_restart_release_the_request() {
    for lose_history in [false, true] {
        let (mut power, calls) = controller(Backend::default());
        let mut tracker = Tracker::default();
        tracker.observe_host(HostStatus::Running(EPOCH));
        tracker.begin_history(true);
        tracker.observe_record(record(1, EventKind::Authenticated));
        power.update(tracker.state()).unwrap();
        if lose_history {
            tracker.lose_history();
        } else {
            tracker.observe_host(HostStatus::Running(HostEpoch {
                network_pid: 21,
                started_at: 102,
                ..EPOCH
            }));
        }
        assert_eq!(tracker.state(), State::Unknown);
        assert_eq!(power.update(tracker.state()).unwrap(), Change::Disabled);
        assert_eq!(&*calls.borrow(), &["create", "set", "clear", "close"]);
    }
}

#[test]
fn a_create_failure_is_propagated_without_a_request_to_release() {
    let (mut power, calls) = controller(Backend {
        fail_create: true,
        ..Backend::default()
    });
    assert!(power.update(State::Connected).is_err());
    assert_eq!(power.update(State::Idle).unwrap(), Change::Unchanged);
    assert_eq!(&*calls.borrow(), &["create"]);
}

#[test]
fn a_set_failure_closes_the_unregistered_handle() {
    let (mut power, calls) = controller(Backend {
        fail_set: true,
        ..Backend::default()
    });
    assert!(power.update(State::Connected).is_err());
    assert_eq!(power.update(State::Idle).unwrap(), Change::Unchanged);
    assert_eq!(&*calls.borrow(), &["create", "set", "close"]);
}

#[test]
fn a_clear_failure_disposes_of_the_handle_and_reports_failure() {
    let (mut power, calls) = controller(Backend {
        fail_clear: true,
        ..Backend::default()
    });
    power.update(State::Connected).unwrap();
    assert!(power.update(State::Unknown).is_err());
    assert_eq!(power.update(State::Unknown).unwrap(), Change::Unchanged);
    assert_eq!(&*calls.borrow(), &["create", "set", "clear", "close"]);
}

#[test]
fn explicit_shutdown_clears_and_dropping_the_controller_also_closes() {
    let (mut power, calls) = controller(Backend::default());
    power.update(State::Connected).unwrap();
    power.update(State::Unknown).unwrap();
    drop(power);
    assert_eq!(&*calls.borrow(), &["create", "set", "clear", "close"]);

    let (mut power, calls) = controller(Backend::default());
    power.update(State::Connected).unwrap();
    drop(power);
    assert_eq!(&*calls.borrow(), &["create", "set", "close"]);
}
