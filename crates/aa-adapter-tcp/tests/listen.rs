//! Tests of `aa_adapter_tcp::listen` on the loopback interface.
//!
//! Responsibilities: accepting, data both ways, timeouts and a failure to
//! listen.
//!
//! Does not own: tests of the connecting side, or with a phone.
//!
//! Dependencies: `aa-adapter-tcp`, `aa-platform`.
//!
//! Constraints: reads and accepts have timeouts.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use aa_adapter_tcp::{Listener, listen};
use aa_platform::{Transport, TransportError};

/// Bound for calls that are expected to succeed.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Returns a listener on a free loopback port.
fn listener() -> Listener {
    listen(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("loopback listens")
}

/// Returns an accepted link and the socket that connected to it.
fn pair() -> (Transport, TcpStream) {
    let listener = listener();
    let address = listener.local_addr().expect("bound address");
    let peer = TcpStream::connect(address).expect("loopback connects");
    peer.set_read_timeout(Some(TIMEOUT)).expect("timeout");
    (listener.accept(TIMEOUT).expect("accepts"), peer)
}

/// An accepted link moves bytes like a connected one.
///
/// Test case: TC-314
/// Verifies: F-13
#[test]
fn an_accepted_link_carries_bytes_both_ways() {
    let (mut link, mut peer) = pair();
    peer.write_all(b"up").expect("peer writes");
    let mut got = [0; 2];
    assert_eq!(link.reader.read(&mut got[..1], TIMEOUT).expect("reads"), 1);
    assert_eq!(link.reader.read(&mut got[1..], TIMEOUT).expect("reads"), 1);
    assert_eq!(&got, b"up");
    link.writer.write_all(b"down", TIMEOUT).expect("writes");
    let mut reply = [0; 4];
    peer.read_exact(&mut reply).expect("peer reads");
    assert_eq!(&reply, b"down");
}

/// The wait for a phone ends.
///
/// Test case: TC-315
/// Verifies: F-13
#[test]
fn accept_times_out_when_nobody_connects() {
    let result = listener().accept(Duration::from_millis(50));
    assert!(matches!(result, Err(TransportError::Timeout)));
}

/// The listener polls, but its links must block like connected ones.
///
/// Test case: TC-316
/// Verifies: F-13
#[test]
fn an_accepted_read_waits_for_its_timeout() {
    let (mut link, _peer) = pair();
    let start = Instant::now();
    let result = link.reader.read(&mut [0; 1], Duration::from_millis(100));
    assert!(matches!(result, Err(TransportError::Timeout)));
    assert!(start.elapsed() >= Duration::from_millis(90));
}

/// An access point that is not up has no address to listen on.
///
/// Test case: TC-317
/// Verifies: F-13
#[test]
fn listening_on_a_foreign_address_fails() {
    // 192.0.2.0/24 is reserved for documentation, so no host has it.
    let result = listen(SocketAddr::from(([192, 0, 2, 1], 0)));
    assert!(matches!(result, Err(TransportError::Io(_))));
}
