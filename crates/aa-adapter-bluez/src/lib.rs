//! `aa-adapter-bluez`: the Bluetooth side of the wireless start-up, over the
//! Linux Bluetooth service (`BlueZ`) on D-Bus.
//!
//! Responsibilities: offering the Android Auto profile, returning each phone
//! connection as a [`Transport`](aa_platform::Transport) and asking `BlueZ`
//! to connect to a known phone.
//!
//! Does not own: pairing, discoverability, the Wi-Fi network or the messages
//! on the link, which `aa_core::Bootstrap` speaks.
//!
//! Dependencies: `aa-platform` and `zbus`.
//!
//! Constraints: Linux with `BlueZ`; blocking calls; no `unsafe` code.

#![forbid(unsafe_code)]

mod link;
mod profile;

pub use link::transport;
pub use profile::{Address, BluetoothError, ParseAddressError, Profile, register};
