//! The head unit as a service that another application shows.
//!
//! Responsibilities: opening it, and giving the phone the video only while the
//! client wants it.
//!
//! Does not own: the connection of the client (see `aa-adapter-websocket`).
//!
//! Dependencies: `aa-adapter-websocket`, `aa-core`, and `Screen` of the `session`
//! module.
//!
//! Constraints: the focus logic is pure; the caller supplies the time.

use std::path::Path;
use std::time::{Duration, Instant};

use aa_adapter_websocket::{WebScreen, write_token};
use aa_core::{Event, Interruption};

use crate::session::Screen;

/// How long the video is taken from the phone before it is given back, so that
/// the phone sees both. It restarted within this in a trial on two machines.
const RESTART_PAUSE: Duration = Duration::from_millis(500);

impl Screen for WebScreen {
    /// Tells the client.
    fn publish(&mut self, event: &Event) {
        Self::publish(self, event);
    }

    /// Returns what the client wants.
    fn video_wanted(&mut self) -> Option<(u64, bool)> {
        Some(Self::video_wanted(self))
    }

    /// Returns the next word of the client.
    #[allow(
        clippy::option_option,
        reason = "nothing to say differs from: return the focus"
    )]
    fn poll_focus(&mut self) -> Option<Option<Interruption>> {
        Self::poll_focus(self)
    }
}

/// Opens the service on loopback `port` for a picture of `size` pixels, with a
/// new token in `token_file`.
///
/// # Errors
///
/// A message for the user if the token cannot be written or the port is taken.
///
/// Satisfies: F-19
pub(crate) fn open(port: u16, token_file: &str, size: (u16, u16)) -> Result<WebScreen, String> {
    let token = write_token(Path::new(token_file)).map_err(|error| error.to_string())?;
    WebScreen::bind(port, &token, size).map_err(|error| error.to_string())
}

/// Says who has the video, as the client's wishes come.
///
/// Satisfies: F-19, F-08, DS-14
#[derive(Default)]
pub(crate) struct VideoFocus {
    /// The last request for the video that was seen.
    generation: u64,
    /// Until when the video is kept from the phone for a new request.
    restarting: Option<Instant>,
}

impl VideoFocus {
    /// Returns whether the phone has the video at `now`, given how often it was
    /// asked for and whether it is wanted.
    pub(crate) fn projected(&mut self, (generation, wanted): (u64, bool), now: Instant) -> bool {
        if generation != self.generation {
            self.generation = generation;
            self.restarting = Some(now + RESTART_PAUSE);
        }
        self.restarting = self.restarting.filter(|until| now < *until);
        wanted && self.restarting.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new request for the video takes it from the phone for a moment, so
    /// that the phone starts it anew.
    ///
    /// Test case: TC-407
    /// Verifies: F-19, F-08
    #[test]
    fn each_request_restarts_the_video() {
        let mut focus = VideoFocus::default();
        let start = Instant::now();
        let later = |ms| start + Duration::from_millis(ms);
        assert!(!focus.projected((0, false), start));
        assert!(!focus.projected((1, true), start));
        assert!(!focus.projected((1, true), later(499)));
        assert!(focus.projected((1, true), later(500)));
        assert!(focus.projected((1, true), later(600)));
        assert!(!focus.projected((2, true), later(700)));
        assert!(focus.projected((2, true), later(1200)));
        assert!(!focus.projected((2, false), later(1300)));
    }
}
