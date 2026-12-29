//! `aa-adapter-gstreamer`: decodes the phone's video for the window of
//! `aa-adapter-sdl`, plays its audio and records for it, through `GStreamer`.
//!
//! Responsibilities: the video decoder, and the audio output and input of
//! [`aa_platform`].
//!
//! Does not own: the window, touch or keys (see `aa-adapter-sdl`), the protocol
//! (see `aa-core`) or the session.
//!
//! Dependencies: `aa-adapter-sdl`, `aa-platform`, and `GStreamer` 1.22 or later,
//! all with the `gstreamer` feature.
//!
//! Constraints: without the feature the crate is empty and needs no system
//! library.

#![forbid(unsafe_code)]

#[cfg(feature = "gstreamer")]
mod audio;
#[cfg(feature = "gstreamer")]
mod decoder;
#[cfg(feature = "gstreamer")]
mod part;

#[cfg(feature = "gstreamer")]
pub use audio::{GstAudioInput, GstAudioOutput};
#[cfg(feature = "gstreamer")]
pub use decoder::GstDecoder;
