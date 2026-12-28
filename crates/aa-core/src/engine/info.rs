//! The media status, navigation and phone status services: what the phone
//! tells about its player, route and calls.
//!
//! Responsibilities: their descriptors and turning their messages into events.
//!
//! Does not own: the data of the events (see `info`), opening channels or
//! encryption (see the engine).
//!
//! Dependencies: the engine, the message bodies and `info`.
//!
//! Constraints: no I/O. Bodies come from the phone and are untrusted. A body
//! that does not decode is reported as not handled: these messages are not
//! proven enough to end a session over.
//!
//! Protocol sources: open-android-auto at `61eab61`, `oaa/media/
//! MediaPlaybackStatusMessage.proto`, `MediaPlaybackMetadataMessage.proto`,
//! `oaa/navigation/NavigationStateMessage.proto`,
//! `NavigationNotificationMessage.proto`, `NavigationTurnEventMessage.proto`
//! and `oaa/control/ChannelDescriptorData.proto`. A phone sent these messages
//! with these field numbers. The calls follow `oaa/phone/
//! PhoneStatusMessage.proto` and `PhoneCallStateEnum.proto`. A phone sent an
//! incoming call and then none (TC-950); the other states are unverified.

use prost::Message as _;

use super::{Engine, Event};
use crate::messages::{
    MediaStatusDescriptor, NavigationDescriptor, NavigationDistanceMessage, NavigationNotification,
    NavigationPosition, NavigationState, PhoneCall, PhoneStatus, PhoneStatusDescriptor,
    PlaybackMetadata, PlaybackStatus, ServiceEntry,
};
use crate::{
    Call, CallState, Distance, DistanceUnit, Guidance, Playback, PlaybackState, ServiceKind, Track,
    Turn,
};

/// The player's state, on the media status channel.
const PLAYBACK_STATUS: u16 = 0x8001;
/// The player's track, on the media status channel.
const PLAYBACK_METADATA: u16 = 0x8003;
/// Whether a route is followed, on the navigation channel.
const NAVIGATION_STATE: u16 = 0x8003;
/// The steps of the route, on the navigation channel.
const NAVIGATION_NOTIFICATION: u16 = 0x8006;
/// The distances, on the navigation channel.
const NAVIGATION_POSITION: u16 = 0x8007;
/// The calls, on the phone status channel.
const CALL_STATUS: u16 = 0x8001;
/// Navigation states that mean a route is followed: active and rerouting.
const NAVIGATION_RUNS: [i32; 2] = [1, 3];
/// Least time between navigation messages that the head unit asks for, in ms.
const NAVIGATION_INTERVAL_MS: i32 = 500;
/// Kind of navigation display without pictures. A phone closed the session
/// when offered kind 1 without picture sizes.
const NAVIGATION_WITHOUT_PICTURES: i32 = 2;

/// Fills the descriptor of a service of this file into `entry`.
pub(super) fn describe(kind: ServiceKind, entry: &mut ServiceEntry) {
    match kind {
        ServiceKind::MediaStatus => entry.media_status = Some(MediaStatusDescriptor {}),
        ServiceKind::Navigation => {
            entry.navigation = Some(NavigationDescriptor {
                minimum_interval_ms: NAVIGATION_INTERVAL_MS,
                kind: NAVIGATION_WITHOUT_PICTURES,
            });
        }
        ServiceKind::PhoneStatus => entry.phone_status = Some(PhoneStatusDescriptor {}),
        _ => {}
    }
}

impl Engine {
    /// Reports what a message of the media status service says.
    ///
    /// Satisfies: F-17, Q-01
    pub(super) fn on_media_status(&mut self, channel: u8, id: u16, body: &[u8]) {
        let event = match id {
            PLAYBACK_STATUS => PlaybackStatus::decode(body).ok().map(playback),
            PLAYBACK_METADATA => PlaybackMetadata::decode(body).ok().map(track),
            _ => None,
        };
        match event {
            Some(event) => self.report(event),
            None => self.ignore(channel, id, body.len()),
        }
    }

    /// Reports what a message of the phone status service says.
    ///
    /// Satisfies: F-17, Q-01
    pub(super) fn on_phone_status(&mut self, channel: u8, id: u16, body: &[u8]) {
        match PhoneStatus::decode(body) {
            Ok(status) if id == CALL_STATUS => {
                let calls = status.calls.into_iter().map(call).collect();
                self.report(Event::CallsChanged { calls });
            }
            _ => self.ignore(channel, id, body.len()),
        }
    }

    /// Reports what a message of the navigation service says.
    ///
    /// Satisfies: F-17, Q-01
    pub(super) fn on_navigation(&mut self, channel: u8, id: u16, body: &[u8]) {
        let event = match id {
            NAVIGATION_STATE => NavigationState::decode(body).ok().map(|message| {
                Some(Event::NavigationChanged {
                    active: NAVIGATION_RUNS.contains(&message.state.unwrap_or(0)),
                })
            }),
            NAVIGATION_NOTIFICATION => NavigationNotification::decode(body).ok().map(next_turn),
            NAVIGATION_POSITION => NavigationPosition::decode(body)
                .ok()
                .map(|message| Some(guidance(message))),
            _ => None,
        };
        match event {
            Some(Some(event)) => self.report(event),
            // Understood, with nothing to tell.
            Some(None) => {}
            None => self.ignore(channel, id, body.len()),
        }
    }
}

/// Returns the call that `message` holds.
fn call(message: PhoneCall) -> Call {
    let state = match message.state {
        Some(1) => CallState::Active,
        Some(2) => CallState::OnHold,
        Some(3) => CallState::Inactive,
        Some(4) => CallState::Incoming,
        Some(5) => CallState::Conferenced,
        Some(6) => CallState::Muted,
        _ => CallState::Unknown,
    };
    Call {
        state,
        seconds: message.seconds.unwrap_or(0),
        number: message.number.unwrap_or_default(),
        name: message.name.unwrap_or_default(),
    }
}

/// Returns the event of the player's state.
fn playback(message: PlaybackStatus) -> Event {
    let state = match message.state {
        Some(1) => PlaybackState::Stopped,
        Some(2) => PlaybackState::Playing,
        Some(3) => PlaybackState::Paused,
        _ => PlaybackState::Unknown,
    };
    Event::PlaybackChanged(Playback {
        state,
        source: message.source.unwrap_or_default(),
        position_s: message.position_s.unwrap_or(0),
    })
}

/// Returns the event of the player's track.
fn track(message: PlaybackMetadata) -> Event {
    Event::TrackChanged(Track {
        title: message.title.unwrap_or_default(),
        artist: message.artist.unwrap_or_default(),
        album: message.album.unwrap_or_default(),
        art: message.art.unwrap_or_default(),
    })
}

/// Returns the event of the first step of the route, if it has one.
fn next_turn(message: NavigationNotification) -> Option<Event> {
    let step = message.steps.into_iter().next()?;
    let maneuver = step.maneuver.and_then(|maneuver| maneuver.kind);
    Some(Event::TurnChanged(Turn {
        maneuver: maneuver.unwrap_or(0),
        instruction: step.instruction.and_then(|i| i.text).unwrap_or_default(),
        roads: step.road_info.map(|info| info.names).unwrap_or_default(),
    }))
}

/// Returns the event of the distances.
fn guidance(message: NavigationPosition) -> Event {
    let turn = message.turn.unwrap_or_default();
    let end = message.destinations.into_iter().next().unwrap_or_default();
    Event::GuidanceChanged(Guidance {
        to_turn: turn.distance.map(distance),
        seconds_to_turn: turn.seconds.unwrap_or(0),
        to_destination: end.distance.map(distance),
        arrival: end.arrival.unwrap_or_default(),
        seconds_to_arrival: end.seconds.unwrap_or(0),
    })
}

/// Returns the distance that `message` holds.
fn distance(message: NavigationDistanceMessage) -> Distance {
    let unit = match message.unit {
        Some(1) => DistanceUnit::Meters,
        // 3 and 5 are the same units with one decimal in the label.
        Some(2 | 3) => DistanceUnit::Kilometers,
        Some(4 | 5) => DistanceUnit::Miles,
        Some(6) => DistanceUnit::Feet,
        Some(7) => DistanceUnit::Yards,
        _ => DistanceUnit::Unknown,
    };
    Distance {
        meters: message.meters.unwrap_or(0),
        label: message.label.unwrap_or_default(),
        unit,
    }
}
