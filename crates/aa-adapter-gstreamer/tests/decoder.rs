//! Tests of the `GStreamer` decoder.
//!
//! Responsibilities: decoding a stream into pictures, restarting and refusing.
//!
//! Does not own: the window that draws the pictures (see `aa-adapter-sdl`).
//!
//! Dependencies: `GStreamer` with its base, bad and libav plugins;
//! `data/black.h264`, three black 800 by 480 frames made with `videotestsrc`
//! and `x264enc`. The ignored test also needs `v4l2h264dec` and the hardware
//! decoder of a Raspberry Pi 4B.
//!
//! Constraints: no display and no network.

#![cfg(feature = "gstreamer")]

use std::thread;
use std::time::{Duration, Instant};

use aa_adapter_gstreamer::GstDecoder;
use aa_adapter_sdl::{Decoder, Picture, Pictures, pictures};
use gstreamer::prelude::*;

/// Three black frames.
const STREAM: &[u8] = include_bytes!("data/black.h264");
/// Longest wait for the pipeline, far above what it needs.
const PATIENCE: Duration = Duration::from_secs(10);
/// Black in the limited range of video, with room for rounding.
const DARK: u8 = 32;

/// Returns a decoder of `description` and where its pictures arrive.
///
/// # Panics
///
/// Panics if the decoder cannot be made.
fn decoder(description: Option<&str>) -> (GstDecoder, Pictures) {
    let (sender, shown) = pictures();
    let decoder = GstDecoder::new(description, sender).expect("decoder");
    (decoder, shown)
}

/// Waits until `done` returns true.
///
/// # Panics
///
/// Panics after [`PATIENCE`].
fn wait_until(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "the pipeline did not get there");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Returns the next picture.
fn next(shown: &Pictures) -> Picture {
    let mut picture = None;
    wait_until(|| {
        picture = shown.take();
        picture.is_some()
    });
    picture.expect("picture")
}

/// Pushes the configuration and one picture to `decoder`, as the phone sends
/// them, and returns the picture that comes out.
fn one_picture(decoder: &mut GstDecoder, shown: &Pictures) -> Picture {
    let starts: Vec<usize> = (0..STREAM.len() - 3)
        .filter(|&at| STREAM[at..].starts_with(&[0, 0, 1]))
        .collect();
    // Types 1 to 5 of a NAL unit hold picture data.
    let first = starts
        .iter()
        .position(|&at| (1..=5).contains(&(STREAM[at + 3] & 0x1f)))
        .expect("picture");
    let start = |index: usize| starts[index] - usize::from(STREAM[starts[index] - 1] == 0);
    decoder
        .decode(&STREAM[..start(first)])
        .expect("configuration");
    decoder
        .decode(&STREAM[start(first)..start(first + 1)])
        .expect("picture");
    next(shown)
}

/// The default decoder gives the whole picture of the stream in planar YUV.
///
/// Test case: TC-430
/// Verifies: F-08
#[test]
fn the_stream_is_decoded_to_pictures() {
    let (mut decoder, shown) = decoder(None);
    decoder.decode(STREAM).expect("decode");
    let picture = next(&shown);
    assert_eq!((picture.width, picture.height), (800, 480));
    let [y, u, v] = &picture.planes;
    let [y_stride, u_stride, v_stride] = picture.strides;
    assert_eq!(
        (y.len(), u.len(), v.len()),
        (y_stride * 480, u_stride * 240, v_stride * 240)
    );
    assert!(y[0] < DARK, "{}", y[0]);
    assert_eq!(decoder.check(), Ok(()));
}

/// One picture comes out without waiting for the next one, so that a screen
/// that stops changing is shown as it is.
///
/// Test case: TC-214
/// Verifies: F-08, Q-02
#[test]
fn one_picture_is_shown_at_once() {
    let (mut decoder, shown) = decoder(None);
    one_picture(&mut decoder, &shown);
}

/// The hardware decoder of a Raspberry Pi 4B gives one picture without waiting
/// for the next, too. Run it on the board with `-- --ignored`; the run is
/// recorded as manual test TC-912, because a skipped test cannot be traced.
#[test]
#[ignore = "needs v4l2h264dec, which a Raspberry Pi 4B has"]
fn one_picture_is_shown_at_once_by_the_pi_decoder() {
    let (mut decoder, shown) = decoder(Some("v4l2h264dec"));
    one_picture(&mut decoder, &shown);
}

/// An error of the decoder ends the stream; a reset shows video again.
///
/// Test case: TC-215
/// Verifies: F-07, F-08
#[test]
fn a_bad_stream_can_be_started_again() {
    let (mut decoder, shown) = decoder(None);
    let element = decoder.pipeline().by_name("decoder").expect("decoder");
    gstreamer::element_error!(element, gstreamer::StreamError::Decode, ["bad data"]);
    assert!(decoder.check().is_err());
    decoder.reset().expect("reset");
    assert_eq!(decoder.check(), Ok(()));
    decoder.decode(STREAM).expect("decode");
    next(&shown);
}

/// A description that cannot take the video, or names no element that exists,
/// is refused.
///
/// Test case: TC-257
/// Verifies: F-08, Q-01
#[test]
fn unusable_video_pipeline_is_refused() {
    for description in ["videotestsrc", "avdec_h264 ! no-such-element", ""] {
        let (sender, _shown) = pictures();
        let refused = GstDecoder::new(Some(description), sender).map(drop);
        assert!(refused.is_err(), "{description:?}: {refused:?}");
    }
}

/// A description that shows the video itself, as earlier versions took, is
/// refused with its text.
///
/// Test case: TC-432
/// Verifies: F-08, Q-01
#[test]
fn a_description_that_ends_in_a_sink_is_refused() {
    let description = "avdec_h264 ! videoconvert ! fakesink";
    let (sender, _shown) = pictures();
    let refused = GstDecoder::new(Some(description), sender).map(drop);
    assert!(
        matches!(&refused, Err(reason) if reason.contains(description)),
        "{refused:?}"
    );
}

/// Elements that make their pads while running, such as `decodebin`, can be
/// used, and so can the names that the adapter uses itself.
///
/// Test case: TC-263
/// Verifies: F-08
#[test]
fn a_pipeline_with_late_pads_and_common_names_shows_video() {
    for description in [
        "decodebin",
        "avdec_h264 name=parser ! videoconvert name=source",
    ] {
        let (mut decoder, shown) = decoder(Some(description));
        decoder.decode(STREAM).expect("decode");
        next(&shown);
        assert_eq!(decoder.check(), Ok(()), "{description}");
    }
}

/// A description that cannot be joined to the video is named in the error.
///
/// Test case: TC-264
/// Verifies: F-08, Q-01
#[test]
fn a_link_failure_names_the_pipeline() {
    let description = "audioconvert";
    let (sender, _shown) = pictures();
    let refused = GstDecoder::new(Some(description), sender).map(drop);
    assert!(
        matches!(&refused, Err(reason) if reason.contains(description)),
        "{refused:?}"
    );
}
