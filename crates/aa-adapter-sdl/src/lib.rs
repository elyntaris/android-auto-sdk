//! `aa-adapter-sdl`: the window of a head unit, through SDL2.
//!
//! Responsibilities: showing the pictures of a [`Decoder`], and the video
//! output, touch source and key source of [`aa_platform`] over that window.
//!
//! Does not own: decoding (another adapter does), sound, the protocol (see
//! `aa-core`) or the session.
//!
//! Dependencies: `aa-core`, `aa-platform`, and SDL2 with the `sdl` feature.
//!
//! Constraints: without the feature the crate holds only [`TouchTracker`] and
//! [`KeyTracker`], and needs no system library.

#![forbid(unsafe_code)]

#[cfg(feature = "sdl")]
mod decoder;
#[cfg(feature = "sdl")]
mod display;
mod keys;
#[cfg(feature = "sdl")]
mod thread;
mod tracker;

#[cfg(feature = "sdl")]
pub use decoder::{Decoder, Picture, PictureSender, Pictures, pictures};
#[cfg(feature = "sdl")]
pub use display::{Sdl, SdlDisplay};
pub use keys::{KeyTracker, WINDOW_KEYS};
pub use tracker::{PointerEvent, TouchTracker};
