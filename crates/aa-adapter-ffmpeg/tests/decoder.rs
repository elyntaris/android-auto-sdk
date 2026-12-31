//! Tests of the `FFmpeg` decoder.
//!
//! Responsibilities: decoding a stream into pictures, restarting and refusing.
//!
//! Does not own: the window that draws the pictures (see `aa-adapter-sdl`).
//!
//! Dependencies: `FFmpeg`; `aa-fake-phone/data/checkers.h264`, one 800 by 480
//! picture with its configuration.
//!
//! Constraints: no display and no network.

#![cfg(feature = "ffmpeg")]

use aa_adapter_ffmpeg::FfmpegDecoder;
use aa_adapter_sdl::{Decoder, Picture, Pictures, pictures};

/// The configuration and one picture, with start codes.
const STREAM: &[u8] = include_bytes!("../../aa-fake-phone/data/checkers.h264");

/// Returns a decoder and where its pictures arrive.
///
/// # Panics
///
/// Panics if the decoder cannot be made.
fn decoder() -> (FfmpegDecoder, Pictures) {
    let (sender, shown) = pictures();
    (FfmpegDecoder::new(sender).expect("decoder"), shown)
}

/// Returns [`STREAM`] as the phone sends it: the configuration, then the rest.
///
/// # Panics
///
/// Panics if the stream holds no picture.
fn configuration_and_picture() -> (&'static [u8], &'static [u8]) {
    // Types 1 to 5 of a NAL unit hold picture data.
    let at = (0..STREAM.len() - 3)
        .find(|&at| STREAM[at..].starts_with(&[0, 0, 1]) && matches!(STREAM[at + 3] & 0x1F, 1..=5))
        .expect("a picture");
    // The start code may have a leading zero.
    let at = if at > 0 && STREAM[at - 1] == 0 {
        at - 1
    } else {
        at
    };
    STREAM.split_at(at)
}

/// Pushes the configuration and then the picture and returns what comes out.
///
/// # Panics
///
/// Panics if decoding fails or gives no picture.
fn one_picture(decoder: &mut FfmpegDecoder, shown: &Pictures) -> Picture {
    let (configuration, picture) = configuration_and_picture();
    decoder.decode(configuration).expect("configuration alone");
    decoder.decode(picture).expect("picture");
    shown
        .take()
        .expect("shown at once, without the next picture")
}

/// The configuration on its own is no error, and the picture after it comes out
/// at once, in planar YUV.
///
/// Test case: TC-443
/// Verifies: F-08, DS-11
#[test]
fn configuration_alone_then_a_picture_decodes() {
    let (mut decoder, shown) = decoder();
    let picture = one_picture(&mut decoder, &shown);
    assert_eq!((picture.width, picture.height), (800, 480));
    let [y, u, v] = &picture.planes;
    assert_eq!(y.len(), picture.strides[0] * 480);
    assert_eq!(u.len(), picture.strides[1] * 240);
    assert_eq!(v.len(), picture.strides[2] * 240);
}

/// A stream that cannot be decoded is an error, and a reset lets a good one
/// play again.
///
/// Test case: TC-444
/// Verifies: F-07, F-08, Q-01, DS-11
#[test]
fn a_broken_stream_fails_and_reset_recovers() {
    let (mut decoder, shown) = decoder();
    // A picture with no configuration before it, and nonsense inside.
    let broken = [0, 0, 0, 1, 0x65, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
    assert!(decoder.decode(&broken).is_err());
    assert!(shown.take().is_none());
    decoder.reset().expect("reset");
    assert_eq!(one_picture(&mut decoder, &shown).width, 800);
}

/// Returns a NAL unit of `kind` whose payload is `bits`, written as 0 and 1
/// with spaces between fields, and the stop bit.
fn unit(kind: u8, bits: &str) -> Vec<u8> {
    let mut all: Vec<u8> = bits.bytes().filter(|bit| *bit != b' ').collect();
    all.push(b'1');
    let bytes = all.chunks(8).map(|byte| {
        (0..8).fold(0u8, |value, at| {
            (value << 1) | u8::from(byte.get(at) == Some(&b'1'))
        })
    });
    [0, 0, 0, 1, kind].into_iter().chain(bytes).collect()
}

/// A picture far larger than any the phone is asked for is refused before it
/// is allocated.
///
/// Test case: TC-451
/// Verifies: Q-01, Q-02, DS-11
#[test]
fn an_oversized_picture_is_refused() {
    let (mut decoder, shown) = decoder();
    // 512 by 512 macroblocks, 8192 by 8192 pixels, baseline profile.
    let size = "0000000001000000000";
    let parameters = [
        unit(
            0x67,
            &format!("01000010 00000000 00110011 1 1 011 010 0 {size} {size} 1 1 0 0"),
        ),
        unit(0x68, "1 1 0 0 1 1 1 0 00 1 1 1 0 0 0"),
    ]
    .concat();
    let slice = unit(0x65, "1 0001000 1 0000 1 0 0 1");
    assert!(decoder.decode(&parameters).is_ok());
    assert!(decoder.decode(&slice).is_err());
    assert!(shown.take().is_none());
}

/// A reset forgets the configuration, so the picture of the old stream no
/// longer decodes.
///
/// Test case: TC-452
/// Verifies: F-07, DS-11
#[test]
fn reset_forgets_the_configuration() {
    let (mut decoder, shown) = decoder();
    one_picture(&mut decoder, &shown);
    decoder.reset().expect("reset");
    assert!(decoder.decode(configuration_and_picture().1).is_err());
    assert!(shown.take().is_none());
}
