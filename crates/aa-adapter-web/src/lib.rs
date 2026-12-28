//! `aa-adapter-web`: lets another application on the same machine show the head
//! unit and control it.
//!
//! Responsibilities: the messages between the head unit and that application.
//!
//! Does not own: the protocol of the phone (see `aa-core`), or sound.
//!
//! Dependencies: `aa-core`, `aa-platform` and `serde_json`.
//!
//! Constraints: what the client sends is untrusted; no `unsafe`.

mod protocol;

pub use protocol::{PROTOCOL_VERSION, Request, news, parse, picture};
