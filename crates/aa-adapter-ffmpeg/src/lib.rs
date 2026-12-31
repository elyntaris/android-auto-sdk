//! `aa-adapter-ffmpeg`: decodes the phone's video for the window of
//! `aa-adapter-sdl`, plays its audio and records for it, through `FFmpeg`.
//!
//! Responsibilities: the video decoder, and an audio output and input of
//! [`aa_platform`] on a `PulseAudio` server.
//!
//! Does not own: the window, touch, keys or the window's sound (see
//! `aa-adapter-sdl`), the protocol (see `aa-core`) or the session.
//!
//! Dependencies: `aa-adapter-sdl`, `aa-platform` and `FFmpeg` 7, all with the
//! `ffmpeg` feature.
//!
//! Constraints: without the feature the crate is empty and needs no system
//! library.

#![forbid(unsafe_code)]

#[cfg(feature = "ffmpeg")]
mod audio;
#[cfg(feature = "ffmpeg")]
mod decoder;

#[cfg(feature = "ffmpeg")]
pub use audio::{PulseInput, PulseOutput};
#[cfg(feature = "ffmpeg")]
pub use decoder::FfmpegDecoder;
