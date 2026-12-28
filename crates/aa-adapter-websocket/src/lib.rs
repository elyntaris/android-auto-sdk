//! `aa-adapter-websocket`: lets another application on the same machine show the head
//! unit and control it.
//!
//! Responsibilities: the messages between the head unit and that application,
//! the server on loopback that carries them, and the web component in `web/`.
//!
//! Does not own: the protocol of the phone (see `aa-core`), or sound.
//!
//! Dependencies: `aa-core`, `aa-platform`, `serde_json` and `tungstenite`.
//!
//! Constraints: what the client sends is untrusted; Unix only; no `unsafe`.

mod protocol;
mod server;

pub use protocol::{PROTOCOL_VERSION, Request, news, parse, picture};
pub use server::{WebError, WebScreen, write_token};
