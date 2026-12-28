//! Tests of the Bluetooth adapter that need no radio.
//!
//! Responsibilities: the transport over a socket descriptor and Bluetooth
//! addresses.
//!
//! Does not own: tests against `BlueZ` or a phone, which are manual.
//!
//! Dependencies: `aa-adapter-bluez`, `aa-platform`.
//!
//! Constraints: a Unix socket pair stands in for the Bluetooth socket; reads
//! have timeouts.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use aa_adapter_bluez::{Address, transport};
use aa_platform::{Transport, TransportError};

/// Bound for calls that are expected to succeed.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Returns a link over one end of a socket pair, and the other end.
fn pair(nonblocking: bool) -> (Transport, UnixStream) {
    let (near, far) = UnixStream::pair().expect("socket pair");
    near.set_nonblocking(nonblocking).expect("mode");
    far.set_read_timeout(Some(TIMEOUT)).expect("timeout");
    (transport(OwnedFd::from(near)).expect("a socket"), far)
}

/// The link moves bytes both ways.
///
/// Test case: TC-318
/// Verifies: F-13
#[test]
fn a_link_carries_bytes_both_ways() {
    let (mut link, mut peer) = pair(false);
    peer.write_all(b"up").expect("peer writes");
    let mut got = [0; 2];
    assert_eq!(link.reader.read(&mut got, TIMEOUT).expect("reads"), 2);
    assert_eq!(&got, b"up");
    link.writer.write_all(b"down", TIMEOUT).expect("writes");
    let mut reply = [0; 4];
    peer.read_exact(&mut reply).expect("peer reads");
    assert_eq!(&reply, b"down");
}

/// A phone that goes away ends the link.
///
/// Test case: TC-319
/// Verifies: F-13
#[test]
fn peer_close_is_closed() {
    let (mut link, peer) = pair(false);
    drop(peer);
    let result = link.reader.read(&mut [0; 1], TIMEOUT);
    assert!(matches!(result, Err(TransportError::Closed)));
}

/// `BlueZ` may hand over a non-blocking descriptor.
///
/// Test case: TC-320
/// Verifies: F-13
#[test]
fn a_nonblocking_descriptor_still_waits() {
    let (mut link, _peer) = pair(true);
    let start = Instant::now();
    let result = link.reader.read(&mut [0; 1], Duration::from_millis(100));
    assert!(matches!(result, Err(TransportError::Timeout)));
    assert!(start.elapsed() >= Duration::from_millis(90));
}

/// Addresses are read and written as Bluetooth tools show them.
///
/// Test case: TC-321
/// Verifies: F-13
#[test]
fn addresses_parse_and_print() {
    let address: Address = "f0:8a:76:58:0A:D5".parse().expect("valid");
    assert_eq!(address.to_string(), "F0:8A:76:58:0A:D5");
}

/// Anything else is refused before it reaches `BlueZ`.
///
/// Test case: TC-322
/// Verifies: F-13
#[test]
fn bad_addresses_are_rejected() {
    for bad in [
        "",
        "F0:8A:76:58:0A",
        "F0:8A:76:58:0A:D5:00",
        "F0:8A:76:58:0A:G5",
        "F0:8A:76:58:0A:5",
        "F0:8A:76:58:0A:+5",
        "F08A76580AD5",
    ] {
        assert!(bad.parse::<Address>().is_err(), "{bad:?}");
    }
}
