//! `aa-adapter-gstreamer`: shows the phone's video in a window, reads the
//! touches and keys on it, plays its audio and records for it, through `GStreamer`.
//!
//! Responsibilities: the video output, audio output and input, touch source and key
//! source of [`aa_platform`].
//!
//! Does not own: the protocol (see `aa-core`), the session, or which touch or
//! key a window event means (see `aa-adapter-sdl`, whose trackers this crate
//! re-exports).
//!
//! Dependencies: `aa-adapter-sdl`, `aa-core`, `aa-platform`, and `GStreamer` 1.22 or later with
//! the `gstreamer` feature.
//!
//! Constraints: without the feature the crate holds only [`TouchTracker`] and
//! [`KeyTracker`], and needs no system library.

#![forbid(unsafe_code)]

#[cfg(feature = "gstreamer")]
mod audio;
#[cfg(feature = "gstreamer")]
mod display;
#[cfg(feature = "gstreamer")]
mod part;

pub use aa_adapter_sdl::{KeyTracker, PointerEvent, TouchTracker, WINDOW_KEYS};
#[cfg(feature = "gstreamer")]
pub use audio::{GstAudioInput, GstAudioOutput};
#[cfg(feature = "gstreamer")]
pub use display::GstDisplay;
