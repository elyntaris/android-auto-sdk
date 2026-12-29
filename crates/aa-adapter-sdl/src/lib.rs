//! `aa-adapter-sdl`: turns the events of a head unit window into touches and
//! keys.
//!
//! Responsibilities: which fingers and keys are down and what each event means.
//!
//! Does not own: the window (see `aa-adapter-gstreamer`), the protocol (see
//! `aa-core`) or the session.
//!
//! Dependencies: `aa-core`, `aa-platform`.
//!
//! Constraints: no I/O and no system library.

#![forbid(unsafe_code)]

mod keys;
mod tracker;

pub use keys::{KeyTracker, WINDOW_KEYS};
pub use tracker::{PointerEvent, TouchTracker};
