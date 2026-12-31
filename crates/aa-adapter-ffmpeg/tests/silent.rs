//! Test of a `PulseAudio` server that never answers.
//!
//! Responsibilities: that opening gives up and that audio then stays off.
//!
//! Does not own: what else opening reports (see `audio`).
//!
//! Dependencies: `FFmpeg` with `libavdevice`.
//!
//! Constraints: no sound server. A test binary of its own, because giving up
//! turns audio off for the whole process.

#![cfg(feature = "ffmpeg")]

use std::net::TcpListener;
use std::time::{Duration, Instant};

use aa_adapter_ffmpeg::{PulseInput, PulseOutput};
use aa_platform::AudioInput;

/// A server that takes connections and says nothing is given up on, and nothing
/// is opened after that.
///
/// Test case: TC-454
/// Verifies: F-11, F-12
#[test]
fn a_silent_server_turns_audio_off() {
    // Connections wait in the backlog, never accepted and never answered.
    let silent = TcpListener::bind("127.0.0.1:0").expect("bind");
    let server = format!("tcp:{}", silent.local_addr().expect("address"));

    let start = Instant::now();
    let error = PulseOutput::new(Some(&server), 48_000, 2).expect_err("opened");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert!(error.0.contains("audio is off"), "{error}");

    let again = Instant::now();
    let error = PulseInput::new(Some(&server), 16_000)
        .start()
        .expect_err("opened");
    assert!(
        again.elapsed() < Duration::from_millis(500),
        "{:?}",
        again.elapsed()
    );
    assert!(error.0.contains("audio is off"), "{error}");
}
