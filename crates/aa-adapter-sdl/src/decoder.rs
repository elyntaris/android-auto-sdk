//! What a video decoder gives the window: the interface and the pictures.
//!
//! Responsibilities: the [`Decoder`] trait, a decoded [`Picture`] and the way
//! it gets to the window.
//!
//! Does not own: decoding (an adapter does) or drawing (see `thread`).
//!
//! Dependencies: std.
//!
//! Constraints: only the newest picture waits to be drawn.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use crate::thread::Command;

/// One decoded picture in planar YUV 4:2:0 (I420), with the margins that the
/// phone draws.
///
/// Plain data; `Send` and `Sync`.
///
/// Satisfies: F-08, DS-11
#[derive(Clone, Debug)]
pub struct Picture {
    /// Width in pixels, even.
    pub width: u32,
    /// Height in pixels, even.
    pub height: u32,
    /// Y, U and V, each with its stride times its rows bytes; U and V have half
    /// the rows of Y.
    pub planes: [Vec<u8>; 3],
    /// Bytes from one row to the next of each plane.
    pub strides: [usize; 3],
}

/// The newest picture that was not drawn yet.
pub(crate) type Slot = Arc<Mutex<Option<Picture>>>;

/// Where a decoder puts its pictures. A picture that was not drawn yet is
/// replaced, so that the window never falls behind.
///
/// `Send`; may be used from the decoder's own threads.
///
/// Satisfies: F-08, Q-02, DS-11
#[derive(Clone, Debug)]
pub struct PictureSender {
    /// Holds the newest picture.
    pub(crate) slot: Slot,
    /// Wakes the thread of the window.
    pub(crate) wake: Sender<Command>,
}

impl PictureSender {
    /// Gives `picture` to the window. Never blocks for longer than it takes to
    /// swap one picture.
    ///
    /// Satisfies: F-08
    pub fn send(&self, picture: Picture) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(picture);
        // The window may be gone, and then nothing is left to wake.
        let _ = self.wake.send(Command::Picture);
    }
}

/// The receiving end of [`pictures`].
///
/// `Send` and `Sync`.
///
/// Satisfies: F-08
#[derive(Debug)]
pub struct Pictures(Slot);

impl Pictures {
    /// Takes the newest picture, if one waits.
    ///
    /// Satisfies: F-08
    #[must_use]
    pub fn take(&self) -> Option<Picture> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Returns a sender whose pictures the caller takes itself, instead of a
/// window: for tests of a decoder, or another way to draw.
///
/// Satisfies: F-08, DS-11
#[must_use]
pub fn pictures() -> (PictureSender, Pictures) {
    let slot = Slot::default();
    // Nothing waits to be woken.
    let (wake, _) = channel();
    let sender = PictureSender {
        slot: Arc::clone(&slot),
        wake,
    };
    (sender, Pictures(slot))
}

/// Decodes the H.264 stream of the phone for the window. It is made and used on
/// the thread of the window, so it need not be `Send`.
///
/// Satisfies: F-08, DS-11
pub trait Decoder {
    /// Takes `data`, the next piece of the stream with start codes, one picture
    /// or the codec configuration. Pictures go to the [`PictureSender`] the
    /// decoder was made with, now or later. Must not block for long: the window
    /// waits.
    ///
    /// # Errors
    ///
    /// The reason, if the stream cannot go on until [`reset`](Self::reset).
    fn decode(&mut self, data: &[u8]) -> Result<(), String>;

    /// Forgets the stream, for a new one.
    ///
    /// # Errors
    ///
    /// The reason, if the decoder cannot start again.
    fn reset(&mut self) -> Result<(), String>;

    /// Returns a failure of the stream found between calls, once.
    ///
    /// # Errors
    ///
    /// As [`decode`](Self::decode).
    fn check(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// Returns how many bytes the decoder holds that it has not decoded.
    fn waiting(&self) -> usize {
        0
    }
}
