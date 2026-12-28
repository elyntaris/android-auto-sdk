//! The wireless start-up exchange: what a head unit and a phone say over
//! Bluetooth so that the phone joins the Wi-Fi network and connects over TCP.
//!
//! Responsibilities: framing of that link, order of its messages, their
//! deadlines and pings.
//!
//! Does not own: the Bluetooth link, the network, the TCP connection or the
//! session that follows on it.
//!
//! Dependencies: `prost`.
//!
//! Constraints: no I/O; time is passed in. Received bytes are untrusted and
//! buffers are bounded. A frame is the body length and the message ID, both
//! `u16` big-endian, then a protobuf body.
//!
//! Protocol source: LIVI at `5fe982f4` (`native/crates/`:
//! `livi-aa/src/wpp.rs`, `livi-helper/src/aa.rs` and
//! `livi-aa-proto/proto/wireless_setup.proto`). This code has not run with a
//! phone. A throwaway probe with one phone saw it
//! answer the version and start requests, ask for the network, join it and
//! connect. Unverified: the connection status message, a negative status, the
//! wait for a missing version response and whether the phone needs pings
//! answered. Based on LIVI by Lasse Heitgres (<https://github.com/f-io/LIVI>).

use std::collections::VecDeque;
use std::fmt;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use prost::Message as _;

/// Message ID: where the phone is to connect, sent by the head unit.
const START_REQUEST: u16 = 1;
/// Message ID: the phone asks for the network.
const INFO_REQUEST: u16 = 2;
/// Message ID: the network, sent by the head unit.
const INFO_RESPONSE: u16 = 3;
/// Message ID: version of this exchange, sent by the head unit.
const VERSION_REQUEST: u16 = 4;
/// Message ID: the phone's answer to the version request.
const VERSION_RESPONSE: u16 = 5;
/// Message ID: the phone reports how joining the network went.
const CONNECTION_STATUS: u16 = 6;
/// Message ID: the phone answers the start request.
const START_RESPONSE: u16 = 7;
/// Message ID: the phone asks whether the head unit is still there.
const PING_REQUEST: u16 = 8;
/// Message ID: the answer, with the body of the request.
const PING_RESPONSE: u16 = 9;

/// Version of this exchange that the head unit states (LIVI, `aa.rs`).
const VERSION: (i32, i32) = (6, 0);
/// Security mode of the network: WPA2 with a pre-shared key (LIVI,
/// `wireless_setup.proto`).
const WPA2_PERSONAL: i32 = 8;
/// Access point type "dynamic" (LIVI, `wireless_setup.proto`), which the probed phone
/// connected with.
const ACCESS_POINT_DYNAMIC: i32 = 1;

/// Bytes of the length and ID before a body.
const HEADER_BYTES: usize = 4;
/// Largest body accepted from the phone, in bytes. The largest the probe saw was 136.
const MAX_BODY_BYTES: usize = 4096;
/// Most frames that wait to be sent; answers beyond it are dropped, so a phone
/// that floods pings cannot grow the queue. Choice of this project: a normal
/// exchange queues at most three frames between two polls.
const MAX_QUEUED_FRAMES: usize = 64;

/// How long the phone has to answer the version request before the head unit
/// goes on without it. Choice of this project: the source waits as long, and the
/// tested phone answered within a second.
const VERSION_WAIT: Duration = Duration::from_secs(10);
/// How long the phone has to ask for the network. Choice of this project,
/// after the source's 30 s limit for the whole exchange.
const INFO_WAIT: Duration = Duration::from_secs(30);
/// How long the phone has to connect over TCP after it has the network. Choice
/// of this project: the tested phone took 17 s.
const TCP_WAIT: Duration = Duration::from_secs(30);

/// The network the phone is to join and where it is to connect.
///
/// Satisfies: F-13, DS-12
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WirelessSetup {
    /// Name of the Wi-Fi network.
    pub ssid: String,
    /// Its WPA2 password. Secret: it is not written by `Debug`.
    pub password: String,
    /// Address of the access point, as `AA:BB:CC:DD:EE:FF`.
    pub bssid: String,
    /// Address and port that the head unit listens on in that network.
    pub endpoint: SocketAddr,
}

impl WirelessSetup {
    /// Returns the network named `ssid` with `password` and access point
    /// `bssid`, in which the head unit listens on `endpoint`. The caller keeps
    /// `ssid` and `password` within what Wi-Fi allows, 32 and 63 bytes.
    ///
    /// Satisfies: F-13, DS-12
    #[must_use]
    pub fn new(
        ssid: impl Into<String>,
        password: impl Into<String>,
        bssid: impl Into<String>,
        endpoint: SocketAddr,
    ) -> Self {
        Self {
            ssid: ssid.into(),
            password: password.into(),
            bssid: bssid.into(),
            endpoint,
        }
    }
}

impl fmt::Debug for WirelessSetup {
    /// Writes every field but the password.
    ///
    /// Satisfies: F-13, DS-12
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WirelessSetup")
            .field("ssid", &self.ssid)
            .field("bssid", &self.bssid)
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

/// What the caller learns from the exchange.
///
/// Satisfies: F-13, DS-12
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BootstrapEvent {
    /// The phone asked for the network and the answer was queued.
    CredentialsSent,
    /// The exchange is over: close the link.
    Failed(BootstrapError),
}

/// Why an exchange failed.
///
/// Satisfies: F-13, DS-12
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BootstrapError {
    /// The phone did not ask for the network, or did not connect, in time.
    Timeout,
    /// The phone reported that it cannot go on.
    Refused {
        /// The phone's status number, negative.
        status: i32,
    },
    /// The phone announced a body over the limit.
    FrameTooLong {
        /// The announced length, in bytes.
        len: usize,
    },
    /// The body of a status message cannot be read.
    BadMessage {
        /// Message ID.
        id: u16,
    },
}

impl fmt::Display for BootstrapError {
    /// Writes the reason in words, with the phone's status number.
    ///
    /// Satisfies: F-13, DS-12
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => f.write_str("the phone did not go on in time"),
            Self::Refused { status } => write!(f, "the phone reports status {status}"),
            Self::FrameTooLong { len } => write!(f, "the phone announced {len} bytes"),
            Self::BadMessage { id } => write!(f, "message {id} of the phone cannot be read"),
        }
    }
}

impl std::error::Error for BootstrapError {}

/// Body of the version request.
#[derive(Clone, PartialEq, prost::Message)]
struct VersionRequest {
    /// Major version.
    #[prost(int32, required, tag = "1")]
    major: i32,
    /// Minor version.
    #[prost(int32, required, tag = "2")]
    minor: i32,
}

/// Body of the start request.
#[derive(Clone, PartialEq, prost::Message)]
struct StartRequest {
    /// IP address to connect to, as text.
    #[prost(string, required, tag = "1")]
    address: String,
    /// TCP port to connect to.
    #[prost(int32, required, tag = "2")]
    port: i32,
}

/// Body of the info response.
#[derive(Clone, PartialEq, prost::Message)]
struct InfoResponse {
    /// Network name.
    #[prost(string, required, tag = "1")]
    ssid: String,
    /// Network password.
    #[prost(string, required, tag = "2")]
    password: String,
    /// Access point address.
    #[prost(string, required, tag = "3")]
    bssid: String,
    /// Security mode.
    #[prost(int32, required, tag = "4")]
    security_mode: i32,
    /// Access point type.
    #[prost(int32, required, tag = "5")]
    access_point_type: i32,
}

/// The status of a connection status message.
#[derive(Clone, PartialEq, prost::Message)]
struct ConnectionStatus {
    /// 0 for success, negative for a failure; absent counts as 0.
    #[prost(int32, optional, tag = "1")]
    status: Option<i32>,
}

/// The status of a start response; its address and port are not needed.
#[derive(Clone, PartialEq, prost::Message)]
struct StartResponse {
    /// As [`ConnectionStatus::status`].
    #[prost(int32, optional, tag = "3")]
    status: Option<i32>,
}

/// One wireless start-up exchange with one phone, over one Bluetooth link.
///
/// Pass received bytes to [`receive`](Self::receive) and time to
/// [`tick`](Self::tick), then send what
/// [`poll_transmit`](Self::poll_transmit) returns and read
/// [`poll_event`](Self::poll_event). Every method is non-blocking.
///
/// ```
/// use std::time::Instant;
/// use aa_core::{Bootstrap, WirelessSetup};
///
/// let endpoint = "10.42.0.1:5288".parse()?;
/// let setup = WirelessSetup::new("car", "from-a-file", "AA:BB:CC:DD:EE:FF", endpoint);
/// let mut bootstrap = Bootstrap::new(setup, Instant::now());
/// assert!(bootstrap.poll_transmit().is_some());
/// # Ok::<(), std::net::AddrParseError>(())
/// ```
///
/// Satisfies: F-13, DS-12
pub struct Bootstrap {
    /// What the phone is told.
    setup: WirelessSetup,
    /// Received bytes that do not make a whole frame yet.
    input: Vec<u8>,
    /// Frames to send.
    transmit: VecDeque<Vec<u8>>,
    /// Events to report.
    events: VecDeque<BootstrapEvent>,
    /// When to stop waiting for the version response, until it is over.
    version_deadline: Option<Instant>,
    /// When the exchange fails: first the wait for the info request, then for
    /// the TCP connection.
    deadline: Option<Instant>,
    /// Whether the info response was queued.
    answered: bool,
    /// Whether the phone has connected over TCP.
    connected: bool,
    /// Whether the exchange failed.
    failed: bool,
}

impl Bootstrap {
    /// Returns an exchange that starts at `now`, with the version request
    /// queued.
    ///
    /// Satisfies: F-13, DS-12
    #[must_use]
    pub fn new(setup: WirelessSetup, now: Instant) -> Self {
        let mut bootstrap = Self {
            setup,
            input: Vec::new(),
            transmit: VecDeque::new(),
            events: VecDeque::new(),
            version_deadline: Some(now + VERSION_WAIT),
            deadline: Some(now + INFO_WAIT),
            answered: false,
            connected: false,
            failed: false,
        };
        let (major, minor) = VERSION;
        bootstrap.queue(
            VERSION_REQUEST,
            &VersionRequest { major, minor }.encode_to_vec(),
        );
        bootstrap
    }

    /// Takes bytes from the link, in any split. Ignored once failed.
    ///
    /// Satisfies: F-13, DS-12
    pub fn receive(&mut self, bytes: &[u8], now: Instant) {
        if self.failed {
            return;
        }
        self.input.extend_from_slice(bytes);
        while let [high, low, id_high, id_low, ..] = self.input[..] {
            let len = usize::from(u16::from_be_bytes([high, low]));
            if len > MAX_BODY_BYTES {
                self.fail(BootstrapError::FrameTooLong { len });
                return;
            }
            if self.input.len() < HEADER_BYTES + len {
                break;
            }
            let body: Vec<u8> = self
                .input
                .drain(..HEADER_BYTES + len)
                .skip(HEADER_BYTES)
                .collect();
            self.message(u16::from_be_bytes([id_high, id_low]), &body, now);
            if self.failed {
                return;
            }
        }
    }

    /// Acts on the deadlines that have passed at `now`.
    ///
    /// Satisfies: F-13, DS-12
    pub fn tick(&mut self, now: Instant) {
        if self
            .version_deadline
            .is_some_and(|deadline| now >= deadline)
        {
            self.start();
        }
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.fail(BootstrapError::Timeout);
        }
    }

    /// Tells the exchange that the phone has connected over TCP, so that the
    /// wait for it ends.
    ///
    /// Satisfies: F-13, DS-12
    pub fn tcp_connected(&mut self) {
        self.connected = true;
        self.deadline = None;
    }

    /// Returns the next frame to send, whole, or `None`.
    ///
    /// Satisfies: F-13, DS-12
    pub fn poll_transmit(&mut self) -> Option<Vec<u8>> {
        self.transmit.pop_front()
    }

    /// Returns the oldest waiting event, or `None`.
    ///
    /// Satisfies: F-13, DS-12
    pub fn poll_event(&mut self) -> Option<BootstrapEvent> {
        self.events.pop_front()
    }

    /// Returns when [`tick`](Self::tick) has to be called at the latest, or
    /// `None` if nothing is due.
    ///
    /// Satisfies: F-13, DS-12
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.version_deadline.into_iter().chain(self.deadline).min()
    }

    /// Acts on one message of the phone; unknown IDs are ignored.
    ///
    /// Satisfies: F-13, DS-12
    fn message(&mut self, id: u16, body: &[u8], now: Instant) {
        match id {
            VERSION_RESPONSE if self.version_deadline.is_some() => self.start(),
            INFO_REQUEST => self.send_network(now),
            CONNECTION_STATUS => {
                self.status(id, &ConnectionStatus::decode(body).map(|m| m.status));
            }
            START_RESPONSE => self.status(id, &StartResponse::decode(body).map(|m| m.status)),
            PING_REQUEST => self.queue(PING_RESPONSE, body),
            _ => {}
        }
    }

    /// Queues the start request, once.
    ///
    /// Satisfies: F-13, DS-12
    fn start(&mut self) {
        self.version_deadline = None;
        let request = StartRequest {
            address: self.setup.endpoint.ip().to_string(),
            port: i32::from(self.setup.endpoint.port()),
        };
        self.queue(START_REQUEST, &request.encode_to_vec());
    }

    /// Queues the info response; the first one starts the wait for TCP.
    ///
    /// Satisfies: F-13, DS-12
    fn send_network(&mut self, now: Instant) {
        let response = InfoResponse {
            ssid: self.setup.ssid.clone(),
            password: self.setup.password.clone(),
            bssid: self.setup.bssid.clone(),
            security_mode: WPA2_PERSONAL,
            access_point_type: ACCESS_POINT_DYNAMIC,
        };
        self.queue(INFO_RESPONSE, &response.encode_to_vec());
        if !self.answered {
            self.answered = true;
            self.deadline = (!self.connected).then(|| now + TCP_WAIT);
            self.events.push_back(BootstrapEvent::CredentialsSent);
        }
    }

    /// Fails on a negative status or on a body that cannot be read.
    ///
    /// Satisfies: F-13, DS-12
    fn status(&mut self, id: u16, status: &Result<Option<i32>, prost::DecodeError>) {
        match status {
            Err(_) => self.fail(BootstrapError::BadMessage { id }),
            &Ok(Some(status)) if status < 0 => self.fail(BootstrapError::Refused { status }),
            Ok(_) => {}
        }
    }

    /// Queues one frame, unless the queue is full. `body` is a message of this
    /// module or a ping of at most [`MAX_BODY_BYTES`], so its length fits.
    ///
    /// Satisfies: F-13, DS-12
    fn queue(&mut self, id: u16, body: &[u8]) {
        let Ok(len) = u16::try_from(body.len()) else {
            return;
        };
        if self.transmit.len() < MAX_QUEUED_FRAMES {
            let frame = [&len.to_be_bytes()[..], &id.to_be_bytes(), body].concat();
            self.transmit.push_back(frame);
        }
    }

    /// Ends the exchange: nothing more is read, sent or waited for.
    ///
    /// Satisfies: F-13, DS-12
    fn fail(&mut self, error: BootstrapError) {
        self.failed = true;
        self.input = Vec::new();
        self.transmit.clear();
        self.version_deadline = None;
        self.deadline = None;
        self.events.push_back(BootstrapEvent::Failed(error));
    }
}
