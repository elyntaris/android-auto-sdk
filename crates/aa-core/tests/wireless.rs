//! Tests of `aa_core::Bootstrap`, the wireless start-up exchange.
//!
//! Responsibilities: frame bytes, order of messages, deadlines and rejected
//! input.
//!
//! Does not own: the Bluetooth link or the TCP connection.
//!
//! Dependencies: `aa-core` only.
//!
//! Constraints: no I/O; time is passed in.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use aa_core::{Bootstrap, BootstrapError, BootstrapEvent, WirelessSetup};

/// Version request: body of 4 bytes, ID 4, `{1: 6, 2: 0}`.
const VERSION_REQUEST: [u8; 8] = [0, 4, 0, 4, 0x08, 6, 0x10, 0];
/// Start request for `10.42.0.1:5288`: ID 1, `{1: ip, 2: port}`.
const START_REQUEST: [u8; 18] = [
    0, 14, 0, 1, 0x0A, 9, b'1', b'0', b'.', b'4', b'2', b'.', b'0', b'.', b'1', 0x10, 0xA8, 0x29,
];
/// Info request, ID 2, empty.
const INFO_REQUEST: [u8; 4] = [0, 0, 0, 2];
/// Version response, ID 5, empty.
const VERSION_RESPONSE: [u8; 4] = [0, 0, 0, 5];

/// Returns the network and endpoint of every test.
fn setup() -> WirelessSetup {
    let endpoint = SocketAddr::from(([10, 42, 0, 1], 5288));
    WirelessSetup::new("net", "secret12", "AA:BB:CC:DD:EE:FF", endpoint)
}

/// Returns a frame with `id` and `body`.
fn frame(id: u16, body: &[u8]) -> Vec<u8> {
    let len = u16::try_from(body.len()).expect("short body");
    [&len.to_be_bytes()[..], &id.to_be_bytes(), body].concat()
}

/// Returns a status body with `status` as the `int32` of field `field`.
fn status_body(field: u8, status: i32) -> Vec<u8> {
    let mut body = vec![field << 3];
    let mut value = i64::from(status).cast_unsigned();
    while value > 0x7F {
        body.push(value.to_le_bytes()[0] | 0x80);
        value >>= 7;
    }
    body.push(value.to_le_bytes()[0]);
    body
}

/// Returns every frame waiting to be sent.
fn sent(bootstrap: &mut Bootstrap) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| bootstrap.poll_transmit()).collect()
}

/// Returns every waiting event.
fn events(bootstrap: &mut Bootstrap) -> Vec<BootstrapEvent> {
    std::iter::from_fn(|| bootstrap.poll_event()).collect()
}

/// Returns an exchange started at `now` whose credentials were sent, with
/// nothing left to poll.
fn answered(now: Instant) -> Bootstrap {
    let mut bootstrap = Bootstrap::new(setup(), now);
    bootstrap.receive(&VERSION_RESPONSE, now);
    bootstrap.receive(&INFO_REQUEST, now);
    sent(&mut bootstrap);
    events(&mut bootstrap);
    bootstrap
}

/// The head unit speaks first.
///
/// Test case: TC-297
/// Verifies: F-13
#[test]
fn opens_with_the_version_request() {
    let mut bootstrap = Bootstrap::new(setup(), Instant::now());
    assert_eq!(sent(&mut bootstrap), [VERSION_REQUEST]);
}

/// Test case: TC-298
/// Verifies: F-13
#[test]
fn start_request_follows_the_version_response() {
    let now = Instant::now();
    let mut bootstrap = Bootstrap::new(setup(), now);
    sent(&mut bootstrap);
    bootstrap.receive(&VERSION_RESPONSE, now);
    assert_eq!(sent(&mut bootstrap), [START_REQUEST]);
}

/// A phone that does not answer the version request is still asked to start,
/// once.
///
/// Test case: TC-299
/// Verifies: F-13
#[test]
fn start_request_follows_ten_seconds_without_a_version_response() {
    let now = Instant::now();
    let mut bootstrap = Bootstrap::new(setup(), now);
    sent(&mut bootstrap);
    let later = now + Duration::from_secs(10);
    assert_eq!(bootstrap.next_deadline(), Some(later));
    bootstrap.tick(now + Duration::from_millis(9_999));
    assert!(sent(&mut bootstrap).is_empty());
    bootstrap.tick(later);
    assert_eq!(sent(&mut bootstrap), [START_REQUEST]);
    bootstrap.receive(&VERSION_RESPONSE, later);
    assert!(sent(&mut bootstrap).is_empty());
}

/// Test case: TC-300
/// Verifies: F-13
#[test]
fn info_request_is_answered_with_the_network() {
    let now = Instant::now();
    let mut bootstrap = Bootstrap::new(setup(), now);
    sent(&mut bootstrap);
    bootstrap.receive(&INFO_REQUEST, now);
    let mut body = vec![0x0A, 3];
    body.extend(b"net");
    body.extend([0x12, 8]);
    body.extend(b"secret12");
    body.extend([0x1A, 17]);
    body.extend(b"AA:BB:CC:DD:EE:FF");
    body.extend([0x20, 8, 0x28, 1]);
    assert_eq!(sent(&mut bootstrap), [frame(3, &body)]);
    assert_eq!(events(&mut bootstrap), [BootstrapEvent::CredentialsSent]);
}

/// Start response and connection status may arrive in either order.
///
/// Test case: TC-301
/// Verifies: F-13
#[test]
fn status_messages_are_accepted_in_any_order() {
    let now = Instant::now();
    for order in [[6, 7], [7, 6]] {
        let mut bootstrap = answered(now);
        for id in order {
            let field = if id == 6 { 1 } else { 3 };
            bootstrap.receive(&frame(id, &status_body(field, 0)), now);
        }
        assert!(events(&mut bootstrap).is_empty());
        assert!(sent(&mut bootstrap).is_empty());
    }
}

/// A negative status ends the exchange, after which nothing is answered.
///
/// Test case: TC-302
/// Verifies: F-13
#[test]
fn a_negative_status_is_refused() {
    let now = Instant::now();
    for (id, field) in [(6, 1), (7, 3)] {
        let mut bootstrap = answered(now);
        bootstrap.receive(&frame(id, &status_body(field, -3)), now);
        assert_eq!(
            events(&mut bootstrap),
            [BootstrapEvent::Failed(BootstrapError::Refused {
                status: -3
            })]
        );
        bootstrap.receive(&frame(8, &[1]), now);
        assert!(sent(&mut bootstrap).is_empty());
        assert_eq!(bootstrap.next_deadline(), None);
    }
}

/// Test case: TC-303
/// Verifies: F-13
#[test]
fn a_ping_is_echoed() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    bootstrap.receive(&frame(8, &[0x08, 42]), now);
    assert_eq!(sent(&mut bootstrap), [frame(9, &[0x08, 42])]);
}

/// Test case: TC-304
/// Verifies: F-13
#[test]
fn a_frame_split_in_single_bytes_is_one_message() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    for byte in frame(8, &[1, 2, 3]) {
        bootstrap.receive(&[byte], now);
    }
    assert_eq!(sent(&mut bootstrap), [frame(9, &[1, 2, 3])]);
}

/// The length is refused as soon as the header shows it.
///
/// Test case: TC-305
/// Verifies: F-13
#[test]
fn an_oversized_frame_fails() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    bootstrap.receive(&[0x10, 0x01, 0, 8], now);
    assert_eq!(
        events(&mut bootstrap),
        [BootstrapEvent::Failed(BootstrapError::FrameTooLong {
            len: 4097
        })]
    );
}

/// Test case: TC-306
/// Verifies: F-13
#[test]
fn a_malformed_status_fails() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    bootstrap.receive(&frame(7, &[0x18]), now);
    assert_eq!(
        events(&mut bootstrap),
        [BootstrapEvent::Failed(BootstrapError::BadMessage { id: 7 })]
    );
}

/// Test case: TC-307
/// Verifies: F-13
#[test]
fn unknown_ids_are_ignored() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    bootstrap.receive(&frame(11, &[1, 2]), now);
    assert!(events(&mut bootstrap).is_empty());
    assert!(sent(&mut bootstrap).is_empty());
}

/// Test case: TC-308
/// Verifies: F-13
#[test]
fn no_info_request_times_out() {
    let now = Instant::now();
    let mut bootstrap = Bootstrap::new(setup(), now);
    bootstrap.tick(now + Duration::from_secs(10));
    let deadline = now + Duration::from_secs(30);
    assert_eq!(bootstrap.next_deadline(), Some(deadline));
    bootstrap.tick(deadline);
    assert_eq!(
        events(&mut bootstrap),
        [BootstrapEvent::Failed(BootstrapError::Timeout)]
    );
}

/// Test case: TC-309
/// Verifies: F-13
#[test]
fn no_tcp_connection_times_out() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    let deadline = now + Duration::from_secs(30);
    assert_eq!(bootstrap.next_deadline(), Some(deadline));
    bootstrap.tick(deadline);
    assert_eq!(
        events(&mut bootstrap),
        [BootstrapEvent::Failed(BootstrapError::Timeout)]
    );
}

/// Test case: TC-310
/// Verifies: F-13
#[test]
fn a_tcp_connection_ends_the_deadline() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    bootstrap.tcp_connected();
    assert_eq!(bootstrap.next_deadline(), None);
    bootstrap.tick(now + Duration::from_secs(3600));
    assert!(events(&mut bootstrap).is_empty());
}

/// A phone that sends pings without the caller polling cannot grow the queue
/// without bound.
///
/// Test case: TC-311
/// Verifies: F-13
#[test]
fn unsent_answers_are_bounded() {
    let now = Instant::now();
    let mut bootstrap = answered(now);
    for _ in 0..1000 {
        bootstrap.receive(&frame(8, &[]), now);
    }
    assert!(sent(&mut bootstrap).len() <= 64);
}

/// Test case: TC-312
/// Verifies: F-13
#[test]
fn debug_output_hides_the_password() {
    let text = format!("{:?}", setup());
    assert!(text.contains("net") && !text.contains("secret12"), "{text}");
}

/// A phone that is already on the network can connect before it asks.
///
/// Test case: TC-313
/// Verifies: F-13
#[test]
fn a_connection_before_the_info_request_starts_no_deadline() {
    let now = Instant::now();
    let mut bootstrap = Bootstrap::new(setup(), now);
    bootstrap.receive(&VERSION_RESPONSE, now);
    bootstrap.tcp_connected();
    bootstrap.receive(&INFO_REQUEST, now);
    assert_eq!(bootstrap.next_deadline(), None);
}
