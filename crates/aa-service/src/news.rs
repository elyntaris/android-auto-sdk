//! The lines that the application prints about the phone's player, route and
//! calls.
//!
//! Responsibilities: wording each event, once per change.
//!
//! Does not own: printing (see `session`).
//!
//! Dependencies: `aa-core`.
//!
//! Constraints: the text comes from the phone, so it is tamed before it
//! reaches the terminal.

use aa_core::{Distance, Event};

/// Longest line that is printed, in characters; a choice of this application.
const MAX_LINE_CHARS: usize = 200;

/// Longest name or number of a call that is printed, in characters.
const MAX_NAME_CHARS: usize = 40;

/// Words the news of the phone, leaving out what did not change.
#[derive(Debug, Default)]
pub(crate) struct News {
    /// The last line of each kind of news.
    last: [String; 6],
}

impl News {
    /// Returns the line to print for `event`, or `None` if it is no news of
    /// the player, route or calls, or says what the last one of its kind said.
    /// `ServicesAdvertised` forgets the last lines and returns `None`.
    ///
    /// Satisfies: F-17
    pub(crate) fn line(&mut self, event: &Event) -> Option<String> {
        // A new session tells everything again.
        if matches!(event, Event::ServicesAdvertised) {
            self.last = Default::default();
        }
        let (kind, line) = match event {
            Event::PlaybackChanged(playback) => (
                0,
                format!("player: {:?} in {}", playback.state, playback.source),
            ),
            Event::TrackChanged(track) => (
                1,
                format!(
                    "track: {} by {} on {}, cover {} bytes",
                    track.title,
                    track.artist,
                    track.album,
                    track.art.len()
                ),
            ),
            Event::NavigationChanged { active } => {
                let word = if *active { "started" } else { "ended" };
                (2, format!("navigation: {word}"))
            }
            Event::TurnChanged(turn) => (
                3,
                format!(
                    "turn: {} (manoeuvre {}) on {}",
                    turn.instruction,
                    turn.maneuver,
                    turn.roads.join(", ")
                ),
            ),
            Event::GuidanceChanged(guidance) => (
                4,
                format!(
                    "distance: turn in {}, destination in {}, arriving {}",
                    worded(guidance.to_turn.as_ref()),
                    worded(guidance.to_destination.as_ref()),
                    guidance.arrival
                ),
            ),
            Event::CallsChanged { calls } => {
                // Without the time, which moves every second.
                let calls: Vec<_> = calls
                    .iter()
                    .map(|call| {
                        format!(
                            "{:?} {} {}",
                            call.state,
                            short(&call.name),
                            short(&call.number)
                        )
                    })
                    .collect();
                let line = if calls.is_empty() {
                    "none".to_owned()
                } else {
                    calls.join(", ")
                };
                (5, format!("call: {line}"))
            }
            _ => return None,
        };
        let line = tamed(&line);
        if self.last[kind] == line {
            return None;
        }
        self.last[kind].clone_from(&line);
        Some(line)
    }
}

/// Returns `text` as it may be printed: without control characters and the
/// marks that change the writing direction, and cut to [`MAX_LINE_CHARS`].
pub(crate) fn tamed(text: &str) -> String {
    let harmless = |c: &char| {
        !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars().filter(harmless).take(MAX_LINE_CHARS).collect()
}

/// Returns the start of `text`, so that one call cannot push the next one off
/// the line.
pub(crate) fn short(text: &str) -> String {
    text.chars().take(MAX_NAME_CHARS).collect()
}

/// Returns `distance` as the phone words it, or a dash.
fn worded(distance: Option<&Distance>) -> String {
    distance.map_or_else(
        || "-".to_owned(),
        |distance| format!("{} {:?}", distance.label, distance.unit),
    )
}
