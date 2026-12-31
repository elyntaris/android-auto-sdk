//! Tests of the `PulseAudio` speakers and microphone.
//!
//! Responsibilities: that a sound server that cannot be reached is reported.
//!
//! Does not own: playing and recording, which need a sound server; they are
//! checked by hand.
//!
//! Dependencies: `FFmpeg` with `libavdevice`.
//!
//! Constraints: no sound server.

#![cfg(feature = "ffmpeg")]

use aa_adapter_ffmpeg::{PulseInput, PulseOutput};
use aa_platform::AudioInput;

/// A socket that nothing listens on.
const NOWHERE: Option<&str> = Some("unix:/nonexistent");

/// Without a server, opening says why, and a microphone that did not start
/// gives nothing.
///
/// Test case: TC-448
/// Verifies: F-11, F-12
#[test]
fn a_missing_server_is_reported() {
    assert!(PulseOutput::new(NOWHERE, 48_000, 2).is_err());
    let mut input = PulseInput::new(NOWHERE, 16_000);
    assert!(input.start().is_err());
    assert_eq!(input.poll().expect("poll"), None);
}
