//! Tests of the media status and navigation services.
//!
//! Responsibilities: their descriptors and the events of their messages.
//!
//! Does not own: the stand-ins (see `common`).
//!
//! Dependencies: `aa-core` only.
//!
//! Constraints: no I/O. All names and places here are invented.

mod common;

use aa_core::{CloseReason, DistanceUnit, Event, HeadUnit, Limits, PlaybackState, Service};
use common::{
    DISCOVERY_REQUEST, HANDSHAKE_DONE, VERSION_OK, engine_at, events, frame, now, running, sent,
};

/// Channel of the media status service in these tests.
const STATUS: u8 = 8;
/// Channel of the navigation service in these tests.
const NAVIGATION: u8 = 9;

/// Returns both services of these tests.
fn services() -> Vec<Service> {
    vec![
        Service::media_status(STATUS),
        Service::navigation(NAVIGATION),
    ]
}

/// Returns `value` as a base 128 integer.
fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}

/// Returns field `number` holding the integer `value`.
fn int(number: u64, value: u64) -> Vec<u8> {
    [varint(number << 3), varint(value)].concat()
}

/// Returns field `number` holding `bytes`: text or a message.
fn field(number: u64, bytes: &[u8]) -> Vec<u8> {
    [
        varint(number << 3 | 2),
        varint(bytes.len() as u64),
        bytes.to_vec(),
    ]
    .concat()
}

/// The discovery response describes the two services.
///
/// Test case: TC-368
/// Verifies: F-17, F-06
#[test]
fn media_status_and_navigation_are_described() {
    let mut head_unit = HeadUnit::default();
    head_unit.services = services();
    let mut engine = engine_at(Limits::default(), head_unit, now());
    engine.receive(&VERSION_OK, now());
    engine.receive(&HANDSHAKE_DONE, now());
    sent(&mut engine);
    engine.receive(&DISCOVERY_REQUEST, now());
    let response = sent(&mut engine).concat();
    let status = [0x0a, 0x04, 0x08, STATUS, 0x4a, 0x00];
    // Messages at most every 500 ms, of the kind without pictures (2).
    let navigation = [
        0x0a, 0x09, 0x08, NAVIGATION, 0x42, 0x05, 0x08, 0xf4, 0x03, 0x10, 0x02,
    ];
    for entry in [&status[..], &navigation[..]] {
        assert!(
            response.windows(entry.len()).any(|window| window == entry),
            "{response:?}"
        );
    }
}

/// The player's state and track are reported, and printing them shows no
/// title.
///
/// Test case: TC-369
/// Verifies: F-17, Q-04
#[test]
fn playback_and_track_are_reported() {
    let mut engine = running(Limits::default(), services());
    let status = [int(1, 2), field(2, b"Player"), int(3, 187)].concat();
    engine.receive(&frame(STATUS, 0x8001, &status), now());
    let track = [
        field(1, b"Song"),
        field(2, b"Singer"),
        field(3, b"Album"),
        field(4, &[9; 300]),
    ]
    .concat();
    engine.receive(&frame(STATUS, 0x8003, &track), now());

    let got = events(&mut engine);
    let [Event::PlaybackChanged(playback), Event::TrackChanged(track)] = &got[..] else {
        panic!("{got:?}");
    };
    assert_eq!(playback.state, PlaybackState::Playing);
    assert_eq!(
        (playback.source.as_str(), playback.position_s),
        ("Player", 187)
    );
    assert_eq!(
        (&*track.title, &*track.artist, &*track.album),
        ("Song", "Singer", "Album")
    );
    assert_eq!(track.art, [9; 300]);
    let printed = format!("{got:?}");
    assert!(
        !printed.contains("Song") && !printed.contains("Singer"),
        "{printed}"
    );
    assert!(sent(&mut engine).is_empty());
}

/// Navigation reports whether it runs, the next turn and the distances, and
/// printing them shows no road.
///
/// Test case: TC-370
/// Verifies: F-17, Q-04
#[test]
fn navigation_is_reported() {
    let mut engine = running(Limits::default(), services());
    for (state, active) in [(1, true), (2, false), (3, true)] {
        engine.receive(&frame(NAVIGATION, 0x8003, &int(1, state)), now());
        assert_eq!(events(&mut engine), [Event::NavigationChanged { active }]);
    }

    let step = [
        field(1, &int(1, 8)),
        field(2, &field(1, b"Turn right")),
        field(4, &[field(1, b"First Road"), field(1, b"A1")].concat()),
    ]
    .concat();
    let later = field(1, &int(1, 7));
    let notification = [field(1, &step), field(1, &later)].concat();
    engine.receive(&frame(NAVIGATION, 0x8006, &notification), now());

    let distance = |meters, label: &str, unit| {
        [int(1, meters), field(2, label.as_bytes()), int(3, unit)].concat()
    };
    let turn = [field(1, &distance(78, "78", 1)), int(2, 62)].concat();
    let end = [
        field(1, &distance(188_924, "189", 2)),
        field(2, b"11:25"),
        int(3, 14_557),
    ]
    .concat();
    let position = [field(1, &turn), field(2, &end)].concat();
    engine.receive(&frame(NAVIGATION, 0x8007, &position), now());

    let got = events(&mut engine);
    let [Event::TurnChanged(turn), Event::GuidanceChanged(guidance)] = &got[..] else {
        panic!("{got:?}");
    };
    assert_eq!(
        (turn.maneuver, turn.instruction.as_str()),
        (8, "Turn right")
    );
    assert_eq!(turn.roads, ["First Road", "A1"]);
    let near = guidance.to_turn.as_ref().expect("a turn");
    assert_eq!(
        (near.meters, near.label.as_str(), near.unit),
        (78, "78", DistanceUnit::Meters)
    );
    let far = guidance.to_destination.as_ref().expect("a destination");
    assert_eq!((far.meters, far.unit), (188_924, DistanceUnit::Kilometers));
    assert_eq!(guidance.arrival, "11:25");
    assert_eq!(
        (guidance.seconds_to_turn, guidance.seconds_to_arrival),
        (62, 14_557)
    );
    let printed = format!("{got:?}");
    assert!(
        !printed.contains("Road") && !printed.contains("Turn right"),
        "{printed}"
    );
}

/// A body that does not decode and an unknown message do not end the session,
/// and a notification without a step says nothing.
///
/// Test case: TC-371
/// Verifies: F-17, Q-01
#[test]
fn what_is_not_understood_is_only_reported() {
    let mut engine = running(Limits::default(), services());
    for (channel, id) in [
        (STATUS, 0x8001),
        (STATUS, 0x8003),
        (NAVIGATION, 0x8006),
        (NAVIGATION, 0x8009),
    ] {
        engine.receive(&frame(channel, id, &[0xff]), now());
        assert_eq!(
            events(&mut engine),
            [Event::Unhandled {
                channel,
                id,
                len: 1
            }]
        );
    }
    engine.receive(&frame(NAVIGATION, 0x8006, &[]), now());
    assert_eq!(events(&mut engine), []);
}

/// Every part of the route that the phone sends counts against the limit of
/// waiting events: the labels of the distances, and each road, also an empty
/// one.
///
/// Test case: TC-373
/// Verifies: F-17, Q-02
#[test]
fn route_events_are_bounded() {
    let label = field(1, &field(1, &field(2, &[b'9'; 200])));
    let roads = field(1, b"");
    let roads = field(1, &field(4, &[&roads[..]; 20].concat()));
    let end = field(2, &field(1, &field(2, &[b'9'; 200])));
    for (id, body) in [(0x8007, &label), (0x8007, &end), (0x8006, &roads)] {
        let limits = Limits::default().with_max_pending_event_bytes(100);
        let mut engine = running(limits, services());
        engine.receive(&frame(NAVIGATION, id, body), now());
        assert_eq!(
            events(&mut engine),
            [Event::Closed(CloseReason::Overflow)],
            "{id:#06x}"
        );
    }
}
