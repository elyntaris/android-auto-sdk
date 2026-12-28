//! What the phone tells about its player, route and calls, for an application
//! to show on its own displays.
//!
//! Responsibilities: the plain data of the media status, navigation and phone
//! status events.
//!
//! Does not own: decoding the messages (see the engine) or drawing.
//!
//! Dependencies: the standard library.
//!
//! Constraints: the text and pictures come from the phone and are untrusted.
//! `Debug` shows no title, road, instruction, caller or number, so that logs
//! stay private.

use std::fmt;

/// Whether the phone's player runs.
///
/// Satisfies: F-17
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlaybackState {
    /// Stopped.
    Stopped,
    /// Playing.
    Playing,
    /// Paused.
    Paused,
    /// A state that this version does not know, or an error.
    Unknown,
}

/// The state of the phone's player.
///
/// Satisfies: F-17
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Playback {
    /// Whether it plays.
    pub state: PlaybackState,
    /// Name of the playing application, empty if not given.
    pub source: String,
    /// Time played of the track, in seconds.
    pub position_s: u32,
}

/// The track of the phone's player. Every part may be empty.
///
/// Satisfies: F-17
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Track {
    /// Title.
    pub title: String,
    /// Artist.
    pub artist: String,
    /// Album.
    pub album: String,
    /// The cover picture as the phone sends it, an encoded image file.
    pub art: Vec<u8>,
}

impl fmt::Debug for Track {
    /// Writes the lengths only.
    ///
    /// # Errors
    ///
    /// Those of the formatter.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Track")
            .field("title_len", &self.title.len())
            .field("art_len", &self.art.len())
            .finish_non_exhaustive()
    }
}

/// The next turn of the route.
///
/// Satisfies: F-17
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Turn {
    /// What to do, as the number of the phone's manoeuvre list, 0 if unknown.
    /// The design document lists the numbers.
    pub maneuver: u32,
    /// The instruction in words, empty if not given.
    pub instruction: String,
    /// Names of the roads of this step.
    pub roads: Vec<String>,
}

impl fmt::Debug for Turn {
    /// Writes the manoeuvre only.
    ///
    /// # Errors
    ///
    /// Those of the formatter.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Turn")
            .field("maneuver", &self.maneuver)
            .finish_non_exhaustive()
    }
}

/// The unit of a [`Distance`]'s label.
///
/// Satisfies: F-17
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DistanceUnit {
    /// Metres.
    Meters,
    /// Kilometres.
    Kilometers,
    /// Miles.
    Miles,
    /// Feet.
    Feet,
    /// Yards.
    Yards,
    /// A unit that this version does not know.
    Unknown,
}

/// A distance, exact and as the phone words it.
///
/// Satisfies: F-17
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Distance {
    /// The distance in metres.
    pub meters: u64,
    /// The number to show, such as `189`, in `unit`.
    pub label: String,
    /// Unit of `label`.
    pub unit: DistanceUnit,
}

/// How far the next turn and the destination are.
///
/// Satisfies: F-17
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Guidance {
    /// To the next turn.
    pub to_turn: Option<Distance>,
    /// Time to the next turn, in seconds; 0 if not given.
    pub seconds_to_turn: u64,
    /// To the destination; the first one of a route with several.
    pub to_destination: Option<Distance>,
    /// Time of arrival as the phone words it, empty if not given.
    pub arrival: String,
    /// Time to the destination, in seconds; 0 if not given.
    pub seconds_to_arrival: u64,
}

/// What a call does.
///
/// Satisfies: F-17
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CallState {
    /// Ringing, not yet answered.
    Incoming,
    /// Being talked on.
    Active,
    /// On hold.
    OnHold,
    /// Muted.
    Muted,
    /// Part of a conference.
    Conferenced,
    /// Not active.
    Inactive,
    /// A state that this version does not know.
    Unknown,
}

/// One call of the phone.
///
/// Satisfies: F-17
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Call {
    /// What the call does.
    pub state: CallState,
    /// Time since it was answered, in seconds.
    pub seconds: u32,
    /// Number of the other side, empty if not given.
    pub number: String,
    /// Name of the other side, empty if not given.
    pub name: String,
}

impl fmt::Debug for Call {
    /// Writes the state and the time only.
    ///
    /// # Errors
    ///
    /// Those of the formatter.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Call")
            .field("state", &self.state)
            .field("seconds", &self.seconds)
            .finish_non_exhaustive()
    }
}
