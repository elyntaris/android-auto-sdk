//! Tests of the speakers and microphone on SDL's dummy audio driver.
//!
//! Responsibilities: that sound is taken without blocking, and that samples are
//! recorded only between start and stop.
//!
//! Does not own: what is heard; the dummy driver plays nothing and records
//! silence.
//!
//! Dependencies: SDL2, `aa-platform`.
//!
//! Constraints: no display and no sound device.

#![cfg(feature = "sdl")]

use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use aa_adapter_sdl::{Decoder, Sdl};
use aa_platform::{AudioInput, AudioOutput};

/// Longest wait for SDL, far above what it needs.
const PATIENCE: Duration = Duration::from_secs(10);

/// A decoder that shows nothing.
struct Discard;

impl Decoder for Discard {
    /// Takes the data.
    fn decode(&mut self, _data: &[u8]) -> Result<(), String> {
        Ok(())
    }

    /// Does nothing.
    fn reset(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// Returns the SDL thread of this process, on the dummy drivers.
///
/// # Panics
///
/// Panics if SDL cannot start.
fn sdl() -> &'static Sdl {
    static SDL: OnceLock<Sdl> = OnceLock::new();
    SDL.get_or_init(|| {
        sdl2::hint::set("SDL_VIDEODRIVER", "dummy");
        sdl2::hint::set("SDL_AUDIODRIVER", "dummy");
        Sdl::start().expect("SDL")
    })
}

/// Far more sound than may wait is taken at once, also an odd number of bytes,
/// with and without a window.
///
/// Test case: TC-445
/// Verifies: F-11, Q-01, Q-02
#[test]
fn sound_is_taken_without_blocking() {
    let mut output = sdl().audio_output(48_000, 2).expect("speakers");
    let second = vec![0; 48_000 * 4];
    let started = Instant::now();
    for _ in 0..10 {
        output.push(&second).expect("push");
    }
    output.set_volume(0.5);
    output.push(&[1, 2, 3]).expect("odd push");
    assert!(started.elapsed() < PATIENCE);
    // The dummy driver has one device; a real sound server has several.
    drop(output);
    let _window = sdl()
        .display((800, 480), (0, 0), |_| Ok(Box::new(Discard)))
        .expect("window");
    let mut second_output = sdl().audio_output(16_000, 1).expect("speakers");
    second_output.push(&[0; 320]).expect("push beside a window");
}

/// The microphone gives samples after `start` and nothing before it or after
/// `stop`.
///
/// Test case: TC-446
/// Verifies: F-12
#[test]
fn samples_are_recorded_only_between_start_and_stop() {
    let mut input = sdl().audio_input(16_000);
    assert_eq!(input.poll().expect("poll"), None);
    input.start().expect("microphone");
    let started = Instant::now();
    let samples = loop {
        if let Some(samples) = input.poll().expect("poll") {
            break samples;
        }
        assert!(started.elapsed() < PATIENCE, "nothing was recorded");
        thread::sleep(Duration::from_millis(5));
    };
    assert!(!samples.is_empty() && samples.len() % 2 == 0);
    // Let more arrive, which `stop` must drop.
    thread::sleep(Duration::from_millis(100));
    input.stop();
    assert_eq!(input.poll().expect("poll"), None);
}
