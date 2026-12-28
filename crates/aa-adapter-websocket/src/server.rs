//! The server of the client that shows the head unit.
//!
//! Responsibilities: admitting one client at a time on loopback, sending it
//! pictures and news, taking its requests, letting go of what it held when it
//! goes, and serving the web component and its demo page.
//!
//! Does not own: the wording of the messages (see `protocol`), what the video
//! focus and the audio focus do, or sound.
//!
//! Dependencies: `aa-core`, `aa-platform`, `tungstenite`, the files
//! in `web/` and the standard library.
//!
//! Constraints: blocking I/O on its own threads; the calls of [`WebScreen`] do
//! not block on the client. Every queue is bounded. No line is logged.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use aa_core::{Event, Interruption, Key, TouchAction};
use aa_platform::{KeySample, KeySource, TouchSample, TouchSource, VideoError, VideoOutput};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::protocol::{self, KEY_PICTURE, PROTOCOL_VERSION, Request};

/// Time a connection has to send its handshake and token. Project default.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest wait for a message before the queue of the client is sent.
const READ_SLICE: Duration = Duration::from_millis(5);
/// Longest wait for the client to take a message before it is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
/// Longest message of a client, in bytes. A touch of every finger is far
/// shorter.
const MAX_MESSAGE_BYTES: usize = 64 * 1024;
/// Longest HTTP request that is looked at, in bytes. A browser sends the
/// cookies of every server of this machine with it.
const MAX_REQUEST_BYTES: usize = 16 * 1024;
/// Most messages that wait for the client; one more drops it.
const MAX_WAITING_MESSAGES: usize = 120;
/// Most touches, keys and focus words that wait to be taken. A move past it is
/// dropped; anything else past twice as many drops the client.
const MAX_WAITING_INPUT: usize = 256;
/// Most connections that have not yet named the token; one more closes the
/// oldest.
const MAX_PENDING: usize = 16;
/// Most messages sent to the client before its requests are read again.
const SENDS_A_TURN: usize = 4;
/// Close frame of a client that another replaces: code 4000, without a reason.
const REPLACED_FRAME: [u8; 4] = [0x88, 2, 0x0f, 0xa0];
/// The demo page.
const DEMO_PAGE: &str = include_str!("../web/demo.html");
/// The web component.
const COMPONENT: &str = include_str!("../web/android-auto.js");
/// Pause after a connection could not be accepted.
const ACCEPT_RETRY_DELAY: Duration = Duration::from_secs(1);
/// Bytes of randomness in a token.
const TOKEN_BYTES: usize = 16;

/// Why the server cannot be set up.
///
/// Satisfies: F-19
#[derive(Debug)]
#[non_exhaustive]
pub enum WebError {
    /// The port cannot be listened on.
    Listen(io::Error),
    /// There is no usable token: it is empty, or cannot be made or written.
    Token(io::Error),
}

impl fmt::Display for WebError {
    /// Writes what failed and why.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Listen(error) => write!(f, "cannot listen for a client: {error}"),
            Self::Token(error) => write!(f, "no usable token: {error}"),
        }
    }
}

impl std::error::Error for WebError {}

/// Writes a new random token of 32 hexadecimal digits to `path`, in a file that
/// only its user can read and write, and returns it. A file that is there is
/// replaced.
///
/// # Errors
///
/// [`WebError::Token`] if no random bytes can be read or the file cannot be
/// written.
///
/// # Examples
///
/// ```no_run
/// let token = aa_adapter_websocket::write_token("/run/user/1000/aa-token".as_ref())?;
/// # Ok::<(), aa_adapter_websocket::WebError>(())
/// ```
///
/// Satisfies: F-19, Q-04
pub fn write_token(path: &Path) -> Result<String, WebError> {
    let write = || -> io::Result<String> {
        let mut bytes = [0; TOKEN_BYTES];
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        let token = format!("{:032x}", u128::from_be_bytes(bytes));
        // A file that is there would keep its mode, and a link its target.
        match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(token.as_bytes())?;
        Ok(token)
    };
    write().map_err(WebError::Token)
}

/// The admitted client, as the head unit sees it.
struct Client {
    /// Tells it apart from the clients before it.
    number: u64,
    /// What waits to be sent to it.
    queue: SyncSender<Message>,
    /// Its connection, to close it at once.
    stream: TcpStream,
    /// Whether it shows the video.
    visible: bool,
    /// Whether it waits for a key picture, without which it cannot decode.
    needs_key: bool,
    /// What it holds down.
    held: Held,
}

/// What a client holds down, which nobody else would let go.
#[derive(Default)]
struct Held {
    /// Its last touch.
    touch: Option<TouchSample>,
    /// Its keys that are down.
    keys: Vec<Key>,
    /// Whether it took the audio focus and did not return it.
    focus: bool,
}

/// The requests that wait for the head unit.
#[derive(Default)]
struct Input {
    /// Fingers on the picture.
    touches: VecDeque<TouchSample>,
    /// Keys and knob turns.
    keys: VecDeque<KeySample>,
    /// Words about the audio focus.
    focus: VecDeque<Option<Interruption>>,
}

/// What the threads of the server and the head unit share.
#[derive(Default)]
struct Shared {
    /// The admitted client, if there is one.
    client: Option<Client>,
    /// Clients admitted so far.
    admitted: u64,
    /// How often the video was asked for: by a new client or by showing again.
    generation: u64,
    /// Whether a phone session is up; without one input is dropped.
    in_session: bool,
    /// The last news of each kind that still holds, for the next client.
    news: BTreeMap<&'static str, String>,
    /// The last codec configuration of the phone.
    config: Vec<u8>,
    /// What waits for the head unit.
    input: Input,
}

impl Shared {
    /// Queues `message` for the client, and drops a client that does not take
    /// its messages.
    fn send(&mut self, message: Message) {
        if let Some(client) = &self.client
            && client.queue.try_send(message).is_err()
        {
            self.drop_client();
        }
    }

    /// Returns the client if it still is number `number`.
    fn client(&mut self, number: u64) -> Option<&mut Client> {
        self.client
            .as_mut()
            .filter(|client| client.number == number)
    }

    /// Closes the connection of the client and lets go of what it holds, before
    /// any input of another.
    fn drop_client(&mut self) {
        let Some(mut client) = self.client.take() else {
            return;
        };
        // It may be closed already.
        let _ = client.stream.shutdown(Shutdown::Both);
        client.held.let_go(&mut self.input);
    }

    /// Takes a request of client `number`. Returns `None` if its connection
    /// must end: it was replaced, greets again or floods.
    fn take(&mut self, number: u64, request: Request) -> Option<()> {
        let in_session = self.in_session;
        let client = self.client.as_mut().filter(|c| c.number == number)?;
        match request {
            Request::Hello { .. } => return None,
            Request::Show(visible) => {
                let shows_again = visible && !client.visible;
                client.visible = visible;
                client.needs_key |= shows_again;
                self.generation += u64::from(shows_again);
            }
            // Nobody would take it, and it would be out of date later.
            _ if !in_session => {}
            Request::Touch(sample) => {
                let is_move = sample.action == TouchAction::Move;
                if is_move && self.input.touches.len() >= MAX_WAITING_INPUT {
                    return Some(());
                }
                push_bounded(&mut self.input.touches, sample.clone())?;
                client.held.touch = Some(sample);
            }
            Request::Key(sample) => {
                push_bounded(&mut self.input.keys, sample)?;
                if let KeySample::Key { key, down } = sample {
                    client.held.keys.retain(|held| *held != key);
                    if down {
                        client.held.keys.push(key);
                    }
                }
            }
            Request::Focus(how) => {
                push_bounded(&mut self.input.focus, how)?;
                client.held.focus = how.is_some();
            }
        }
        Some(())
    }
}

/// Adds `item` unless twice [`MAX_WAITING_INPUT`] already wait.
fn push_bounded<T>(queue: &mut VecDeque<T>, item: T) -> Option<()> {
    (queue.len() < 2 * MAX_WAITING_INPUT).then(|| queue.push_back(item))
}

/// What every connection is served with.
#[derive(Clone)]
struct Server {
    /// Shared with the head unit.
    shared: Arc<Mutex<Shared>>,
    /// The connections that have not yet named the token, the oldest first.
    pending: Arc<Mutex<VecDeque<(u64, TcpStream)>>>,
    /// The secret that admits.
    token: Arc<str>,
    /// Width and height of the picture, in pixels.
    size: (u16, u16),
}

/// Returns the shared state. A thread that panicked leaves it usable.
fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The screen of a head unit that another process on this machine shows: video
/// goes to it, and touches and keys come from it.
///
/// # Thread safety
///
/// `Send`, not `Sync`. No call waits for the client.
///
/// # Examples
///
/// ```no_run
/// use aa_adapter_websocket::{WebScreen, write_token};
///
/// let token = write_token("/run/user/1000/aa-token".as_ref())?;
/// let mut screen = WebScreen::bind(8765, &token, (800, 480))?;
/// let (generation, wanted) = screen.video_wanted();
/// # Ok::<(), aa_adapter_websocket::WebError>(())
/// ```
///
/// Satisfies: F-19, F-08, F-09, F-14, DS-14
pub struct WebScreen {
    /// Shared with the threads of the connections.
    shared: Arc<Mutex<Shared>>,
    /// Where the server listens.
    address: SocketAddr,
}

impl WebScreen {
    /// Listens on loopback `port`, any free one if 0, for a client that names
    /// `token`. The picture is `size` pixels. Starts a thread that runs as long
    /// as the program.
    ///
    /// # Errors
    ///
    /// [`WebError::Token`] if `token` is empty, [`WebError::Listen`] if the
    /// port cannot be listened on.
    ///
    /// # Panics
    ///
    /// If the operating system cannot start a thread.
    ///
    /// Satisfies: F-19
    pub fn bind(port: u16, token: &str, size: (u16, u16)) -> Result<Self, WebError> {
        if token.is_empty() {
            return Err(WebError::Token(io::ErrorKind::InvalidInput.into()));
        }
        Self::serve_on(listen(port)?, token, size)
    }

    /// As [`bind`](Self::bind), with a new token written to `token_file` as
    /// [`write_token`] does, but only once the port is this program's: one that
    /// is taken leaves the file of whoever has it.
    ///
    /// # Errors
    ///
    /// [`WebError::Listen`] if the port cannot be listened on,
    /// [`WebError::Token`] if the token cannot be made or written.
    ///
    /// # Panics
    ///
    /// If the operating system cannot start a thread.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use aa_adapter_websocket::WebScreen;
    ///
    /// let file = std::path::Path::new("/run/user/1000/aa.token");
    /// let screen = WebScreen::open(8765, file, (800, 480));
    /// ```
    ///
    /// # Thread safety
    ///
    /// Two programs must not write the same file.
    ///
    /// Satisfies: F-19
    pub fn open(port: u16, token_file: &Path, size: (u16, u16)) -> Result<Self, WebError> {
        let listener = listen(port)?;
        Self::serve_on(listener, &write_token(token_file)?, size)
    }

    /// Serves `listener` to who names `token`, on a thread of its own.
    ///
    /// # Errors
    ///
    /// [`WebError::Listen`] if the address of `listener` cannot be read.
    ///
    /// # Panics
    ///
    /// If the operating system cannot start a thread.
    fn serve_on(listener: TcpListener, token: &str, size: (u16, u16)) -> Result<Self, WebError> {
        let address = listener.local_addr().map_err(WebError::Listen)?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        lock(&shared).news.extend(protocol::news(&Event::Closed(
            aa_core::CloseReason::LocalShutdown,
        )));
        let server = Server {
            shared: Arc::clone(&shared),
            pending: Arc::default(),
            token: token.into(),
            size,
        };
        thread::spawn(move || accept(&listener, &server));
        Ok(Self { shared, address })
    }

    /// Returns the address the server listens on.
    ///
    /// Satisfies: F-19
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Tells the client of `event` if it is news for it, and keeps what still
    /// holds for the next client.
    ///
    /// Satisfies: F-19, F-17
    pub fn publish(&mut self, event: &Event) {
        let Some((kind, json)) = protocol::news(event) else {
            return;
        };
        let mut shared = lock(&self.shared);
        match event {
            Event::ServicesAdvertised => shared.in_session = true,
            // Nothing of a session holds after it.
            Event::Closed(_) => {
                shared.in_session = false;
                shared.news.clear();
                shared.input = Input::default();
                if let Some(client) = &mut shared.client {
                    client.held = Held::default();
                }
            }
            Event::NavigationChanged { active: false } => {
                shared.news.remove("turn");
                shared.news.remove("guidance");
            }
            _ => {}
        }
        shared.news.insert(kind, json.clone());
        shared.send(Message::text(json));
    }

    /// Returns how often the video was asked for, which a new client and a
    /// client that shows it again do, and whether it is wanted now.
    ///
    /// Satisfies: F-19, F-08
    #[must_use]
    pub fn video_wanted(&mut self) -> (u64, bool) {
        let shared = lock(&self.shared);
        let wanted = shared.client.as_ref().is_some_and(|client| client.visible);
        (shared.generation, wanted)
    }

    /// Returns the next audio focus word of the client: what to take the focus
    /// for, or `Some(None)` to return it.
    ///
    /// Satisfies: F-19, F-11
    pub fn poll_focus(&mut self) -> Option<Option<Interruption>> {
        lock(&self.shared).input.focus.pop_front()
    }
}

impl VideoOutput for WebScreen {
    /// Does nothing: each client starts at a key picture of its own, and the
    /// codec configuration stays until the phone sends another.
    ///
    /// # Errors
    ///
    /// None.
    ///
    /// Satisfies: F-19, F-08
    fn restart(&mut self) -> Result<(), VideoError> {
        Ok(())
    }

    /// Queues `data` for a client that shows the video. A codec configuration
    /// is kept and goes with the next key picture.
    ///
    /// # Errors
    ///
    /// None: a client that does not keep up is dropped.
    ///
    /// Satisfies: F-19, F-08
    fn push(&mut self, data: &[u8], _timestamp_us: Option<u64>) -> Result<(), VideoError> {
        let mut shared = lock(&self.shared);
        let Some(message) = protocol::picture(data, &shared.config) else {
            shared.config = data.to_vec();
            return Ok(());
        };
        let key = message.first() == Some(&KEY_PICTURE);
        match &mut shared.client {
            Some(client) if client.visible && (key || !client.needs_key) => {
                client.needs_key = false;
            }
            _ => return Ok(()),
        }
        shared.send(Message::binary(message));
        Ok(())
    }

    /// Returns `Ok`: a client that goes is no failure of the screen.
    ///
    /// # Errors
    ///
    /// None.
    ///
    /// Satisfies: F-19
    fn check(&mut self) -> Result<(), VideoError> {
        Ok(())
    }
}

impl TouchSource for WebScreen {
    /// Returns the next touch of the client.
    ///
    /// Satisfies: F-19, F-09
    fn poll_touch(&mut self) -> Option<TouchSample> {
        lock(&self.shared).input.touches.pop_front()
    }

    /// Drops the touches that wait.
    ///
    /// Satisfies: F-19, F-09
    fn reset_touch(&mut self) {
        lock(&self.shared).input.touches.clear();
    }
}

impl KeySource for WebScreen {
    /// Returns the next key or knob turn of the client.
    ///
    /// Satisfies: F-19, F-14
    fn poll_key(&mut self) -> Option<KeySample> {
        lock(&self.shared).input.keys.pop_front()
    }

    /// Drops the keys that wait.
    ///
    /// Satisfies: F-19, F-14
    fn reset_keys(&mut self) {
        lock(&self.shared).input.keys.clear();
    }
}

/// Listens on loopback `port`, any free one if 0.
///
/// # Errors
///
/// [`WebError::Listen`] if the port cannot be listened on.
fn listen(port: u16) -> Result<TcpListener, WebError> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(WebError::Listen)
}

/// Returns whether the headers of `request`, in lower case, ask for a
/// WebSocket. HTTP allows any spacing after the colon.
fn asks_for_websocket(request: &[u8]) -> bool {
    request.split(|byte| *byte == b'\n').any(|line| {
        line.strip_prefix(b"upgrade:")
            .is_some_and(|value| value.trim_ascii() == b"websocket")
    })
}

/// Serves each connection of `listener` on a thread of its own.
fn accept(listener: &TcpListener, server: &Server) {
    for (number, stream) in (0..).zip(listener.incoming()) {
        // Such as no free file descriptor: wait rather than spin.
        let Ok((stream, handle)) = stream.and_then(|s| s.try_clone().map(|h| (s, h))) else {
            thread::sleep(ACCEPT_RETRY_DELAY);
            continue;
        };
        {
            let mut pending = server
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // The oldest of a full list is the least likely to greet.
            if pending.len() >= MAX_PENDING
                && let Some((_, oldest)) = pending.pop_front()
            {
                let _ = oldest.shutdown(Shutdown::Both);
            }
            pending.push_back((number, handle));
        }
        let server = server.clone();
        // Without a thread the connection is dropped, which closes it, and the
        // next one is still accepted.
        let _ = thread::Builder::new().spawn(move || {
            // A connection that fails is closed; there is nobody to tell.
            let _ = serve(stream, number, &server);
            forget(&server, number);
        });
    }
}

/// Takes connection `number` off the list of those that have not greeted.
fn forget(server: &Server, number: u64) {
    let mut pending = server
        .pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    pending.retain(|(other, _)| *other != number);
}

/// A connection that must finish by a time until that time is lifted, so that
/// one that sends a byte now and then ends too.
struct Timed {
    /// The connection.
    stream: TcpStream,
    /// When reading fails; `None` once the client is admitted.
    deadline: Option<Instant>,
}

impl Read for Timed {
    /// Reads, failing with `TimedOut` from the deadline on.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buf)
    }
}

impl Write for Timed {
    /// Writes to the connection.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    /// Flushes the connection.
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// Returns whether the request on `stream` asks for a WebSocket, without taking
/// it from the stream, or `None` if no whole request arrives by `deadline` or
/// `wanted` turns false.
fn upgrades(stream: &TcpStream, deadline: Instant, wanted: impl Fn() -> bool) -> Option<bool> {
    let mut buf = [0; MAX_REQUEST_BYTES];
    stream.set_read_timeout(Some(HELLO_TIMEOUT)).ok()?;
    loop {
        let len = stream.peek(&mut buf).ok()?;
        let request = buf[..len].to_ascii_lowercase();
        if request.windows(4).any(|end| end == b"\r\n\r\n") {
            return Some(asks_for_websocket(&request));
        }
        // What an evicted connection sent can be read although it is shut down.
        if len == 0 || len == buf.len() || Instant::now() >= deadline || !wanted() {
            return None;
        }
        // `peek` returns at once while the same bytes wait.
        thread::sleep(READ_SLICE);
    }
}

/// Answers a request for anything but a WebSocket: the demo page, the web
/// component or nothing.
fn answer(mut stream: TcpStream) {
    let mut buf = [0; MAX_REQUEST_BYTES];
    // Taken first, or closing would reset the connection before the answer.
    let Ok(len) = stream.read(&mut buf) else {
        return;
    };
    let line = buf[..len]
        .split(|byte| *byte == b'\r')
        .next()
        .unwrap_or_default();
    let (status, kind, body) = match line {
        b"GET / HTTP/1.1" => ("200 OK", "text/html", DEMO_PAGE),
        b"GET /android-auto.js HTTP/1.1" => ("200 OK", "text/javascript", COMPONENT),
        _ => ("404 Not Found", "text/plain", ""),
    };
    // Any origin may load them: they hold no secret.
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\n\
         Content-Length: {}\r\nAccess-Control-Allow-Origin: *\r\n\
         Cache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    // A client that is gone cannot be told.
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body.as_bytes()));
}

/// Serves connection `number` until it ends.
fn serve(stream: TcpStream, number: u64, server: &Server) -> Option<()> {
    let mut socket = greet(stream, number, server)?;
    forget(server, number);
    let handle = socket.get_ref().stream.try_clone().ok()?;
    let (client, queue) = admit(server, handle);
    exchange(&mut socket, server, client, &queue);
    let mut shared = lock(&server.shared);
    if shared.client(client).is_some() {
        shared.drop_client();
    }
    Some(())
}

/// Returns the WebSocket of connection `number` once it has named the token, or
/// `None` if it is not one, does not in time or is evicted.
fn greet(stream: TcpStream, number: u64, server: &Server) -> Option<WebSocket<Timed>> {
    let deadline = Instant::now() + HELLO_TIMEOUT;
    stream.set_write_timeout(Some(WRITE_TIMEOUT)).ok()?;
    stream.set_nodelay(true).ok()?;
    let wanted = || {
        let pending = server
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        pending.iter().any(|(other, _)| *other == number)
    };
    if !upgrades(&stream, deadline, wanted)? {
        answer(stream);
        return None;
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let timed = Timed {
        stream,
        deadline: Some(deadline),
    };
    let mut socket = tungstenite::accept_with_config(timed, Some(config)).ok()?;
    let first = socket.read().ok()?;
    let request = protocol::parse(first.to_text().ok()?, server.size)?;
    if !matches!(request, Request::Hello { token } if same(&token, &server.token)) {
        return None;
    }
    socket.get_mut().deadline = None;
    socket
        .get_ref()
        .stream
        .set_read_timeout(Some(READ_SLICE))
        .ok()?;
    Some(socket)
}

/// Returns whether `a` and `b` are equal, in a time that does not tell how much
/// of them is.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Makes the connection of `stream` the client in place of the one before it,
/// and queues the greeting and the news that hold. Returns its number and its
/// queue.
fn admit(server: &Server, stream: TcpStream) -> (u64, Receiver<Message>) {
    let (queue, waiting) = sync_channel(MAX_WAITING_MESSAGES);
    let mut shared = lock(&server.shared);
    if let Some(mut old) = shared.client.as_ref().map(|client| &client.stream) {
        // Not waited for, as the lock is held; it is shut down next anyway.
        let _ = old.set_nonblocking(true);
        // So that it does not come back and replace this one. A frame that its
        // thread is writing may spoil this; then it does, once.
        let _ = old.write_all(&REPLACED_FRAME);
    }
    shared.drop_client();
    shared.admitted += 1;
    shared.generation += 1;
    let number = shared.admitted;
    shared.client = Some(Client {
        number,
        queue,
        stream,
        visible: true,
        needs_key: true,
        held: Held::default(),
    });
    let (width, height) = server.size;
    let greeting = format!(
        r#"{{"type":"hello","version":{PROTOCOL_VERSION},"width":{width},"height":{height}}}"#
    );
    shared.send(Message::text(greeting));
    // The state first, as it says what the rest belongs to.
    let state = shared.news.get("state").cloned();
    let rest = shared.news.iter().filter(|(kind, _)| **kind != "state");
    let news: Vec<String> = state
        .into_iter()
        .chain(rest.map(|(_, json)| json.clone()))
        .collect();
    for json in news {
        shared.send(Message::text(json));
    }
    (number, waiting)
}

/// Sends the queue of client `number` and takes its requests, until it is
/// dropped or the connection ends.
fn exchange(
    socket: &mut WebSocket<Timed>,
    server: &Server,
    number: u64,
    queue: &Receiver<Message>,
) {
    while send_waiting(socket, queue).is_some() {
        let message = match socket.read() {
            Ok(message) => message,
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return,
        };
        let taken = match message {
            Message::Text(text) => protocol::parse(&text, server.size)
                .and_then(|request| lock(&server.shared).take(number, request)),
            Message::Ping(_) | Message::Pong(_) => Some(()),
            _ => None,
        };
        if taken.is_none() {
            return;
        }
    }
}

/// Sends what waits, a few messages at most so that requests are read in
/// between. Returns `None` once the connection is to end.
fn send_waiting(socket: &mut WebSocket<Timed>, queue: &Receiver<Message>) -> Option<()> {
    for _ in 0..SENDS_A_TURN {
        match queue.try_recv() {
            Ok(message) => socket.send(message).ok()?,
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => return None,
        }
    }
    Some(())
}

impl Held {
    /// Returns the audio focus, lifts the fingers, the last one first, and
    /// releases the keys, into `input`. These are few and are added however full it is.
    fn let_go(&mut self, input: &mut Input) {
        if std::mem::take(&mut self.focus) {
            input.focus.push_back(None);
        }
        for key in self.keys.drain(..) {
            input.keys.push_back(KeySample::Key { key, down: false });
        }
        let Some(last) = self.touch.take() else {
            return;
        };
        let mut pointers = last.pointers;
        match last.action {
            TouchAction::Up => return,
            // That finger is gone already.
            TouchAction::PointerUp if last.action_index < pointers.len() => {
                pointers.remove(last.action_index);
            }
            _ => {}
        }
        while !pointers.is_empty() {
            let action = if pointers.len() == 1 {
                TouchAction::Up
            } else {
                TouchAction::PointerUp
            };
            let index = pointers.len() - 1;
            input
                .touches
                .push_back(TouchSample::new(action, index, pointers.clone()));
            pointers.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    //! Tests of what a connection from outside cannot reach. Loopback only.

    use super::*;

    /// A connection that is evicted stops being looked at, although what it
    /// sent can still be read.
    ///
    /// Test case: TC-402
    /// Verifies: F-19, Q-02
    #[test]
    fn an_evicted_connection_is_given_up() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let mut other =
            TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
        let (stream, _) = listener.accept().expect("accept");
        other.write_all(b"GET /").expect("write");
        stream.shutdown(Shutdown::Both).expect("evict");
        let start = Instant::now();
        assert_eq!(upgrades(&stream, start + HELLO_TIMEOUT, || false), None);
        assert!(start.elapsed() < HELLO_TIMEOUT / 2);
    }

    /// A release that does not fit drops the client, and the finger is still
    /// lifted.
    ///
    /// Test case: TC-403
    /// Verifies: F-19, F-09
    #[test]
    fn a_release_that_does_not_fit_is_not_lost() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let stream = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
        let (queue, _waiting) = sync_channel(1);
        let mut shared = Shared {
            in_session: true,
            client: Some(Client {
                number: 1,
                queue,
                stream,
                visible: true,
                needs_key: false,
                held: Held::default(),
            }),
            ..Shared::default()
        };
        let touch = |action| {
            let finger = vec![aa_core::TouchPointer::new(0, 1, 1)];
            Request::Touch(TouchSample::new(action, 0, finger))
        };
        assert!(shared.take(1, touch(TouchAction::Down)).is_some());
        let filler = KeySample::Rotary(1);
        while shared.input.touches.len() < 2 * MAX_WAITING_INPUT {
            let last = shared.input.touches.back().expect("down").clone();
            shared.input.touches.push_back(last);
        }
        shared.input.keys.push_back(filler);
        assert!(shared.take(1, touch(TouchAction::Up)).is_none());
        shared.drop_client();
        let last = shared.input.touches.back().expect("touch");
        assert_eq!(last.action, TouchAction::Up);
    }
}
