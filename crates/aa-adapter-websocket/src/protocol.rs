//! The messages between the head unit and the client that shows it.
//!
//! Responsibilities: reading the client's requests, wording the phone's news as
//! JSON and framing pictures.
//!
//! Does not own: the connection, or what a request does.
//!
//! Dependencies: `aa-core`, `aa-platform` and `serde_json`.
//!
//! Constraints: pure; requests are untrusted. News holds private text.

use std::fmt;

use aa_core::{
    Call, CallState, Distance, DistanceUnit, Event, Interruption, Key, PlaybackState, TouchAction,
    TouchPointer,
};
use aa_platform::{KeySample, TouchSample};
use serde_json::{Value, json};

/// Version of these messages, which the client names in its first one.
pub const PROTOCOL_VERSION: u32 = 1;
/// Bits of an H.264 NAL unit header that hold its type (ITU-T H.264, 7.3.1).
const NAL_TYPE_MASK: u8 = 0x1f;
/// First byte of a message with a key picture.
pub(crate) const KEY_PICTURE: u8 = 1;
/// Most fingers in one touch. Project default: two hands.
const MAX_POINTERS: usize = 10;
/// H.264 NAL unit types (ITU-T H.264 table 7-1): a key picture, and the two
/// parameter sets that make up the codec configuration.
const NAL_KEY_PICTURE: u8 = 5;
/// See [`NAL_KEY_PICTURE`].
const NAL_PARAMETER_SETS: [u8; 2] = [7, 8];

/// What a client asks for.
///
/// # Examples
///
/// ```
/// use aa_adapter_websocket::{Request, parse};
///
/// let request = parse(r#"{"type":"show","video":false}"#, (800, 480));
/// assert_eq!(request, Some(Request::Show(false)));
/// ```
///
/// Satisfies: F-19
#[derive(PartialEq)]
pub enum Request {
    /// The first message, with the secret that admits the client.
    Hello {
        /// The secret; never printed.
        token: String,
    },
    /// Fingers on the picture, in its pixels.
    Touch(TouchSample),
    /// A key or knob of the head unit.
    Key(KeySample),
    /// Show (`true`) or hide the video.
    Show(bool),
    /// Take the audio focus for this, or return it.
    Focus(Option<Interruption>),
}

impl fmt::Debug for Request {
    /// Writes the request without the token.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hello { .. } => f.write_str("Hello"),
            Self::Touch(sample) => f.debug_tuple("Touch").field(sample).finish(),
            Self::Key(sample) => f.debug_tuple("Key").field(sample).finish(),
            Self::Show(visible) => f.debug_tuple("Show").field(visible).finish(),
            Self::Focus(how) => f.debug_tuple("Focus").field(how).finish(),
        }
    }
}

/// Returns the request that the JSON `text` words, or `None` if it is none of
/// this version. Touch positions are brought inside a picture of `size` pixels,
/// both above zero.
///
/// # Examples
///
/// ```
/// assert_eq!(aa_adapter_websocket::parse("{}", (800, 480)), None);
/// ```
///
/// Satisfies: F-19, Q-01
#[must_use]
pub fn parse(text: &str, size: (u16, u16)) -> Option<Request> {
    // `serde_json` bounds the nesting depth; the caller bounds the length.
    let value: Value = serde_json::from_str(text).ok()?;
    Some(match value["type"].as_str()? {
        "hello" if value["version"] == PROTOCOL_VERSION => Request::Hello {
            token: value["token"].as_str()?.to_owned(),
        },
        "touch" => Request::Touch(touch(&value, size)?),
        "key" => Request::Key(KeySample::Key {
            key: key(value["key"].as_str()?)?,
            down: value["down"].as_bool()?,
        }),
        "rotary" => {
            let steps = i32::try_from(value["steps"].as_i64()?).ok()?;
            Request::Key(KeySample::Rotary(steps))
        }
        "show" => Request::Show(value["video"].as_bool()?),
        "focus" => Request::Focus(match value["how"].as_str()? {
            "lower" => Some(Interruption::Lower),
            "pause" => Some(Interruption::Pause),
            "stop" => Some(Interruption::Stop),
            "back" => None,
            _ => return None,
        }),
        _ => return None,
    })
}

/// Returns the touch of `value`: one to [`MAX_POINTERS`] fingers with numbers
/// of their own, and the index of one of them.
fn touch(value: &Value, size: (u16, u16)) -> Option<TouchSample> {
    let action = match value["action"].as_str()? {
        "down" => TouchAction::Down,
        "pointer-down" => TouchAction::PointerDown,
        "move" => TouchAction::Move,
        "pointer-up" => TouchAction::PointerUp,
        "up" => TouchAction::Up,
        _ => return None,
    };
    let list = value["pointers"].as_array()?;
    if list.len() > MAX_POINTERS {
        return None;
    }
    let mut pointers: Vec<TouchPointer> = Vec::with_capacity(list.len());
    for pointer in list {
        let id = u32::try_from(pointer["id"].as_u64()?).ok()?;
        if pointers.iter().any(|other| other.id == id) {
            return None;
        }
        let inside = |v: &Value, size: u16| {
            let v = v.as_i64()?.clamp(0, i64::from(size.saturating_sub(1)));
            u16::try_from(v).ok()
        };
        let x = inside(&pointer["x"], size.0)?;
        let y = inside(&pointer["y"], size.1)?;
        pointers.push(TouchPointer::new(id, x, y));
    }
    let index = usize::try_from(value["index"].as_u64()?).ok()?;
    (index < pointers.len()).then(|| TouchSample::new(action, index, pointers))
}

/// Returns the key that `name` names. The knob has a request of its own.
fn key(name: &str) -> Option<Key> {
    Some(match name {
        "home" => Key::Home,
        "back" => Key::Back,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "select" => Key::Select,
        "play-pause" => Key::PlayPause,
        "next" => Key::Next,
        "previous" => Key::Previous,
        "search" => Key::Search,
        _ => return None,
    })
}

/// Returns the kind of news that `event` is and its JSON, or `None` if the
/// client is not told of it. A client keeps the last of each kind. The `state`
/// is `waiting`, `connected` or `head-unit-screen`.
///
/// # Examples
///
/// ```
/// use aa_core::Event;
///
/// let (kind, json) = aa_adapter_websocket::news(&Event::ServicesAdvertised).expect("news");
/// assert_eq!((kind, json.as_str()), ("state", r#"{"state":"connected","type":"state"}"#));
/// ```
///
/// Satisfies: F-19, F-17
#[must_use]
pub fn news(event: &Event) -> Option<(&'static str, String)> {
    let (kind, mut value) = match event {
        // Video that starts also says that the phone has the screen again.
        Event::ServicesAdvertised | Event::VideoStarted { .. } => {
            ("state", json!({ "state": "connected" }))
        }
        Event::Closed(_) => ("state", json!({ "state": "waiting" })),
        Event::VideoFocusRequested { native, .. } => {
            let state = if *native {
                "head-unit-screen"
            } else {
                "connected"
            };
            ("state", json!({ "state": state }))
        }
        Event::PlaybackChanged(playback) => (
            "playback",
            json!({
                "state": playback_state(playback.state),
                "source": playback.source,
                "positionS": playback.position_s,
            }),
        ),
        Event::TrackChanged(track) => (
            "track",
            json!({ "title": track.title, "artist": track.artist, "album": track.album }),
        ),
        Event::NavigationChanged { active } => ("navigation", json!({ "active": active })),
        Event::TurnChanged(turn) => (
            "turn",
            json!({
                "maneuver": turn.maneuver,
                "instruction": turn.instruction,
                "roads": turn.roads,
            }),
        ),
        Event::GuidanceChanged(guidance) => (
            "guidance",
            json!({
                "toTurn": guidance.to_turn.as_ref().map(distance),
                "secondsToTurn": guidance.seconds_to_turn,
                "toDestination": guidance.to_destination.as_ref().map(distance),
                "arrival": guidance.arrival,
                "secondsToArrival": guidance.seconds_to_arrival,
            }),
        ),
        Event::CallsChanged { calls } => (
            "calls",
            json!({ "calls": calls.iter().map(call).collect::<Vec<_>>() }),
        ),
        _ => return None,
    };
    value["type"] = kind.into();
    Some((kind, value.to_string()))
}

/// Returns the word for `state`.
fn playback_state(state: PlaybackState) -> &'static str {
    match state {
        PlaybackState::Stopped => "stopped",
        PlaybackState::Playing => "playing",
        PlaybackState::Paused => "paused",
        _ => "unknown",
    }
}

/// Returns the JSON of `distance`.
fn distance(distance: &Distance) -> Value {
    let unit = match distance.unit {
        DistanceUnit::Meters => "meters",
        DistanceUnit::Kilometers => "kilometers",
        DistanceUnit::Miles => "miles",
        DistanceUnit::Feet => "feet",
        DistanceUnit::Yards => "yards",
        _ => "unknown",
    };
    json!({ "meters": distance.meters, "label": distance.label, "unit": unit })
}

/// Returns the JSON of `call`.
fn call(call: &Call) -> Value {
    let state = match call.state {
        CallState::Incoming => "incoming",
        CallState::Active => "active",
        CallState::OnHold => "on-hold",
        CallState::Muted => "muted",
        CallState::Conferenced => "conferenced",
        CallState::Inactive => "inactive",
        _ => "unknown",
    };
    json!({ "state": state, "seconds": call.seconds, "number": call.number, "name": call.name })
}

/// Returns the message that carries the H.264 `data`: a byte that is 1 for a
/// key picture, then the data, with `config` in front of a key picture. `None`
/// means that `data` is a codec configuration, which the caller keeps and
/// passes as `config` from then on.
///
/// # Examples
///
/// ```
/// use aa_adapter_websocket::picture;
///
/// // A sequence parameter set is a configuration.
/// assert_eq!(picture(&[0, 0, 1, 0x67], &[]), None);
/// ```
///
/// Satisfies: F-19
#[must_use]
pub fn picture(data: &[u8], config: &[u8]) -> Option<Vec<u8>> {
    // The header of a NAL unit follows its start code.
    let kinds = || {
        data.windows(4)
            .filter(|w| w[..3] == [0, 0, 1])
            .map(|w| w[3] & NAL_TYPE_MASK)
    };
    if kinds().next().is_some() && kinds().all(|kind| NAL_PARAMETER_SETS.contains(&kind)) {
        return None;
    }
    let key = kinds().any(|kind| kind == NAL_KEY_PICTURE);
    let config: &[u8] = if key { config } else { &[] };
    let marker = if key { KEY_PICTURE } else { 0 };
    Some([&[marker][..], config, data].concat())
}
