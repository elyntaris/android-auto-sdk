//! Test of the window beside a `PulseAudio` server that never answers.
//!
//! Responsibilities: that starting SDL does not touch the sound server.
//!
//! Does not own: what opening a sound device reports (see `sound`).
//!
//! Dependencies: SDL2 with its dummy video driver.
//!
//! Constraints: no display and no sound server. A test binary of its own,
//! because it runs itself again with another environment.

#![cfg(feature = "sdl")]

use std::net::TcpListener;
use std::process::Command;
use std::time::{Duration, Instant};

/// Set in the process that does the check.
const CHILD: &str = "AA_SILENT_SERVER_CHILD";

/// Starting SDL, which a window with `GStreamer` sound also does, does not wait
/// for a sound server.
///
/// Test case: TC-456
/// Verifies: F-08, F-11
#[test]
fn starting_does_not_wait_for_a_sound_server() {
    if std::env::var_os(CHILD).is_some() {
        let start = Instant::now();
        aa_adapter_sdl::Sdl::start().expect("SDL");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
        return;
    }
    // Connections wait in the backlog, never accepted and never answered.
    let silent = TcpListener::bind("127.0.0.1:0").expect("bind");
    let server = format!("tcp:{}", silent.local_addr().expect("address"));
    let status = Command::new(std::env::current_exe().expect("this test"))
        .env(CHILD, "1")
        .env("PULSE_SERVER", server)
        .env("SDL_VIDEODRIVER", "dummy")
        .status()
        .expect("run");
    assert!(status.success(), "{status}");
}
