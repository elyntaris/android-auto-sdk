//! Tests of the messages between the head unit and its client.
//!
//! Responsibilities: reading requests, wording news and framing pictures.
//!
//! Does not own: the stand-ins of the engine, shared with `aa-core`.
//!
//! Dependencies: `aa-adapter-websocket`, `aa-core`, `aa-platform`.
//!
//! Constraints: no I/O. All names here are invented.

#[allow(dead_code, reason = "the stand-ins serve more tests than these")]
#[path = "../../aa-core/tests/common/mod.rs"]
mod common;

use aa_adapter_websocket::{Request, news, parse, picture};
use aa_core::{CloseReason, Event, Interruption, Key, Limits, Service, TouchAction, TouchPointer};
use aa_platform::{KeySample, TouchSample};
use common::{events, frame, now, running};

/// Size of the picture in these tests.
const SIZE: (u16, u16) = (800, 480);

/// Returns a touch request of `action` on pointer `index` of `pointers`.
fn touch(action: &str, index: u32, pointers: &[(u32, u32, u32)]) -> String {
    let pointers: Vec<String> = pointers
        .iter()
        .map(|(id, x, y)| format!(r#"{{"id":{id},"x":{x},"y":{y}}}"#))
        .collect();
    format!(
        r#"{{"type":"touch","action":"{action}","index":{index},"pointers":[{}]}}"#,
        pointers.join(",")
    )
}

/// The requests of a client are read, every finger in its order and inside the
/// picture.
///
/// Test case: TC-384
/// Verifies: F-19, Q-01
#[test]
fn requests_are_read() {
    let two = parse(&touch("pointer-down", 1, &[(0, 5, 6), (3, 900, 900)]), SIZE);
    let pointers = vec![TouchPointer::new(0, 5, 6), TouchPointer::new(3, 799, 479)];
    let sample = TouchSample::new(TouchAction::PointerDown, 1, pointers);
    assert_eq!(two, Some(Request::Touch(sample)));
    // A drag past the left or top edge gives a negative position.
    let outside =
        r#"{"type":"touch","action":"move","index":0,"pointers":[{"id":0,"x":-1,"y":-500}]}"#;
    let edge = TouchSample::new(TouchAction::Move, 0, vec![TouchPointer::new(0, 0, 0)]);
    assert_eq!(parse(outside, SIZE), Some(Request::Touch(edge)));
    let key = parse(r#"{"type":"key","key":"play-pause","down":true}"#, SIZE);
    let down = KeySample::Key {
        key: Key::PlayPause,
        down: true,
    };
    assert_eq!(key, Some(Request::Key(down)));
    let turn = parse(r#"{"type":"rotary","steps":-2}"#, SIZE);
    assert_eq!(turn, Some(Request::Key(KeySample::Rotary(-2))));
    let hide = parse(r#"{"type":"show","video":false}"#, SIZE);
    assert_eq!(hide, Some(Request::Show(false)));
    let pause = parse(r#"{"type":"focus","how":"pause"}"#, SIZE);
    assert_eq!(pause, Some(Request::Focus(Some(Interruption::Pause))));
    let back = parse(r#"{"type":"focus","how":"back"}"#, SIZE);
    assert_eq!(back, Some(Request::Focus(None)));
}

/// What is not a request of this version is refused.
///
/// Test case: TC-385
/// Verifies: F-19, Q-01
#[test]
fn other_messages_are_refused() {
    let eleven: Vec<_> = (0..11).map(|id| (id, 1, 1)).collect();
    for bad in [
        touch("down", 0, &[]),
        touch("down", 0, &eleven),
        touch("down", 0, &[(1, 1, 1), (1, 2, 2)]),
        touch("down", 1, &[(0, 1, 1)]),
        touch("press", 0, &[(0, 1, 1)]),
        r#"{"type":"hello","version":2,"token":"t"}"#.to_owned(),
        r#"{"type":"key","key":"power","down":true}"#.to_owned(),
        r#"{"type":"rotary","steps":99999999999}"#.to_owned(),
        r#"{"type":"focus","how":"loud"}"#.to_owned(),
        r#"{"type":"x"}"#.to_owned(),
        "[".repeat(10_000),
        String::new(),
    ] {
        assert_eq!(parse(&bad, SIZE), None, "{bad:.60}");
    }
}

/// The token is read, and printing the request shows none of it.
///
/// Test case: TC-386
/// Verifies: F-19, Q-04
#[test]
fn the_token_is_not_printed() {
    let hello = parse(r#"{"type":"hello","version":1,"token":"s3cret"}"#, SIZE).expect("hello");
    assert!(!format!("{hello:?}").contains("s3cret"));
    let Request::Hello { token } = hello else {
        panic!("not a hello");
    };
    assert_eq!(token, "s3cret");
}

/// The session and the track are worded for the client, without the cover.
///
/// Test case: TC-387
/// Verifies: F-19
#[test]
fn news_is_worded() {
    for (event, state) in [
        (Event::ServicesAdvertised, "connected"),
        // The phone has the screen again once it sends video.
        (Event::VideoStarted { channel: 3 }, "connected"),
        (Event::Closed(CloseReason::LocalShutdown), "waiting"),
    ] {
        let (kind, json) = news(&event).expect("news");
        assert_eq!(kind, "state");
        assert!(json.contains(state), "{json}");
    }
    let mut engine = running(Limits::default(), vec![Service::media_status(8)]);
    // Title "A\"", artist "B", album "C", cover of one byte.
    let metadata = [
        0x0a, 0x02, b'A', b'"', 0x12, 0x01, b'B', 0x1a, 0x01, b'C', 0x22, 0x01, 0x07,
    ];
    engine.receive(&frame(8, 0x8003, &metadata), now());
    let got = events(&mut engine);
    let [track] = &got[..] else {
        panic!("{got:?}");
    };
    let (kind, json) = news(track).expect("news");
    assert_eq!(kind, "track");
    let value: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(value["type"], "track");
    assert_eq!(value["title"], "A\"");
    assert_eq!(value["artist"], "B");
    assert_eq!(value["album"], "C");
    assert!(value.get("art").is_none());
}

/// A codec configuration is kept back, and goes in front of the next key
/// picture.
///
/// Test case: TC-388
/// Verifies: F-19
#[test]
fn pictures_are_framed() {
    let config = [0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2];
    let key = [0, 0, 0, 1, 0x65, 3];
    let other = [0, 0, 0, 1, 0x41, 4];
    assert_eq!(picture(&config, &[]), None);
    assert_eq!(
        picture(&key, &config),
        Some([&[1][..], &config, &key].concat())
    );
    assert_eq!(picture(&other, &config), Some([&[0][..], &other].concat()));
    assert_eq!(picture(&[], &config), Some(vec![0]));
}
