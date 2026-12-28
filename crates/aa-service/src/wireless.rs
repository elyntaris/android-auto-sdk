//! The Bluetooth side of a wireless run: a thread that serves the start-up
//! exchange to the phone and calls the phone when it is idle.
//!
//! Responsibilities: the Bluetooth link's life, when to call the phone and when
//! to leave it alone, and opening the TCP listener.
//!
//! Does not own: Bluetooth access (see `aa-adapter-bluez`), the messages of the
//! exchange (see `aa_core::Bootstrap`) or the session (see `aa-runtime`).
//!
//! Dependencies: `aa-adapter-bluez`, `aa-adapter-tcp`, `aa-core`,
//! `aa-platform`, and the `session` module.
//!
//! Constraints: prints neither the password nor the phone's address.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use aa_adapter_bluez::{Address, BluetoothError, Profile};
use aa_core::{Bootstrap, BootstrapEvent, WirelessSetup};
use aa_platform::{Transport, TransportError};

use crate::session::{Signal, Wireless, WirelessLink, read};

/// Pause before the next call to an idle phone, after a call returned or an
/// exchange ended. Choice of this project: long enough for a phone to answer.
///
/// Satisfies: F-13, DS-12
const CALL_INTERVAL: Duration = Duration::from_secs(15);
/// Longest wait of one step, which bounds how late a signal or a stop is seen.
/// Choice of this project.
///
/// Satisfies: F-13, DS-12
const POLL: Duration = Duration::from_millis(200);
/// Longest wait for one frame to be written. Choice of this project.
///
/// Satisfies: F-13, DS-12
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// Bytes read from the Bluetooth link at once. Choice of this project; the
/// frames are far smaller.
///
/// Satisfies: F-13, DS-12
const READ_BYTES: usize = 512;
/// Shortest and longest password that WPA2 takes, in bytes.
///
/// Satisfies: F-13, DS-12
const PASSWORD_BYTES: std::ops::RangeInclusive<usize> = 8..=63;
/// The phone's goodbye reason for a choice of the user (LIVI; unverified).
///
/// Satisfies: F-13, DS-12
const USER_SELECTION: i32 = 1;

/// What the thread needs of Bluetooth; a stand-in in tests.
///
/// Satisfies: F-13, DS-12
trait Radio {
    /// As [`Profile::accept`].
    fn accept(&mut self, timeout: Duration)
    -> Result<Option<(Address, Transport)>, BluetoothError>;
    /// As [`Profile::connect_phone`].
    fn call(&mut self, phone: Address) -> Result<(), BluetoothError>;
    /// As [`Profile::disconnect_phone`].
    fn disconnect(&mut self, phone: Address) -> Result<(), BluetoothError>;
    /// As [`Profile::is_connected`].
    fn connected(&mut self, phone: Address) -> Result<bool, BluetoothError>;
}

impl Radio for Profile {
    /// Takes the next phone connection from the profile.
    fn accept(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<(Address, Transport)>, BluetoothError> {
        Profile::accept(self, timeout)
    }

    /// Asks `BlueZ` to connect the phone.
    fn call(&mut self, phone: Address) -> Result<(), BluetoothError> {
        self.connect_phone(phone)
    }

    /// Asks `BlueZ` to drop the phone.
    fn disconnect(&mut self, phone: Address) -> Result<(), BluetoothError> {
        self.disconnect_phone(phone)
    }

    /// Asks `BlueZ` whether the phone is connected.
    fn connected(&mut self, phone: Address) -> Result<bool, BluetoothError> {
        self.is_connected(phone)
    }
}

/// How far a phone that the user sent away has got.
///
/// Satisfies: F-13, DS-12
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    /// It is still there.
    Here,
    /// It has disconnected, so its next connection ends the hold.
    Gone,
}

/// When to call the phone and whether to answer it.
///
/// Satisfies: F-13, DS-12
#[derive(Default)]
struct Policy {
    /// Set after the user ended a session on the phone.
    hold: Option<Hold>,
    /// Whether a TCP session runs.
    session: bool,
    /// Whether the phone is taken over USB.
    usb: bool,
    /// When the pause before the next call started.
    last_call: Option<Instant>,
}

impl Policy {
    /// A phone connected over TCP.
    ///
    /// Satisfies: F-13, DS-12
    fn session_started(&mut self) {
        self.session = true;
    }

    /// The session ended without the phone's doing.
    ///
    /// Satisfies: F-13, DS-12
    fn session_lost(&mut self) {
        self.session = false;
    }

    /// The phone ended the session, for `reason`.
    ///
    /// Satisfies: F-13, DS-12
    fn phone_said_goodbye(&mut self, reason: i32) {
        self.session = false;
        if reason == USER_SELECTION {
            self.hold = Some(Hold::Here);
        }
    }

    /// Whether the phone has a Bluetooth connection now; leaving and returning
    /// ends a hold.
    ///
    /// Satisfies: F-13, DS-12
    fn phone_connected(&mut self, connected: bool) {
        self.hold = match (self.hold, connected) {
            (Some(Hold::Here), false) => Some(Hold::Gone),
            (Some(Hold::Gone), true) => None,
            (hold, _) => hold,
        };
    }

    /// A call returned or an exchange ended at `now`: the pause before the
    /// next call starts.
    ///
    /// Satisfies: F-13, DS-12
    fn pause(&mut self, now: Instant) {
        self.last_call = Some(now);
    }

    /// Returns whether to call the phone at `now`, and counts it as called.
    ///
    /// Satisfies: F-13, DS-12
    fn should_call(&mut self, now: Instant, exchanging: bool) -> bool {
        let due = self
            .last_call
            .is_none_or(|last| now.saturating_duration_since(last) >= CALL_INTERVAL);
        let call = due && !exchanging && !self.session && self.may_accept();
        if call {
            self.last_call = Some(now);
        }
        call
    }

    /// Returns whether a phone that opens the link is answered.
    ///
    /// Satisfies: F-13, DS-12
    fn may_accept(&self) -> bool {
        self.hold.is_none() && !self.usb
    }

    /// The phone is taken over USB, or no longer, and then can be called at
    /// once.
    ///
    /// Satisfies: F-07, F-13
    fn usb(&mut self, in_use: bool) {
        if self.usb && !in_use {
            self.last_call = None;
        }
        self.usb = in_use;
    }

    /// The phone was unplugged, which ends a hold.
    ///
    /// Satisfies: F-07, F-13
    fn unplugged(&mut self) {
        self.hold = None;
        self.last_call = None;
    }
}

/// The thread's state.
///
/// Satisfies: F-13, DS-12
struct Worker<R> {
    /// Bluetooth.
    radio: R,
    /// What each phone is told.
    setup: WirelessSetup,
    /// The phone to call, if one was named.
    phone: Option<Address>,
    /// The last phone that was answered outside a session: the one a hold
    /// watches.
    answered: Option<Address>,
    /// When to call and answer.
    policy: Policy,
    /// The exchange and its link, while there is one.
    exchange: Option<(Bootstrap, Transport)>,
    /// What the session does.
    signals: Receiver<Signal>,
}

impl<R: Radio> Worker<R> {
    /// Returns a worker that has done nothing yet. `phone` is the one to call.
    ///
    /// Satisfies: F-13, DS-12
    fn new(
        radio: R,
        setup: WirelessSetup,
        phone: Option<Address>,
        signals: Receiver<Signal>,
    ) -> Self {
        Self {
            radio,
            setup,
            phone,
            answered: None,
            policy: Policy::default(),
            exchange: None,
            signals,
        }
    }

    /// Does one turn at `now`: takes the session's signals and a new phone,
    /// moves the exchange along, or calls the phone. Waits at most about
    /// [`POLL`], but for as long as `BlueZ` takes to call a phone.
    ///
    /// # Errors
    ///
    /// Why Bluetooth cannot be used any more.
    ///
    /// Satisfies: F-13, DS-12
    fn step(&mut self, now: Instant) -> Result<(), BluetoothError> {
        self.take_signals(now);
        if self.policy.hold.is_some()
            && let Some(phone) = self.answered
        {
            let connected = self.radio.connected(phone)?;
            self.policy.phone_connected(connected);
        }
        // A new connection replaces the old one.
        let wait = if self.exchange.is_some() {
            Duration::ZERO
        } else {
            POLL
        };
        if let Some((phone, link)) = self.radio.accept(wait)? {
            self.answer(phone, link, now);
        }
        if self.exchange.is_some() {
            self.serve(now);
        } else if let Some(phone) = self.phone
            && self.policy.should_call(now, false)
        {
            let called = self.radio.call(phone);
            // A call can block for longer than the pause.
            self.policy.pause(Instant::now());
            if called.is_err() {
                // Without the reason, which can quote the phone's address.
                complain!("cannot call the phone");
            }
        }
        Ok(())
    }

    /// Acts on what the session reported since the last turn. A lost or ended
    /// session takes the Bluetooth link with it.
    ///
    /// Satisfies: F-13, DS-12
    fn take_signals(&mut self, now: Instant) {
        let had_usb = self.policy.usb;
        while let Ok(signal) = self.signals.try_recv() {
            match signal {
                Signal::Connected => {
                    self.policy.session_started();
                    if let Some((bootstrap, _)) = &mut self.exchange {
                        bootstrap.tcp_connected();
                    }
                }
                Signal::Lost => {
                    self.policy.session_lost();
                    self.end_exchange(now);
                }
                Signal::Goodbye(reason) => {
                    self.policy.phone_said_goodbye(reason);
                    self.end_exchange(now);
                }
                Signal::Usb(in_use) => {
                    // First, so that unplugging clears the pause this starts.
                    if in_use {
                        self.end_exchange(now);
                    }
                    self.policy.usb(in_use);
                }
                Signal::Unplugged => self.policy.unplugged(),
            }
        }
        // shortcut(#92): calling a phone that is still connected does not start
        // wireless Android Auto, so its Bluetooth is dropped first, calls with
        // it. Only a named phone, which can be called back.
        if had_usb
            && !self.policy.usb
            && self.policy.hold.is_none()
            && let Some(phone) = self.phone
            && self.radio.disconnect(phone).is_err()
        {
            // Without the reason, which can quote the phone's address.
            complain!("cannot disconnect the phone");
        }
    }

    /// Starts an exchange with a phone that opened `link`, or closes the link
    /// if the phone is being left alone.
    ///
    /// Satisfies: F-13, DS-12
    fn answer(&mut self, phone: Address, link: Transport, now: Instant) {
        if !self.policy.may_accept() {
            return;
        }
        say!("a phone opened the Bluetooth link");
        let mut bootstrap = Bootstrap::new(self.setup.clone(), now);
        if self.policy.session {
            // No second TCP connection will come, so none is waited for.
            bootstrap.tcp_connected();
        } else {
            self.answered = Some(phone);
        }
        self.exchange = Some((bootstrap, link));
    }

    /// Moves bytes of the exchange and drops it when it or the link ends.
    ///
    /// Satisfies: F-13, DS-12
    fn serve(&mut self, now: Instant) {
        let Some((bootstrap, link)) = &mut self.exchange else {
            return;
        };
        if let Err(reason) = pump(bootstrap, link, now) {
            complain!("wireless start-up: {reason}");
            self.end_exchange(now);
        }
    }

    /// Drops the exchange and its link, if there is one.
    ///
    /// Satisfies: F-13, DS-12
    fn end_exchange(&mut self, now: Instant) {
        if self.exchange.take().is_some() {
            self.policy.pause(now);
        }
    }
}

/// Sends what `bootstrap` has to send, then reads for at most [`POLL`].
///
/// # Errors
///
/// Why the exchange is over, in words.
///
/// Satisfies: F-13, DS-12
fn pump(bootstrap: &mut Bootstrap, link: &mut Transport, now: Instant) -> Result<(), String> {
    bootstrap.tick(now);
    while let Some(event) = bootstrap.poll_event() {
        match event {
            BootstrapEvent::CredentialsSent => say!("network sent to the phone"),
            BootstrapEvent::Failed(error) => return Err(error.to_string()),
            _ => {}
        }
    }
    while let Some(frame) = bootstrap.poll_transmit() {
        link.writer
            .write_all(&frame, WRITE_TIMEOUT)
            .map_err(|error| error.to_string())?;
    }
    let mut buf = [0; READ_BYTES];
    match link.reader.read(&mut buf, POLL) {
        Ok(len) => bootstrap.receive(&buf[..len], now),
        Err(TransportError::Timeout) => {}
        Err(error) => return Err(format!("the Bluetooth link ended: {error}")),
    }
    Ok(())
}

/// Returns the password in the content of its file, without the line end.
///
/// # Errors
///
/// A message if it is not 8 to 63 bytes of text.
///
/// Satisfies: F-13, DS-12
fn password(content: &[u8]) -> Result<String, String> {
    let wrong = || "the password file must hold 8 to 63 bytes of text".to_owned();
    let text = std::str::from_utf8(content).map_err(|_| wrong())?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    if PASSWORD_BYTES.contains(&text.len()) {
        Ok(text.to_owned())
    } else {
        Err(wrong())
    }
}

/// Listens on `address`, offers the Bluetooth profile and starts the thread,
/// which runs until `stop` is true and sets it if Bluetooth fails.
///
/// # Errors
///
/// A message for the user if the password file, an address of `options`, the
/// listener or Bluetooth cannot be used.
///
/// Satisfies: F-13, DS-12
pub(crate) fn start(
    address: std::net::SocketAddr,
    options: &Wireless,
    stop: Arc<AtomicBool>,
) -> Result<WirelessLink, String> {
    let password = password(&read(&options.password_file)?)?;
    let bssid: Address = options
        .bssid
        .parse()
        .map_err(|error| format!("--wifi-bssid: {error}"))?;
    let phone: Option<Address> = options
        .phone
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|error| format!("--bt-phone: {error}"))?;
    let listener = aa_adapter_tcp::listen(address)
        .map_err(|error| format!("cannot listen on {address}: {error}; is the access point up?"))?;
    let setup = WirelessSetup::new(&options.ssid, password, bssid.to_string(), address);
    let profile = aa_adapter_bluez::register().map_err(|error| error.to_string())?;
    let (signals, received) = mpsc::channel();
    let (failed, failure) = mpsc::channel();
    let worker = Worker::new(profile, setup, phone, received);
    // Not joined: a call to a phone can block for long, and the registration
    // ends with the process.
    thread::spawn(move || run(worker, &stop, &failed));
    Ok(WirelessLink {
        listener,
        signals,
        failure,
    })
}

/// Turns the worker until `stop` is true or Bluetooth fails.
///
/// Satisfies: F-13, DS-12
fn run(mut worker: Worker<Profile>, stop: &AtomicBool, failed: &Sender<String>) {
    while !stop.load(Ordering::Relaxed) {
        if let Err(error) = worker.step(Instant::now()) {
            // The receiver is gone only when the program is ending.
            let _ = failed.send(error.to_string());
            stop.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    //! Tests of the Bluetooth side of a wireless run, with a stand-in for the
    //! radio; no Bluetooth, network or phone.

    use std::collections::VecDeque;
    use std::io::Read;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// The phone's address in every test.
    const PHONE: &str = "00:11:22:33:44:55";

    /// What the stand-in radio will give and was asked to do.
    #[derive(Default)]
    struct State {
        /// Phones it was asked to disconnect.
        dropped: Vec<Address>,
        /// Links that wait to be accepted.
        links: VecDeque<Transport>,
        /// Times the phone was called.
        calls: u32,
        /// Whether the phone is connected.
        connected: bool,
        /// Phones that were asked about, in order.
        asked: Vec<Address>,
        /// How long a call blocks.
        call_takes: Duration,
        /// Address of the next link, instead of [`PHONE`].
        other: Option<Address>,
    }

    /// A radio whose state the test shares.
    #[derive(Clone, Default)]
    struct FakeRadio(Arc<Mutex<State>>);

    impl Radio for FakeRadio {
        /// Gives the next waiting link at once.
        fn accept(&mut self, _: Duration) -> Result<Option<(Address, Transport)>, BluetoothError> {
            let mut state = self.0.lock().expect("state");
            let phone = state
                .other
                .unwrap_or_else(|| PHONE.parse().expect("address"));
            Ok(state.links.pop_front().map(|link| (phone, link)))
        }

        /// Counts the call, and blocks as long as the test set.
        fn call(&mut self, _: Address) -> Result<(), BluetoothError> {
            let takes = {
                let mut state = self.0.lock().expect("state");
                state.calls += 1;
                state.call_takes
            };
            thread::sleep(takes);
            Ok(())
        }

        /// Records whom it was asked to drop.
        fn disconnect(&mut self, phone: Address) -> Result<(), BluetoothError> {
            self.0.lock().expect("state").dropped.push(phone);
            Ok(())
        }

        /// Returns what the test set.
        fn connected(&mut self, phone: Address) -> Result<bool, BluetoothError> {
            let mut state = self.0.lock().expect("state");
            state.asked.push(phone);
            Ok(state.connected)
        }
    }

    /// Returns a link for the radio and the phone's end of it.
    fn link() -> (Transport, UnixStream) {
        let (near, far) = UnixStream::pair().expect("socket pair");
        far.set_read_timeout(Some(Duration::from_millis(500)))
            .expect("timeout");
        let link = aa_adapter_bluez::transport(OwnedFd::from(near)).expect("a socket");
        (link, far)
    }

    /// Returns a worker over `radio`, and where to send its signals.
    fn worker(radio: &FakeRadio, phone: Option<&str>) -> (Worker<FakeRadio>, Sender<Signal>) {
        let (signals, received) = mpsc::channel();
        let setup = WirelessSetup::new(
            "net",
            "secret12",
            "AA:BB:CC:DD:EE:FF",
            "10.42.0.1:5288".parse().expect("endpoint"),
        );
        let phone = phone.map(|text| text.parse().expect("address"));
        (Worker::new(radio.clone(), setup, phone, received), signals)
    }

    /// Returns whether the phone's end sees the link closed, after what was
    /// sent on it.
    fn closed(mut phone: &UnixStream) -> bool {
        let mut buf = [0; 256];
        loop {
            match phone.read(&mut buf) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }

    /// Test case: TC-329
    /// Verifies: F-13
    #[test]
    fn the_password_file_is_trimmed_of_its_newline() {
        for text in ["secret12", "secret12\n", "secret12\r\n"] {
            assert_eq!(password(text.as_bytes()).as_deref(), Ok("secret12"));
        }
        assert_eq!(password(b" spaced  \n").as_deref(), Ok(" spaced  "));
    }

    /// WPA2 takes 8 to 63 bytes.
    ///
    /// Test case: TC-330
    /// Verifies: F-13
    #[test]
    fn a_password_outside_8_to_63_bytes_is_rejected() {
        for bad in [&b"seven77"[..], &[b'x'; 64], b"", &[0xFF; 8]] {
            let error = password(bad).expect_err("rejected");
            assert!(error.contains("8 to 63"), "{error}");
        }
        assert!(password(&[b'x'; 63]).is_ok());
    }

    /// Test case: TC-331
    /// Verifies: F-13
    #[test]
    fn calls_are_fifteen_seconds_apart() {
        let now = Instant::now();
        let mut policy = Policy::default();
        assert!(policy.should_call(now, false));
        assert!(!policy.should_call(now + Duration::from_millis(14_999), false));
        assert!(policy.should_call(now + Duration::from_secs(15), false));
    }

    /// Test case: TC-332
    /// Verifies: F-13
    #[test]
    fn no_call_while_an_exchange_or_a_session_runs() {
        let now = Instant::now();
        let mut policy = Policy::default();
        assert!(!policy.should_call(now, true));
        policy.session_started();
        assert!(!policy.should_call(now, false));
        policy.session_lost();
        assert!(policy.should_call(now, false));
    }

    /// A phone on which the user ended the session is left alone until it has
    /// gone and come back.
    ///
    /// Test case: TC-333
    /// Verifies: F-13
    #[test]
    fn a_user_goodbye_holds_until_the_phone_leaves_and_returns() {
        let now = Instant::now();
        let mut policy = Policy::default();
        policy.phone_said_goodbye(1);
        policy.phone_connected(true);
        assert!(!policy.may_accept() && !policy.should_call(now, false));
        policy.phone_connected(false);
        assert!(!policy.may_accept() && !policy.should_call(now, false));
        policy.phone_connected(true);
        assert!(policy.may_accept() && policy.should_call(now, false));
    }

    /// Only the user's own choice holds; a lost link or another reason does
    /// not.
    ///
    /// Test case: TC-334
    /// Verifies: F-13
    #[test]
    fn a_lost_session_does_not_hold() {
        let mut policy = Policy::default();
        policy.session_lost();
        assert!(policy.may_accept());
        policy.phone_said_goodbye(2);
        assert!(policy.may_accept());
    }

    /// The exchange starts on a new link, and the link ends with the session.
    ///
    /// Test case: TC-335
    /// Verifies: F-13
    #[test]
    fn a_link_is_served_until_the_session_is_lost() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, None);
        let (link, mut phone) = link();
        radio.0.lock().expect("state").links.push_back(link);
        let now = Instant::now();
        worker.step(now).expect("radio works");
        worker.step(now).expect("radio works");
        let mut request = [0; 8];
        phone.read_exact(&mut request).expect("version request");
        assert_eq!(request, [0, 4, 0, 4, 0x08, 6, 0x10, 0]);
        signals.send(Signal::Connected).expect("worker listens");
        worker.step(now).expect("radio works");
        signals.send(Signal::Lost).expect("worker listens");
        worker.step(now).expect("radio works");
        assert!(closed(&phone));
    }

    /// After the user ended the session, a phone that opens the link again is
    /// turned away.
    ///
    /// Test case: TC-336
    /// Verifies: F-13
    #[test]
    fn a_held_phone_is_turned_away() {
        let radio = FakeRadio::default();
        radio.0.lock().expect("state").connected = true;
        let (mut worker, signals) = worker(&radio, Some(PHONE));
        signals.send(Signal::Goodbye(1)).expect("worker listens");
        let now = Instant::now();
        worker.step(now).expect("radio works");
        let (link, phone) = link();
        radio.0.lock().expect("state").links.push_back(link);
        worker.step(now).expect("radio works");
        assert!(closed(&phone));
    }

    /// Test case: TC-337
    /// Verifies: F-13
    #[test]
    fn an_idle_worker_calls_the_known_phone_only() {
        for (phone, expected) in [(Some(PHONE), 1), (None, 0)] {
            let radio = FakeRadio::default();
            let (mut worker, _signals) = worker(&radio, phone);
            worker.step(Instant::now()).expect("radio works");
            assert_eq!(radio.0.lock().expect("state").calls, expected);
        }
    }

    /// A phone that reopens the link while its session runs is not timed out:
    /// no second TCP connection will come.
    ///
    /// Test case: TC-338
    /// Verifies: F-13
    #[test]
    fn a_link_reopened_during_a_session_stays() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, None);
        signals.send(Signal::Connected).expect("worker listens");
        let now = Instant::now();
        worker.step(now).expect("radio works");
        let (link, phone) = link();
        radio.0.lock().expect("state").links.push_back(link);
        worker.step(now).expect("radio works");
        worker
            .step(now + Duration::from_secs(31))
            .expect("radio works");
        assert!(!closed(&phone));
    }

    /// The hold watches the phone that had the session, which need not be the
    /// one named for calls, and not one that was turned away.
    ///
    /// Test case: TC-339
    /// Verifies: F-13
    #[test]
    fn a_hold_watches_the_phone_that_was_answered() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, Some(PHONE));
        let answered: Address = "66:77:88:99:AA:BB".parse().expect("address");
        let turned_away: Address = "CC:CC:CC:CC:CC:CC".parse().expect("address");
        let now = Instant::now();
        let (first, _keep) = link();
        {
            let mut state = radio.0.lock().expect("state");
            state.other = Some(answered);
            state.connected = true;
            state.links.push_back(first);
        }
        worker.step(now).expect("radio works");
        signals.send(Signal::Goodbye(1)).expect("worker listens");
        worker.step(now).expect("radio works");
        let (second, _keep_too) = link();
        {
            let mut state = radio.0.lock().expect("state");
            state.other = Some(turned_away);
            state.links.push_back(second);
        }
        worker.step(now).expect("radio works");
        worker.step(now).expect("radio works");
        assert_eq!(radio.0.lock().expect("state").asked.last(), Some(&answered));
    }

    /// A call to an absent phone blocks for long, so the pause starts when it
    /// returns.
    ///
    /// Test case: TC-341
    /// Verifies: F-13
    #[test]
    fn the_pause_starts_when_a_call_returns() {
        let radio = FakeRadio::default();
        radio.0.lock().expect("state").call_takes = Duration::from_millis(50);
        let (mut worker, _signals) = worker(&radio, Some(PHONE));
        let now = Instant::now();
        for after in [Duration::ZERO, CALL_INTERVAL] {
            worker.step(now + after).expect("radio works");
        }
        assert_eq!(radio.0.lock().expect("state").calls, 1);
    }

    /// The phone is not called right after an exchange that failed.
    ///
    /// Test case: TC-342
    /// Verifies: F-13
    #[test]
    fn no_call_right_after_an_exchange_ends() {
        let radio = FakeRadio::default();
        let (mut worker, _signals) = worker(&radio, Some(PHONE));
        let (link, phone) = link();
        drop(phone);
        radio.0.lock().expect("state").links.push_back(link);
        let now = Instant::now();
        worker.step(now).expect("radio works");
        worker
            .step(now + Duration::from_secs(1))
            .expect("radio works");
        assert_eq!(radio.0.lock().expect("state").calls, 0);
        worker.step(now + CALL_INTERVAL).expect("radio works");
        assert_eq!(radio.0.lock().expect("state").calls, 1);
    }

    /// While the phone is on USB, wireless is refused.
    ///
    /// Test case: TC-345
    /// Verifies: F-07, F-13
    #[test]
    fn a_phone_on_usb_is_neither_answered_nor_called() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, Some(PHONE));
        let now = Instant::now();
        let (open, phone) = link();
        radio.0.lock().expect("state").links.push_back(open);
        worker.step(now).expect("radio works");
        signals.send(Signal::Usb(true)).expect("worker listens");
        worker.step(now).expect("radio works");
        assert!(closed(&phone));
        let (next, phone) = link();
        radio.0.lock().expect("state").links.push_back(next);
        worker.step(now + CALL_INTERVAL * 2).expect("radio works");
        assert!(closed(&phone));
        assert_eq!(radio.0.lock().expect("state").calls, 0);
    }

    /// Test case: TC-346
    /// Verifies: F-07, F-13
    #[test]
    fn unplugging_brings_wireless_back_at_once() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, Some(PHONE));
        let now = Instant::now();
        worker.step(now).expect("radio works");
        signals.send(Signal::Usb(true)).expect("worker listens");
        worker.step(now).expect("radio works");
        signals.send(Signal::Usb(false)).expect("worker listens");
        worker.step(now).expect("radio works");
        assert_eq!(radio.0.lock().expect("state").calls, 2);
        let (back, phone) = link();
        radio.0.lock().expect("state").links.push_back(back);
        worker.step(now).expect("radio works");
        assert!(!closed(&phone));
    }

    /// Ending Android Auto over USB must not leave wireless blocked after the
    /// cable is out.
    ///
    /// Test case: TC-347
    /// Verifies: F-07, F-13
    #[test]
    fn unplugging_ends_a_goodbye_hold() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, None);
        let now = Instant::now();
        for signal in [
            Signal::Usb(true),
            Signal::Goodbye(1),
            Signal::Usb(false),
            Signal::Unplugged,
        ] {
            signals.send(signal).expect("worker listens");
        }
        let (back, phone) = link();
        radio.0.lock().expect("state").links.push_back(back);
        worker.step(now).expect("radio works");
        assert!(!closed(&phone));
    }

    /// USB being given up with the cable in must not undo the user's choice.
    ///
    /// Test case: TC-356
    /// Verifies: F-13
    #[test]
    fn giving_usb_up_keeps_a_goodbye_hold() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, None);
        for signal in [Signal::Usb(true), Signal::Goodbye(1), Signal::Usb(false)] {
            signals.send(signal).expect("worker listens");
        }
        let (back, phone) = link();
        radio.0.lock().expect("state").links.push_back(back);
        worker.step(Instant::now()).expect("radio works");
        assert!(closed(&phone));
    }

    /// A call to a phone that is still connected starts nothing, so the
    /// connection is dropped first.
    ///
    /// Test case: TC-358
    /// Verifies: F-07, F-13
    #[test]
    fn leaving_usb_reconnects_the_phone() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, Some(PHONE));
        let now = Instant::now();
        signals.send(Signal::Usb(true)).expect("worker listens");
        worker.step(now).expect("radio works");
        assert!(radio.0.lock().expect("state").dropped.is_empty());
        signals.send(Signal::Usb(false)).expect("worker listens");
        worker.step(now).expect("radio works");
        worker.step(now).expect("radio works");
        let state = radio.0.lock().expect("state");
        assert_eq!(state.dropped, [PHONE.parse().expect("address")]);
        assert_eq!(state.calls, 1);
    }

    /// Test case: TC-359
    /// Verifies: F-13
    #[test]
    fn a_phone_that_the_user_sent_away_is_not_reconnected() {
        let radio = FakeRadio::default();
        let (mut worker, signals) = worker(&radio, Some(PHONE));
        for signal in [Signal::Usb(true), Signal::Goodbye(1), Signal::Usb(false)] {
            signals.send(signal).expect("worker listens");
        }
        worker.step(Instant::now()).expect("radio works");
        assert!(radio.0.lock().expect("state").dropped.is_empty());
    }
}
