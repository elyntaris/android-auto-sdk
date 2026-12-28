//! `aa-core`: the protocol core of the Android Auto receiver SDK.
//!
//! Responsibilities: protocol logic that is independent of OS, `SoC`,
//! transport and GUI. So far: an [`Engine`] that starts a session (version,
//! TLS handshake through [`Tls`], authentication complete, service discovery
//! of a [`HeadUnit`], its channels, ping and goodbye) within [`Limits`], runs
//! the video, touch, sensor, audio, microphone, media status, navigation and
//! phone status services (audio and microphone sound pass through the caller), does framing
//! and reassembly in [`wire`], and runs the wireless start-up over Bluetooth
//! ([`Bootstrap`]).
//!
//! Does not own: I/O, transports, decoding, rendering or hardware policy.
//!
//! Dependencies: `prost`.
//!
//! Constraints: no `unsafe` code.

#![forbid(unsafe_code)]

mod config;
mod engine;
mod error;
mod info;
mod limits;
mod liveness;
mod messages;
mod tls;
mod transmit;
mod vehicle;
mod wireless;

pub mod wire;

pub use config::{
    AudioStream, FrameRate, HeadUnit, Key, MICROPHONE_RATE_HZ, Resolution, Service, ServiceKind,
    TouchConfig, VideoConfig,
};
pub use engine::{
    AudioFocus, CloseReason, Engine, Event, Interruption, SendError, TouchAction, TouchPointer,
};
pub use error::CoreError;
pub use info::{
    Call, CallState, Distance, DistanceUnit, Guidance, Playback, PlaybackState, Track, Turn,
};
pub use limits::Limits;
pub use tls::{Tls, TlsError};
pub use vehicle::{Gear, Location, SensorKind, SensorValue};
pub use wireless::{Bootstrap, BootstrapError, BootstrapEvent, WirelessSetup};
