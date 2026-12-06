use chrome_remote_awake::state::{
    EventKind::{Authenticated, Disconnected},
    HostEpoch, HostStatus, LogBoundary, Record, State, Tracker, covers_host_start,
};

const HOST: HostEpoch = HostEpoch {
    service_pid: 11,
    network_pid: 22,
    started_at: 100,
};

fn watching(covered: bool) -> Tracker {
    let mut tracker = Tracker::default();
    tracker.observe_host(HostStatus::Running(HOST));
    tracker.begin_history(covered);
    tracker
}

fn event(id: u64, kind: chrome_remote_awake::state::EventKind) -> Record {
    Record {
        id,
        created_at: HOST.started_at + id,
        process_id: Some(HOST.service_pid),
        kind,
    }
}

#[test]
fn idle_authentication_disconnect_and_reconnect() {
    let mut tracker = watching(true);
    assert_eq!(tracker.state(), State::Idle);
    for index in 0..4 {
        tracker.observe_record(event(2 * index + 1, Authenticated));
        assert_eq!(tracker.state(), State::Connected);
        tracker.observe_record(event(2 * index + 2, Disconnected));
        assert_eq!(tracker.state(), State::Idle);
    }
}

#[test]
fn remains_connected_until_the_last_session_disconnects() {
    let mut tracker = watching(true);
    tracker.observe_record(event(10, Authenticated));
    tracker.observe_record(event(13, Authenticated));
    tracker.observe_record(event(18, Disconnected));
    assert_eq!(tracker.state(), State::Connected);
    tracker.observe_record(event(24, Disconnected));
    assert_eq!(tracker.state(), State::Idle);
}

#[test]
fn repeated_record_ids_do_not_count_twice() {
    let mut tracker = watching(true);
    for record in [
        event(1, Authenticated),
        event(1, Authenticated),
        event(2, Disconnected),
        event(2, Disconnected),
    ] {
        tracker.observe_record(record);
    }
    assert_eq!(tracker.state(), State::Idle);
}

#[test]
fn first_record_disconnect_without_an_authentication_is_unknown() {
    let mut tracker = watching(true);
    tracker.observe_record(event(2, Disconnected));
    assert_eq!(tracker.state(), State::Unknown);
    tracker.observe_record(event(3, Authenticated));
    assert_eq!(tracker.state(), State::Connected);
    tracker.observe_record(event(4, Disconnected));
    assert_eq!(tracker.state(), State::Unknown);
}

#[test]
fn startup_replays_an_existing_connection_then_its_live_disconnect() {
    let mut tracker = watching(true);
    tracker.observe_record(event(1, Authenticated));
    tracker.observe_record(event(2, Disconnected));
    tracker.observe_record(event(3, Authenticated));
    assert_eq!(tracker.state(), State::Connected);
    tracker.observe_record(event(4, Disconnected));
    assert_eq!(tracker.state(), State::Idle);
}

#[test]
fn authentication_is_positive_evidence_even_if_earlier_history_is_missing() {
    let mut tracker = watching(false);
    assert_eq!(tracker.state(), State::Unknown);
    tracker.observe_record(event(8, Authenticated));
    assert_eq!(tracker.state(), State::Connected);
    tracker.observe_record(event(9, Disconnected));
    assert_eq!(tracker.state(), State::Unknown);
}

#[test]
fn service_unavailable_stopped_and_transitional_states_are_distinct() {
    let mut tracker = watching(true);
    tracker.observe_record(event(3, Authenticated));
    tracker.observe_host(HostStatus::Stopped);
    assert_eq!(tracker.state(), State::Stopped);
    tracker.observe_record(event(4, Authenticated));
    assert_eq!(tracker.state(), State::Stopped);
    tracker.observe_host(HostStatus::Unavailable);
    assert_eq!(tracker.state(), State::Unavailable);
    tracker.observe_host(HostStatus::Changing);
    assert_eq!(tracker.state(), State::Unknown);
}

#[test]
fn network_child_restart_clears_old_connections_even_with_the_same_service_pid() {
    let mut tracker = watching(true);
    tracker.observe_record(event(10, Authenticated));
    let restarted = HostEpoch {
        network_pid: 33,
        started_at: 200,
        ..HOST
    };
    tracker.observe_host(HostStatus::Running(restarted));
    assert_eq!(tracker.state(), State::Unknown);
    tracker.begin_history(true);
    tracker.observe_record(event(10, Authenticated));
    assert_eq!(tracker.state(), State::Idle);
    tracker.observe_record(Record {
        created_at: 205,
        ..event(15, Authenticated)
    });
    assert_eq!(tracker.state(), State::Connected);
}

#[test]
fn ignores_records_with_an_old_timestamp_or_another_service_pid() {
    let mut tracker = watching(true);
    tracker.observe_record(Record {
        created_at: HOST.started_at - 1,
        ..event(1, Authenticated)
    });
    tracker.observe_record(Record {
        process_id: Some(99),
        ..event(2, Authenticated)
    });
    assert_eq!(tracker.state(), State::Idle);
}

#[test]
fn missing_process_attribution_invalidates_the_current_estimate() {
    let mut tracker = watching(true);
    tracker.observe_record(event(6, Authenticated));
    tracker.observe_record(Record {
        process_id: None,
        ..event(7, Disconnected)
    });
    assert_eq!(tracker.state(), State::Unknown);
}

#[test]
fn event_source_failure_clears_a_previous_connected_state() {
    let mut tracker = watching(true);
    tracker.observe_record(event(8, Authenticated));
    tracker.lose_history();
    assert_eq!(tracker.state(), State::Unknown);
    tracker.begin_history(true);
    tracker.observe_record(event(8, Authenticated));
    assert_eq!(tracker.state(), State::Connected);
}

#[test]
fn out_of_order_unrecognized_record_invalidates_history() {
    let mut tracker = watching(true);
    tracker.observe_record(event(12, Authenticated));
    tracker.observe_record(event(11, Disconnected));
    assert_eq!(tracker.state(), State::Unknown);
    tracker.observe_record(event(12, Authenticated));
    assert_eq!(tracker.state(), State::Unknown);
    tracker.observe_record(event(13, Authenticated));
    assert_eq!(tracker.state(), State::Connected);
}

#[test]
fn application_record_numbers_are_not_consecutive_for_a_filtered_provider() {
    let mut tracker = watching(true);
    tracker.observe_record(event(1, Authenticated));
    tracker.observe_record(event(79, Disconnected));
    assert_eq!(tracker.state(), State::Idle);
}

#[test]
fn replay_coverage_requires_a_stable_boundary_older_than_the_current_host() {
    let before = Some(LogBoundary {
        id: 10,
        created_at: 99,
    });
    let younger = Some(LogBoundary {
        id: 11,
        created_at: 101,
    });
    let cleared = Some(LogBoundary {
        id: 1,
        created_at: 130,
    });
    assert!(covers_host_start(before, before, HOST));
    assert!(!covers_host_start(younger, younger, HOST));
    assert!(!covers_host_start(before, cleared, HOST));
    assert!(!covers_host_start(None, None, HOST));
}
