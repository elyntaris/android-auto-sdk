//! Tests of the server of the client, over loopback.
//!
//! Responsibilities: who is admitted, what a client gets and what it can do.
//!
//! Does not own: the wording of the messages (see `protocol.rs`).
//!
//! Dependencies: `aa-adapter-websocket`, `aa-core`, `aa-platform`, `tungstenite`,
//! and the stand-ins in `aa-core/tests/common`.
//!
//! Constraints: loopback only. A test that waits longer than 10 s fails.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::thread;
use std::time::{Duration, Instant};

use aa_adapter_websocket::{WebScreen, write_token};
use aa_core::{CloseReason, Event, Interruption, Limits, Service, TouchAction};
use aa_platform::{KeySource, TouchSource, VideoOutput};
use common::{events, frame, now, running};
use tungstenite::{Message, WebSocket};

#[allow(dead_code, reason = "the stand-ins serve more tests than these")]
#[path = "../../aa-core/tests/common/mod.rs"]
mod common;

/// Secret of the server in these tests.
const TOKEN: &str = "right";
/// A key picture and another picture, after their codec configuration.
const CONFIG: [u8; 6] = [0, 0, 0, 1, 0x67, 1];
/// See [`CONFIG`].
const KEY: [u8; 6] = [0, 0, 0, 1, 0x65, 2];
/// See [`CONFIG`].
const DELTA: [u8; 6] = [0, 0, 0, 1, 0x41, 3];
/// Longest any wait takes before the test fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// A client of the server under test.
type Client = WebSocket<TcpStream>;

/// Returns a server of an 800 by 480 picture on a free port.
fn server() -> WebScreen {
    WebScreen::bind(0, TOKEN, (800, 480)).expect("bind")
}

/// Returns a connection that has not said who it is.
fn connect(server: &WebScreen) -> Client {
    let stream = TcpStream::connect(server.address()).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    let url = format!("ws://{}/", server.address());
    tungstenite::client(url, stream).expect("handshake").0
}

/// Returns a client that named `token`.
fn hello(server: &WebScreen, token: &str) -> Client {
    let mut client = connect(server);
    let text = format!(r#"{{"type":"hello","version":1,"token":"{token}"}}"#);
    client.send(Message::text(text)).expect("send");
    client
}

/// Returns the next message, or `None` once the connection is closed.
fn read(client: &mut Client) -> Option<Message> {
    match client.read() {
        Ok(Message::Close(_)) => None,
        Ok(message) => Some(message),
        Err(tungstenite::Error::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {
            panic!("nothing arrived")
        }
        Err(_) => None,
    }
}

/// Returns the next text message.
fn text(client: &mut Client) -> String {
    let message = read(client).expect("open");
    message.into_text().expect("text").to_string()
}

/// Returns an admitted client, with its greeting and state taken.
fn admitted(server: &WebScreen) -> Client {
    let mut client = hello(server, TOKEN);
    assert!(text(&mut client).contains(r#""type":"hello""#));
    assert!(text(&mut client).contains("waiting"));
    client
}

/// Waits until `ready` is true.
fn wait_until(mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !ready() {
        assert!(Instant::now() < end, "waited too long");
        thread::sleep(Duration::from_millis(5));
    }
}

/// The server listens on loopback, and admits only the holder of the token.
///
/// Test case: TC-389
/// Verifies: F-19, Q-01
#[test]
fn only_the_token_admits() {
    let mut server = server();
    assert_eq!(server.address().ip(), Ipv4Addr::LOCALHOST);
    assert_eq!(server.video_wanted(), (0, false));
    let mut wrong = hello(&server, "wrong");
    assert!(read(&mut wrong).is_none());
    let mut mute = connect(&server);
    mute.send(Message::text(r#"{"type":"show","video":true}"#))
        .expect("send");
    assert!(read(&mut mute).is_none());
    assert_eq!(server.video_wanted(), (0, false));
}

/// A connection that says nothing is closed after 5 s, and holds up nobody.
///
/// Test case: TC-390
/// Verifies: F-19, Q-02
#[test]
fn silence_is_closed() {
    let server = server();
    let start = Instant::now();
    let mut silent = connect(&server);
    let _client = admitted(&server);
    assert!(start.elapsed() < Duration::from_secs(4));
    assert!(read(&mut silent).is_none());
    assert!(start.elapsed() >= Duration::from_secs(4));
}

/// A second holder of the token replaces the first; another does not.
///
/// Test case: TC-391
/// Verifies: F-19
#[test]
fn a_second_client_replaces_the_first() {
    let mut server = server();
    let mut first = admitted(&server);
    let mut stranger = hello(&server, "wrong");
    assert!(read(&mut stranger).is_none());
    server.publish(&Event::ServicesAdvertised);
    assert!(text(&mut first).contains("connected"));
    let _second = hello(&server, TOKEN);
    assert!(read(&mut first).is_none());
    wait_until(|| server.video_wanted() == (2, true));
}

/// A client gets what is new of the session and the route, and a late one gets
/// only what still holds.
///
/// Test case: TC-392
/// Verifies: F-19, Q-04
#[test]
fn a_late_client_gets_what_still_holds() {
    let mut server = server();
    server.publish(&Event::ServicesAdvertised);
    server.publish(&Event::NavigationChanged { active: true });
    let mut client = hello(&server, TOKEN);
    text(&mut client);
    assert!(text(&mut client).contains("connected"));
    assert!(text(&mut client).contains(r#""active":true"#));
    drop(client);
    server.publish(&Event::Closed(CloseReason::LocalShutdown));
    let mut late = admitted(&server);
    server.publish(&Event::ServicesAdvertised);
    // Nothing of the old route came in between.
    assert!(text(&mut late).contains("connected"));
}

/// Pictures start at a key picture, with the configuration in front, and stop
/// while the client hides them.
///
/// Test case: TC-393
/// Verifies: F-19
#[test]
fn pictures_start_at_a_key_picture() {
    let mut server = server();
    let mut client = admitted(&server);
    for data in [&CONFIG, &DELTA, &KEY, &DELTA] {
        server.push(data, None).expect("push");
    }
    let key = read(&mut client).expect("open").into_data();
    assert_eq!(key[..], [&[1][..], &CONFIG, &KEY].concat()[..]);
    let delta = read(&mut client).expect("open").into_data();
    assert_eq!(delta[..], [&[0][..], &DELTA].concat()[..]);
    let show = |client: &mut Client, on: bool| {
        let text = format!(r#"{{"type":"show","video":{on}}}"#);
        client.send(Message::text(text)).expect("send");
    };
    show(&mut client, false);
    wait_until(|| server.video_wanted() == (1, false));
    server.push(&KEY, None).expect("push");
    show(&mut client, true);
    wait_until(|| server.video_wanted() == (2, true));
    server.publish(&Event::ServicesAdvertised);
    assert!(text(&mut client).contains("connected"));
}

/// Touches, keys and focus words of the client arrive, and what it still holds
/// when it goes is let go.
///
/// Test case: TC-394
/// Verifies: F-19, F-09
#[test]
fn input_arrives_and_is_let_go() {
    let mut server = server();
    let mut client = admitted(&server);
    server.publish(&Event::ServicesAdvertised);
    text(&mut client);
    let send = |client: &mut Client, text: &str| {
        client.send(Message::text(text.to_owned())).expect("send");
    };
    send(
        &mut client,
        r#"{"type":"touch","action":"pointer-down","index":1,"pointers":[{"id":0,"x":1,"y":1},{"id":1,"x":2,"y":2}]}"#,
    );
    send(&mut client, r#"{"type":"key","key":"back","down":true}"#);
    send(&mut client, r#"{"type":"focus","how":"pause"}"#);
    let mut touch = None;
    wait_until(|| {
        touch = server.poll_touch();
        touch.is_some()
    });
    assert_eq!(touch.expect("touch").pointers.len(), 2);
    wait_until(|| server.poll_key().is_some());
    wait_until(|| server.poll_focus().is_some());
    drop(client);
    let mut lifted = Vec::new();
    wait_until(|| {
        lifted.extend(std::iter::from_fn(|| server.poll_touch()));
        lifted.len() == 2
    });
    assert_eq!(lifted[0].action, TouchAction::PointerUp);
    assert_eq!(lifted[1].action, TouchAction::Up);
    assert_eq!(lifted[1].pointers.len(), 1);
    wait_until(|| server.poll_key().is_some());
    wait_until(|| server.video_wanted() == (1, false));
}

/// A message that is too long or unknown closes the connection.
///
/// Test case: TC-395
/// Verifies: F-19, Q-01, Q-02
#[test]
fn bad_messages_close() {
    let server = server();
    for bad in [
        Message::text(format!(
            r#"{{"type":"x","pad":"{}"}}"#,
            "a".repeat(65 * 1024)
        )),
        Message::text(r#"{"type":"x"}"#),
        Message::binary(vec![0]),
    ] {
        let mut client = admitted(&server);
        // The send itself may fail on a connection that is already closing.
        let _ = client.send(bad);
        assert!(read(&mut client).is_none());
    }
}

/// A client that does not read is dropped, and the video goes on.
///
/// Test case: TC-396
/// Verifies: F-19, Q-02
#[test]
fn a_slow_client_is_dropped() {
    let mut server = server();
    let _stalled = admitted(&server);
    let mut picture = KEY.to_vec();
    picture.resize(1 << 20, 0xAA);
    let start = Instant::now();
    while server.video_wanted().1 {
        server.push(&picture, None).expect("push");
        assert!(start.elapsed() < PATIENCE);
        thread::sleep(Duration::from_millis(1));
    }
    server.push(&picture, None).expect("push");
}

/// Each start has its own token, which only its user can read.
///
/// Test case: TC-397
/// Verifies: F-19, Q-04
#[test]
fn the_token_is_new_and_private() {
    let path = std::env::temp_dir().join(format!("aa-web-token-{}", std::process::id()));
    std::fs::write(&path, "old").expect("old file");
    let first = write_token(&path).expect("token");
    let second = write_token(&path).expect("token");
    assert_ne!(first, second);
    assert_eq!(second.len(), 32);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), second);
    let mode = std::fs::metadata(&path).expect("file").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    std::fs::remove_file(path).expect("remove");
}

/// Returns a touch request of `action` on one finger.
fn finger(action: &str) -> Message {
    Message::text(format!(
        r#"{{"type":"touch","action":"{action}","index":0,"pointers":[{{"id":0,"x":1,"y":1}}]}}"#
    ))
}

/// Without a phone session input is dropped; with one, moves that nobody takes
/// are dropped and the release still arrives. The client stays either way.
///
/// Test case: TC-398
/// Verifies: F-19, Q-02
#[test]
fn a_flood_of_moves_keeps_the_client() {
    let mut server = server();
    let mut client = admitted(&server);
    for _ in 0..1000 {
        client.send(finger("move")).expect("send");
    }
    client
        .send(Message::text(r#"{"type":"show","video":false}"#))
        .expect("send");
    wait_until(|| server.video_wanted() == (1, false));
    assert_eq!(server.poll_touch(), None);
    server.publish(&Event::ServicesAdvertised);
    text(&mut client);
    client.send(finger("down")).expect("send");
    for _ in 0..1000 {
        client.send(finger("move")).expect("send");
    }
    client.send(finger("up")).expect("send");
    client
        .send(Message::text(r#"{"type":"show","video":true}"#))
        .expect("send");
    wait_until(|| server.video_wanted() == (2, true));
    let taken: Vec<_> = std::iter::from_fn(|| server.poll_touch()).collect();
    assert_eq!(taken.first().map(|t| t.action), Some(TouchAction::Down));
    assert_eq!(taken.last().map(|t| t.action), Some(TouchAction::Up));
    assert!(taken.len() < 1000);
}

/// Connections that say nothing do not keep the holder of the token out.
///
/// Test case: TC-399
/// Verifies: F-19, Q-02
#[test]
fn silent_connections_do_not_lock_out() {
    let server = server();
    let _silent: Vec<_> = (0..40)
        .map(|_| TcpStream::connect(server.address()).expect("connect"))
        .collect();
    let start = Instant::now();
    let _client = admitted(&server);
    assert!(start.elapsed() < Duration::from_secs(4));
}

/// What the replaced client holds is let go before the new client's input.
///
/// Test case: TC-400
/// Verifies: F-19, F-09
#[test]
fn a_replaced_client_is_let_go_first() {
    let mut server = server();
    server.publish(&Event::ServicesAdvertised);
    let mut first = hello(&server, TOKEN);
    first.send(finger("down")).expect("send");
    let mut taken = Vec::new();
    wait_until(|| {
        taken.extend(server.poll_touch());
        !taken.is_empty()
    });
    let mut second = hello(&server, TOKEN);
    second.send(finger("down")).expect("send");
    wait_until(|| {
        taken.extend(server.poll_touch());
        taken.len() == 3
    });
    let actions: Vec<_> = taken.iter().map(|touch| touch.action).collect();
    assert_eq!(
        actions,
        [TouchAction::Down, TouchAction::Up, TouchAction::Down]
    );
}

/// The turn and the distances do not outlive the route, and an empty token
/// admits nobody because no server takes it.
///
/// Test case: TC-401
/// Verifies: F-19, Q-04
#[test]
fn an_ended_route_is_forgotten() {
    assert!(WebScreen::bind(0, "", (800, 480)).is_err());
    let mut server = server();
    let mut engine = running(Limits::default(), vec![Service::navigation(9)]);
    // A step with manoeuvre 8, the road text "Turn right".
    let mut step = vec![0x0a, 0x10, 0x0a, 0x02, 0x08, 0x08, 0x12, 0x0a, 0x0a, 0x08];
    step.extend_from_slice(b"Ahead on");
    engine.receive(&frame(9, 0x8006, &step), now());
    let turns = events(&mut engine);
    let [turn @ Event::TurnChanged(_)] = &turns[..] else {
        panic!("{turns:?}");
    };
    server.publish(&Event::ServicesAdvertised);
    server.publish(&Event::NavigationChanged { active: true });
    server.publish(turn);
    server.publish(&Event::NavigationChanged { active: false });
    let mut client = hello(&server, TOKEN);
    text(&mut client);
    assert!(text(&mut client).contains("connected"));
    assert!(text(&mut client).contains(r#""active":false"#));
    server.publish(&Event::ServicesAdvertised);
    assert!(text(&mut client).contains("connected"));
}

/// A replaced client is told so, to not take the connection back.
///
/// Test case: TC-410
/// Verifies: F-19
#[test]
fn a_replaced_client_is_told() {
    let server = server();
    let mut first = admitted(&server);
    let _second = admitted(&server);
    let end = loop {
        match first.read() {
            Ok(Message::Close(frame)) => break frame,
            Ok(_) => {}
            Err(error) => panic!("{error}"),
        }
    };
    assert_eq!(end.map(|frame| u16::from(frame.code)), Some(4000));
}

/// Returns the answer to a plain request for `path`.
fn get(server: &WebScreen, path: &str) -> String {
    let mut stream = TcpStream::connect(server.address()).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("send");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("answer");
    answer
}

/// The component and the demo page are served, and nothing else.
///
/// Test case: TC-411
/// Verifies: F-19
#[test]
fn the_component_is_served() {
    let server = server();
    let page = get(&server, "/");
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.contains("Content-Type: text/html; charset=utf-8"));
    assert!(page.contains("./android-auto.js"));
    let script = get(&server, "/android-auto.js");
    assert!(script.contains("Content-Type: text/javascript; charset=utf-8"));
    // Another application's page loads it from another origin.
    assert!(script.contains("Access-Control-Allow-Origin: *"));
    assert!(script.contains("export function connectAndroidAuto"));
    assert!(get(&server, "/token").starts_with("HTTP/1.1 404"));
}

/// Audio focus that a client took is returned when it goes.
///
/// Test case: TC-412
/// Verifies: F-19, F-11
#[test]
fn the_focus_is_returned_when_the_client_goes() {
    let mut server = server();
    server.publish(&Event::ServicesAdvertised);
    let mut client = hello(&server, TOKEN);
    client
        .send(Message::text(r#"{"type":"focus","how":"pause"}"#))
        .expect("send");
    let mut words = Vec::new();
    wait_until(|| {
        words.extend(server.poll_focus());
        !words.is_empty()
    });
    drop(client);
    wait_until(|| {
        words.extend(server.poll_focus());
        words.len() == 2
    });
    assert_eq!(words, [Some(Interruption::Pause), None]);
}

/// A port that is taken leaves the token of whoever has it.
///
/// Test case: TC-413
/// Verifies: F-19
#[test]
fn a_taken_port_keeps_the_token_file() {
    let running = server();
    let path = std::env::temp_dir().join(format!("aa-web-kept-{}", std::process::id()));
    std::fs::write(&path, "old").expect("write");
    let second = WebScreen::open(running.address().port(), &path, (800, 480));
    let kept = std::fs::read_to_string(&path).expect("read");
    std::fs::remove_file(&path).expect("remove");
    assert!(second.is_err());
    assert_eq!(kept, "old");
}

/// The upgrade is found however its header is spaced.
///
/// Test case: TC-414
/// Verifies: F-19
#[test]
fn the_upgrade_header_may_be_spaced_freely() {
    let server = server();
    for header in ["Upgrade:websocket", "UPGRADE:   WebSocket  "] {
        let mut stream = TcpStream::connect(server.address()).expect("connect");
        stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: localhost\r\n{header}\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        )
        .expect("send");
        let mut start = [0; 12];
        stream.read_exact(&mut start).expect("answer");
        assert_eq!(&start, b"HTTP/1.1 101", "{header}");
    }
}
