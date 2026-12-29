//! The `run` command: projection sessions with a phone, over USB, TCP or Wi-Fi.
//!
//! Responsibilities: loading the credentials, connecting, showing the video,
//! playing the audio, sending recorded sound, touches and keys, printing what happens, moving the
//! audio focus as typed or as the screen says, telling the screen what happens,
//! and stopping on an empty line, a signal or a closed window. The screen is the window or
//! the UI service.
//!
//! Does not own: the session and reconnection (see `aa-runtime`), TLS, the
//! transports, the window (see `aa-adapter-sdl`) or the server of the UI
//! service (see `aa-adapter-websocket`).
//!
//! Dependencies: `aa-runtime`, `aa-core`, `aa-tls`, `aa-platform`,
//! `aa-adapter-tcp`, `aa-adapter-usb`, `aa-adapter-websocket`, `signal-hook`, and
//! `aa-adapter-gstreamer` and `aa-adapter-sdl` with the `gstreamer` feature. The `cable` and `pages`
//! modules and, with the `wireless` feature, the `wireless` module.
//!
//! Constraints: prints no key text, message bytes or phone identity. Without a
//! screen the phone is offered no service.

use std::fs;
use std::io::{self, BufRead as _};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use aa_adapter_sdl::WINDOW_KEYS;
use aa_adapter_tcp::Listener;
use aa_adapter_usb::{
    AccessoryIdentity, Bus, NusbBus, Refusals, UsbId, is_accessory, open_accessory,
    open_any_accessory, recover_accessory,
};
use aa_core::{
    AudioStream, CloseReason, Engine, Event, FrameRate, HeadUnit, Interruption, Limits, Resolution,
    Service, TlsError, VideoConfig,
};
#[cfg(feature = "gstreamer")]
use aa_platform::{AudioError, AudioOutput};
use aa_platform::{
    AudioInput, KeySample, KeySource, TouchSource, Transport, TransportError, VideoError,
    VideoOutput,
};
use aa_runtime::{Attempt, Host, Options, Report, run};
use aa_tls::TlsClient;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag;

use crate::cable::Cable;
use crate::news::News;
use crate::pages::{self, VideoFocus};
#[cfg(feature = "gstreamer")]
use crate::sound::Outputs;
use crate::sound::Sound;

/// Longest wait for a TCP connection. Project default.
const TCP_TIMEOUT: Duration = Duration::from_secs(5);
/// How often a wireless session looks for the phone on USB. Choice of this
/// project.
///
/// Satisfies: F-07, F-13
const USB_CHECK: Duration = Duration::from_secs(1);
/// Longest wait for the phone to come back in accessory mode. Project default,
/// not measured.
pub(crate) const USB_TIMEOUT: Duration = Duration::from_secs(10);
/// Channel of the sensor service. The numbers are this application's choice.
const SENSOR_CHANNEL: u8 = 1;
/// Channel of the video service.
const VIDEO_CHANNEL: u8 = 2;
/// Channel of the touch service.
const TOUCH_CHANNEL: u8 = 3;
/// Channel of the media audio output.
const MEDIA_CHANNEL: u8 = 4;
/// Channel of the speech audio output.
const SPEECH_CHANNEL: u8 = 5;
/// Channel of the system audio output.
const SYSTEM_CHANNEL: u8 = 6;
/// Channel of the microphone.
const MICROPHONE_CHANNEL: u8 = 7;
/// Number of the media status service and its channel.
const MEDIA_STATUS_CHANNEL: u8 = 8;
/// Number of the navigation service and its channel.
const NAVIGATION_CHANNEL: u8 = 9;
/// Number of the phone status service and its channel.
const PHONE_STATUS_CHANNEL: u8 = 10;
/// Default size of the video and of the touchscreen: the smallest the phone
/// offers, so that software decoding keeps up.
const RESOLUTION: Resolution = Resolution::R800x480;
/// Size of the video for a portrait screen.
const PORTRAIT_RESOLUTION: Resolution = Resolution::R720x1280;
/// Pixel density given to the phone, in dots per inch. Source: openauto's
/// default in `src/autoapp/Configuration/Configuration.cpp` at `aa90412`.
/// Unverified.
const DENSITY_DPI: u16 = 140;
/// Sessions in a row that the window may fail to keep up with before the
/// program stops, because another one would end the same way. Project default,
/// not measured.
const MAX_SESSIONS_BEHIND: u8 = 3;
/// Video that the window takes for this long without a failure has kept up, so
/// the sessions before it are not counted. Project default, not measured.
const KEPT_UP: Duration = Duration::from_secs(60);
/// Most recorded pieces sent in one turn of the session, so that a microphone
/// that always has more cannot hold it up. Far above what arrives between two
/// turns. Project default.
const MAX_RECORDED_A_TURN: u32 = 100;

/// A window or a UI service: where the video goes and touches and keys come
/// from. The methods of its own are for a screen that another process shows.
pub(crate) trait Screen: VideoOutput + TouchSource + KeySource {
    /// Takes note of what happened.
    fn publish(&mut self, event: &Event) {
        let _ = event;
    }

    /// Returns how often the video was asked for and whether it is wanted, or
    /// `None` for a screen that always shows it.
    fn video_wanted(&mut self) -> Option<(u64, bool)> {
        None
    }

    /// Returns the next word about the audio focus, `Some(None)` to return it.
    #[allow(
        clippy::option_option,
        reason = "nothing to say differs from: return the focus"
    )]
    fn poll_focus(&mut self) -> Option<Option<Interruption>> {
        None
    }
}

#[cfg(feature = "gstreamer")]
impl Screen for aa_adapter_sdl::SdlDisplay {}

/// Where the phone is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Link {
    /// The USB ID of the phone before it enters accessory mode.
    Usb(UsbId),
    /// Whichever phone is on USB.
    AnyUsb,
    /// The address that the phone, or a stand-in for it, listens on.
    Tcp(SocketAddr),
    /// The address to listen on for a phone that was told of it over
    /// Bluetooth.
    Wireless(SocketAddr),
}

/// What a wireless run was told about the network and the phone.
///
/// Satisfies: F-13, DS-12
#[derive(Debug, PartialEq)]
#[cfg_attr(not(feature = "wireless"), allow(dead_code))] // Read only by `wireless`.
pub(crate) struct Wireless {
    /// Name of the Wi-Fi network.
    pub ssid: String,
    /// File with its password.
    pub password_file: PathBuf,
    /// Address of its access point.
    pub bssid: String,
    /// Bluetooth address of the phone to call, if any.
    pub phone: Option<String>,
}

/// What the session tells the Bluetooth thread.
///
/// Satisfies: F-13, DS-12
#[derive(Debug, PartialEq)]
#[cfg_attr(not(feature = "wireless"), allow(dead_code))] // Read only by `wireless`.
pub(crate) enum Signal {
    /// A phone connected over TCP.
    Connected,
    /// The session ended without the phone's doing.
    Lost,
    /// The phone said goodbye, for this reason.
    Goodbye(i32),
    /// Whether the phone is taken over USB, which shuts wireless out.
    Usb(bool),
    /// The phone was unplugged from USB.
    Unplugged,
}

/// What a wireless run connects through.
///
/// Satisfies: F-13, DS-12
pub(crate) struct WirelessLink {
    /// Where the phone connects to.
    pub listener: Listener,
    /// To the Bluetooth thread.
    pub signals: Sender<Signal>,
    /// Why the Bluetooth thread gave up.
    #[cfg_attr(not(feature = "wireless"), allow(dead_code))] // Read only there.
    pub failure: Receiver<String>,
}

/// What `run` was asked to do.
#[derive(Debug, PartialEq)]
pub(crate) struct Settings {
    /// File with the certificate chain, PEM.
    pub certificate: PathBuf,
    /// File with its private key, PEM.
    pub key: PathBuf,
    /// Where the phone is.
    pub link: Link,
    /// What shows, plays and records.
    pub pipelines: Pipelines,
    /// The network, for [`Link::Wireless`]; boxed because it is large and rare.
    pub wireless: Option<Box<Wireless>>,
    /// A phone to take over USB as well, for [`Link::Wireless`].
    pub usb: Option<UsbId>,
}

/// What the command line says about showing, playing and recording. Each is
/// `None` for the default.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Pipelines {
    /// Decoder of the video, instead of the default one.
    pub video: Option<String>,
    /// Where each audio stream is played.
    pub audio_out: Option<String>,
    /// What records the microphone.
    pub audio_in: Option<String>,
    /// Port of the UI service, which stands in for the window.
    pub web: Option<u16>,
    /// Where the UI service writes its token; given with `web`.
    pub web_token_file: Option<String>,
    /// Size of the video; if not given, [`RESOLUTION`], or
    /// [`PORTRAIT_RESOLUTION`] for a portrait `screen`.
    pub resolution: Option<Resolution>,
    /// Width and height of the screen, both above zero, whose shape the phone
    /// draws in.
    pub screen: Option<(u16, u16)>,
}

/// Returns the video to ask the phone for.
///
/// Satisfies: F-08
fn video_config(pipelines: &Pipelines) -> VideoConfig {
    let portrait = pipelines
        .screen
        .is_some_and(|(width, height)| width < height);
    let resolution = pipelines.resolution.unwrap_or(if portrait {
        PORTRAIT_RESOLUTION
    } else {
        RESOLUTION
    });
    let video = VideoConfig::new(resolution, FrameRate::Fps30, DENSITY_DPI);
    let (width, height) = pipelines.screen.unwrap_or_else(|| resolution.size());
    video.fit_screen(width, height)
}

/// The application as the runner sees it.
struct App {
    /// TLS with the credentials.
    tls: TlsClient,
    /// Where the phone is.
    link: Link,
    /// The listener and the Bluetooth thread of a wireless run.
    wireless: Option<WirelessLink>,
    /// The phone to take over USB in a wireless run.
    usb: Option<UsbId>,
    /// Devices on USB that turned out to be no phone, for [`Link::AnyUsb`].
    refused: Refusals,
    /// The USB cable of a wireless run that also takes the phone over USB.
    cable: Option<Cable>,
    /// Whether the current link is that cable.
    usb_session: bool,
    /// What the Bluetooth thread was last told about USB.
    on_usb: bool,
    /// When to look at USB again during a wireless session.
    next_usb_check: Option<Instant>,
    /// The video to ask the phone for.
    video: VideoConfig,
    /// Who has the video, for a screen that not always shows it.
    video_focus: VideoFocus,
    /// The window, if the application was built to have one, or the UI
    /// service.
    screen: Option<Box<dyn Screen>>,
    /// The speakers, if the application was built to have them and they work.
    sound: Option<Sound>,
    /// The microphone, if the application was built to have one.
    microphone: Option<Box<dyn AudioInput>>,
    /// Ends the program when true.
    stop: Arc<AtomicBool>,
    /// Whether the window lost the stream, so that the session has to end.
    behind: bool,
    /// Sessions in a row that ended that way.
    sessions_behind: u8,
    /// When the video of the current session started, if it has.
    video_since: Option<Instant>,
    /// Words what the phone tells about its player and route.
    news: News,
    /// Why the window ended.
    failure: Option<String>,
    /// What was typed about the audio focus: what to take it for, or `None`
    /// to return it.
    focus: Option<Receiver<Option<Interruption>>>,
}

impl App {
    /// Returns the application before its first session.
    fn new(tls: TlsClient, link: Link, screen: Option<Box<dyn Screen>>) -> Self {
        Self {
            tls,
            link,
            wireless: None,
            usb: None,
            refused: Refusals::default(),
            cable: None,
            usb_session: false,
            on_usb: false,
            next_usb_check: None,
            video: VideoConfig::new(RESOLUTION, FrameRate::Fps30, DENSITY_DPI),
            video_focus: VideoFocus::default(),
            screen,
            sound: None,
            microphone: None,
            stop: Arc::new(AtomicBool::new(false)),
            behind: false,
            sessions_behind: 0,
            video_since: None,
            failure: None,
            focus: None,
            news: News::default(),
        }
    }

    /// Takes or returns the audio focus as typed, or as the screen says, since
    /// the last call.
    fn move_focus(&mut self, engine: &mut Engine) {
        let typed = self.focus.iter().flat_map(Receiver::try_iter);
        let screen = &mut self.screen;
        let asked = std::iter::from_fn(|| screen.as_mut().and_then(|s| s.poll_focus()));
        for how in typed.chain(asked) {
            match how {
                Some(how) => engine.take_audio_focus(how),
                None => engine.return_audio_focus(),
            }
        }
    }

    /// Gives the phone the video or takes it, as the screen wants it at `now`.
    fn follow_screen(&mut self, engine: &mut Engine, now: Instant) {
        if let Some(wanted) = self.screen.as_mut().and_then(|s| s.video_wanted()) {
            engine.set_video_focus(self.video_focus.projected(wanted, now));
        }
    }

    /// Passes the video of `event` to the window, and notes when a stream
    /// started.
    fn show(&mut self, event: &Event) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        let shown = match event {
            // A new stream starts with its own configuration.
            Event::VideoStarted { .. } => {
                self.video_since = Some(Instant::now());
                screen.restart()
            }
            Event::VideoData {
                data, timestamp_us, ..
            } if !self.behind => screen.push(data, *timestamp_us),
            _ => Ok(()),
        };
        match shown {
            Ok(()) => {}
            Err(error) => self.fail(&error),
        }
    }

    /// Starts and stops the microphone as `event` says. It is never left
    /// recording without a session.
    fn record(&mut self, event: &Event) {
        match event {
            Event::MicrophoneOpened { .. } => {
                if let Some(microphone) = &mut self.microphone
                    && let Err(error) = microphone.start()
                {
                    complain!("no microphone: {error}");
                }
            }
            Event::MicrophoneClosed { .. } | Event::Closed(_) => self.stop_recording(),
            _ => {}
        }
    }

    /// Stops the microphone.
    fn stop_recording(&mut self) {
        if let Some(microphone) = &mut self.microphone {
            microphone.stop();
        }
    }

    /// Sends what the microphone recorded, at most [`MAX_RECORDED_A_TURN`]
    /// pieces.
    fn send_recorded(&mut self, engine: &mut Engine, now: Instant) {
        let Some(microphone) = &mut self.microphone else {
            return;
        };
        for _ in 0..MAX_RECORDED_A_TURN {
            match microphone.poll() {
                // Sound for a session that is ending has nowhere to go.
                Ok(Some(samples)) => {
                    // shortcut(#51): the time is when the sound is sent, not when it was
                    // recorded.
                    let _ = engine.send_microphone(&samples, now);
                }
                Ok(None) => return,
                // shortcut(#50): the phone is not told that recording failed.
                Err(error) => {
                    complain!("no microphone: {error}");
                    return microphone.stop();
                }
            }
        }
    }

    /// Passes `event` to the speakers.
    fn play(&mut self, event: &Event) {
        if let Some(sound) = &mut self.sound {
            sound.handle(event);
        }
    }

    /// Ends the session if only the stream failed, so that the next one starts
    /// a new stream, and the program if the window ended or has failed in
    /// [`MAX_SESSIONS_BEHIND`] sessions in a row.
    fn fail(&mut self, error: &VideoError) {
        if !matches!(error, VideoError::Full | VideoError::Stream(_)) {
            self.end(error.to_string());
            return;
        }
        if self.behind {
            return;
        }
        self.behind = true;
        self.sessions_behind = self.sessions_behind.saturating_add(1);
        if self.sessions_behind < MAX_SESSIONS_BEHIND {
            complain!("{error}; starting a new session");
        } else {
            self.end(format!(
                "{error}, in {MAX_SESSIONS_BEHIND} sessions in a row; this machine may be \
                 too slow for the video, or the stream is damaged"
            ));
        }
    }

    /// Stops the program because of `reason`, keeping the first one.
    fn end(&mut self, reason: String) {
        self.failure.get_or_insert(reason);
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Tells the Bluetooth thread of a wireless run.
    ///
    /// Satisfies: F-13, DS-12
    fn tell(&self, signal: Signal) {
        if let Some(wireless) = &self.wireless {
            // The thread is gone only when the program is ending.
            let _ = wireless.signals.send(signal);
        }
    }

    /// Waits for the phone to connect to the listener.
    ///
    /// # Errors
    ///
    /// That none did, or why the listener failed, as text.
    ///
    /// Satisfies: F-13, DS-12
    fn accept(&self) -> Result<Transport, String> {
        let wireless = self.wireless.as_ref().ok_or("no wireless listener")?;
        match wireless.listener.accept(TCP_TIMEOUT) {
            Ok(link) => {
                self.tell(Signal::Connected);
                Ok(link)
            }
            Err(TransportError::Timeout) => Err("the phone has not connected".to_owned()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Returns whether USB has the phone at `now`, and tells the Bluetooth
    /// thread when that changes.
    ///
    /// Satisfies: F-07, F-13
    fn use_usb(&mut self, now: Instant) -> bool {
        let claimed = self.cable.as_mut().is_some_and(|cable| cable.claimed(now));
        // Before the change, so that a hold is gone when the thread sees it.
        if self.cable.as_mut().is_some_and(Cable::take_unplugged) {
            self.tell(Signal::Unplugged);
        }
        if claimed != self.on_usb {
            self.on_usb = claimed;
            if !claimed {
                self.drop_waiting_connections();
            }
            self.tell(Signal::Usb(claimed));
            say!(
                "taking the phone over {}",
                if claimed { "USB" } else { "Wi-Fi" }
            );
        }
        claimed
    }

    /// Closes the TCP connections made while USB had the phone, which nothing
    /// accepted.
    ///
    /// Satisfies: F-07, F-13
    fn drop_waiting_connections(&self) {
        if let Some(wireless) = &self.wireless {
            // A listener that has failed says so at the next accept.
            while matches!(
                wireless.listener.accept(Duration::ZERO),
                Ok(_) | Err(TransportError::Closed)
            ) {}
        }
    }

    /// Ends a wireless session when the phone appears on USB.
    ///
    /// Satisfies: F-07, F-13
    fn watch_usb(&mut self, engine: &mut Engine, now: Instant) {
        if self.cable.is_none() || self.usb_session {
            return;
        }
        if self.next_usb_check.is_some_and(|next| now < next) {
            return;
        }
        self.next_usb_check = Some(now + USB_CHECK);
        if self.use_usb(now) {
            engine.shutdown(now);
        }
    }

    /// Acts on a failure that the window reports by itself.
    fn check_window(&mut self) {
        let checked = self.screen.as_mut().map(|screen| screen.check());
        if let Some(Err(error)) = checked {
            self.fail(&error);
        }
    }
}

impl Host for App {
    type Error = String;

    /// Connects over TCP, waits for a wireless phone, or switches the phone to accessory mode and opens
    /// it, resetting it first at the start and after a session that failed or that
    /// the application ended. A reset that fails is printed,
    /// and the phone is opened all the same. A wireless run opens USB instead
    /// while the cable has the phone.
    ///
    /// # Errors
    ///
    /// The adapter's reason, as text.
    fn connect(&mut self, attempt: Attempt) -> Result<Transport, String> {
        match self.link {
            Link::Tcp(address) => {
                aa_adapter_tcp::connect(address, TCP_TIMEOUT).map_err(|e| e.to_string())
            }
            Link::Wireless(_) => {
                self.usb_session = self.use_usb(Instant::now());
                match (self.usb, &mut self.cable) {
                    (Some(phone), Some(cable)) if self.usb_session => {
                        cable.attempted(Instant::now());
                        open_usb(phone, attempt)
                    }
                    _ => self.accept(),
                }
            }
            Link::Usb(phone) => open_usb(phone, attempt),
            Link::AnyUsb => {
                recover(attempt);
                let identity = AccessoryIdentity::default();
                open_any_accessory(&NusbBus, &identity, &mut self.refused, USB_TIMEOUT)
                    .map_err(|e| e.to_string())
            }
        }
    }

    /// Returns an engine with a new TLS connection, which offers video, touch,
    /// sensors, audio and a microphone if there is a window and no service
    /// otherwise. A recording microphone is stopped.
    /// The sound outputs are opened again.
    ///
    /// # Errors
    ///
    /// As [`TlsClient::connect`].
    fn engine(&mut self, now: Instant) -> Result<Engine, TlsError> {
        let tls = self.tls.connect()?;
        let mut head_unit = HeadUnit::default();
        if self.screen.is_some() {
            head_unit.services = window_services(self.video);
        }
        self.behind = false;
        self.video_since = None;
        if let Some(screen) = &mut self.screen {
            screen.reset_touch();
            screen.reset_keys();
        }
        if let Some(sound) = &mut self.sound {
            sound.reset();
        }
        // A lost link ends a session without an event.
        self.stop_recording();
        Ok(Engine::new(Limits::default(), head_unit, tls, now))
    }

    /// Sends the touches on the window, ends a session whose video the window
    /// could not take, stops the program if the window has ended, and starts
    /// the failed-session count again after [`KEPT_UP`] of video. It also sends
    /// what the microphone recorded.
    fn drive(&mut self, engine: &mut Engine, now: Instant) {
        if self.behind {
            engine.shutdown(now);
        }
        self.check_window();
        self.watch_usb(engine, now);
        self.send_recorded(engine, now);
        self.move_focus(engine);
        self.follow_screen(engine, now);
        let kept_up = |since| now.saturating_duration_since(since) >= KEPT_UP;
        if !self.behind && self.video_since.is_some_and(kept_up) {
            self.sessions_behind = 0;
        }
        let Some(screen) = &mut self.screen else {
            return;
        };
        while let Some(touch) = screen.poll_touch() {
            // A touch before the phone listens or after the session is lost
            // has nowhere to go.
            let _ = engine.send_touch(touch.action, touch.action_index, &touch.pointers, now);
        }
        while let Some(sample) = screen.poll_key() {
            // As for touches.
            let _ = match sample {
                KeySample::Key { key, down } => engine.send_key(key, down, now),
                KeySample::Rotary(steps) => engine.send_rotary(steps, now),
                _ => Ok(()),
            };
        }
    }

    /// Prints events to standard output and failures to standard error, shows
    /// or restarts the video of an event, plays its audio, and between sessions stops the
    /// program if the window has ended. It also starts and stops the
    /// microphone.
    fn report(&mut self, report: Report<'_>) {
        // `drive` does not run between sessions.
        if matches!(report, Report::Waiting(_)) {
            self.check_window();
        }
        if let Some(screen) = &mut self.screen {
            match report {
                Report::Event(event) => screen.publish(event),
                // Such a session ends without an event.
                Report::LinkLost(_) => {
                    screen.publish(&Event::Closed(CloseReason::LocalShutdown));
                }
                _ => {}
            }
        }
        match report {
            // Video and audio arrive many times a second, so they are not
            // printed.
            Report::Event(event @ Event::VideoData { .. }) => self.show(event),
            Report::Event(event @ Event::AudioData { .. }) => self.play(event),
            Report::Event(
                event @ (Event::PlaybackChanged(_)
                | Event::TrackChanged(_)
                | Event::NavigationChanged { .. }
                | Event::TurnChanged(_)
                | Event::GuidanceChanged(_)
                | Event::CallsChanged { .. }),
            ) => {
                if let Some(line) = self.news.line(event) {
                    say!("{line}");
                }
            }
            // `Event` prints no message bytes.
            Report::Event(event) => {
                // Prints nothing here: a new session forgets what was said.
                let _ = self.news.line(event);
                say!("{event:?}");
                if matches!(event, Event::ServicesAdvertised)
                    && self.usb_session
                    && let Some(cable) = &mut self.cable
                {
                    cable.started();
                }
                if let Event::Closed(reason) = event {
                    self.tell(match reason {
                        CloseReason::PhoneGoodbye { reason } => Signal::Goodbye(*reason),
                        _ => Signal::Lost,
                    });
                }
                self.show(event);
                self.play(event);
                self.record(event);
            }
            Report::ConnectFailed(reason) => complain!("cannot connect: {reason}"),
            Report::LinkLost(error) => {
                self.stop_recording();
                self.tell(Signal::Lost);
                complain!("link lost: {error}");
            }
            Report::Waiting(pause) => say!("connecting again in {pause:?}"),
            _ => {}
        }
    }
}

/// Runs sessions until an empty line arrives on standard input, a signal to
/// stop arrives or the window closes.
///
/// # Errors
///
/// A message for the user if a credential file cannot be read or used, the
/// window cannot open or a signal cannot be handled, before any connection, or if the runner gives up or the
/// window ends. For a wireless run also: no network is given, the password file,
/// an address, the listener or Bluetooth cannot be used, Bluetooth fails during
/// the run, or the build has no `wireless` feature.
///
/// Satisfies: F-05, F-07, F-13, DS-12
pub(crate) fn run_command(settings: &Settings) -> Result<(), String> {
    let certificate = read(&settings.certificate)?;
    let key = read(&settings.key)?;
    let tls = TlsClient::new(&certificate, &key).map_err(|error| error.to_string())?;
    let screen = open_shown(&settings.pipelines)?;
    let mut app = App::new(tls, settings.link, screen);
    app.video = video_config(&settings.pipelines);
    if app.screen.is_some() {
        app.sound = open_sound(settings.pipelines.audio_out.as_deref());
        app.microphone = open_microphone(settings.pipelines.audio_in.as_deref());
    }
    let stop = Arc::clone(&app.stop);
    stop_on_signals(&stop)?;
    if let Link::Wireless(address) = settings.link {
        let options = settings.wireless.as_ref().ok_or("no network given")?;
        app.wireless = Some(open_wireless(address, options, Arc::clone(&stop))?);
    }
    if let Some(phone) = settings.usb {
        app.usb = Some(phone);
        app.cable = Some(Cable::new(Box::new(move || on_the_bus(phone))));
    }
    let (typed_focus, focus) = channel();
    app.focus = Some(focus);
    read_input(Arc::clone(&stop), typed_focus);
    say!("press Enter to stop");
    say!("type lower, pause, stop or back and press Enter to move the audio focus");
    run(&mut app, Options::default(), &stop).map_err(|error| error.to_string())?;
    if let Some(Ok(failure)) = app.wireless.as_ref().map(|w| w.failure.try_recv()) {
        return Err(failure);
    }
    app.failure.map_or(Ok(()), Err)
}

/// Sets `stop` on `SIGTERM` and `SIGINT`, so that the session ends with a
/// goodbye. A second one ends the program at once, should that hang.
///
/// # Errors
///
/// A message for the user if a handler cannot be set.
///
/// Satisfies: F-19, F-07
fn stop_on_signals(stop: &Arc<AtomicBool>) -> Result<(), String> {
    for signal in [SIGINT, SIGTERM] {
        // Order matters: the first signal sets `stop`, a later one finds it set.
        flag::register_conditional_shutdown(signal, 1, Arc::clone(stop))
            .and_then(|_| flag::register(signal, Arc::clone(stop)))
            .map_err(|error| format!("cannot handle signals: {error}"))?;
    }
    Ok(())
}

/// Returns the UI service if `pipelines` names one, or else the window. The
/// service needs the `gstreamer` feature, for its sound and microphone.
///
/// # Errors
///
/// A message for the user if it cannot be opened.
fn open_shown(pipelines: &Pipelines) -> Result<Option<Box<dyn Screen>>, String> {
    let (Some(port), Some(token_file)) = (pipelines.web, &pipelines.web_token_file) else {
        return open_screen(pipelines);
    };
    // Without it the phone would be offered sound that nothing plays.
    if !cfg!(feature = "gstreamer") {
        return Err("the UI service needs sound; build with the gstreamer feature, which --no-default-features leaves out".to_owned());
    }
    let size = video_config(pipelines).content_size();
    let screen = pages::open(port, token_file, size)?;
    say!("serving the UI on 127.0.0.1:{port}; its token is in {token_file}");
    Ok(Some(Box::new(screen)))
}

/// Returns the services of a head unit with a window that shows `video`.
///
/// Satisfies: F-08, F-09
fn window_services(video: VideoConfig) -> Vec<Service> {
    let (width, height) = video.content_size();
    vec![
        Service::sensors(SENSOR_CHANNEL),
        Service::video(VIDEO_CHANNEL, video),
        Service::touch(TOUCH_CHANNEL, width, height).with_keys(WINDOW_KEYS),
        Service::audio(MEDIA_CHANNEL, AudioStream::Media),
        Service::audio(SPEECH_CHANNEL, AudioStream::Speech),
        Service::audio(SYSTEM_CHANNEL, AudioStream::System),
        Service::microphone(MICROPHONE_CHANNEL),
        Service::media_status(MEDIA_STATUS_CHANNEL),
        Service::navigation(NAVIGATION_CHANNEL),
        Service::phone_status(PHONE_STATUS_CHANNEL),
    ]
}

/// Opens a window that shows what the decoder of `pipelines`, or else the
/// default one, gives.
///
/// # Errors
///
/// A message for the user if there is no display or `GStreamer` cannot decode.
#[cfg(feature = "gstreamer")]
fn open_screen(pipelines: &Pipelines) -> Result<Option<Box<dyn Screen>>, String> {
    use aa_adapter_gstreamer::GstDecoder;
    use aa_adapter_sdl::{Decoder, Sdl};

    let video = video_config(pipelines);
    let decoder = pipelines.video.clone();
    let display = Sdl::start()
        .map_err(|error| format!("no window: {error}"))?
        .display(
            video.resolution.size(),
            (video.margin_width, video.margin_height),
            move |pictures| {
                let decoder = GstDecoder::new(decoder.as_deref(), pictures)?;
                Ok(Box::new(decoder) as Box<dyn Decoder>)
            },
        )
        .map_err(|error| error.to_string())?;
    Ok(Some(Box::new(display)))
}

/// Returns no window: this build cannot open one.
///
/// # Errors
///
/// A message for the user if `pipelines` names any.
#[cfg(not(feature = "gstreamer"))]
fn open_screen(pipelines: &Pipelines) -> Result<Option<Box<dyn Screen>>, String> {
    if *pipelines == Pipelines::default() {
        return Ok(None);
    }
    Err("this build has no window or sound; build with the gstreamer feature, which --no-default-features leaves out".to_owned())
}

/// Opens the speakers that `pipeline` describes, `autoaudiosink` if none, or
/// says why there is no sound and returns `None`.
#[cfg(feature = "gstreamer")]
fn open_sound(pipeline: Option<&str>) -> Option<Sound> {
    let pipeline = pipeline.unwrap_or("autoaudiosink").to_owned();
    let open = move |stream: AudioStream| {
        aa_adapter_gstreamer::GstAudioOutput::new(
            &pipeline,
            stream.sample_rate_hz(),
            stream.channels(),
        )
        .map(|output| Box::new(output) as Box<dyn AudioOutput>)
    };
    let outputs = move || -> Result<Outputs, AudioError> {
        Ok([
            open(AudioStream::Media)?,
            open(AudioStream::Speech)?,
            open(AudioStream::System)?,
        ])
    };
    Sound::new(outputs)
        .map_err(|error| complain!("no sound: {error}"))
        .ok()
}

/// Returns the microphone that `pipeline` describes, `autoaudiosrc` if none,
/// which is not opened yet, or says why there is none.
#[cfg(feature = "gstreamer")]
fn open_microphone(pipeline: Option<&str>) -> Option<Box<dyn AudioInput>> {
    aa_adapter_gstreamer::GstAudioInput::new(pipeline.unwrap_or("autoaudiosrc"))
        .map(|input| Box::new(input) as Box<dyn AudioInput>)
        .map_err(|error| complain!("no microphone: {error}"))
        .ok()
}

/// Returns no microphone: this build has no window either.
#[cfg(not(feature = "gstreamer"))]
fn open_microphone(_pipeline: Option<&str>) -> Option<Box<dyn AudioInput>> {
    None
}

/// Returns no speakers: this build has no window either.
#[cfg(not(feature = "gstreamer"))]
fn open_sound(_pipeline: Option<&str>) -> Option<Sound> {
    None
}

/// Switches the phone to accessory mode and opens it, resetting it first if
/// `attempt` asks to. A reset that fails is printed, and the phone is opened all
/// the same.
///
/// # Errors
///
/// The adapter's reason, as text.
///
/// Satisfies: F-07, F-13
fn open_usb(phone: UsbId, attempt: Attempt) -> Result<Transport, String> {
    recover(attempt);
    open_accessory(&NusbBus, phone, &AccessoryIdentity::default(), USB_TIMEOUT)
        .map_err(|e| e.to_string())
}

/// Resets a phone in accessory mode before an attempt that follows a failure.
/// A failed reset is printed and the attempt goes on.
///
/// Satisfies: F-07
fn recover(attempt: Attempt) {
    if attempt == Attempt::Recover
        && let Err(error) = recover_accessory(&NusbBus, USB_TIMEOUT)
    {
        complain!("cannot reset the phone: {error}");
    }
}

/// Returns whether `phone`, or a phone already in accessory mode, is on USB.
/// Sends nothing to it. A failure to list the devices counts as no.
///
/// Satisfies: F-07, F-13
fn on_the_bus(phone: UsbId) -> bool {
    NusbBus.devices().is_ok_and(|devices| {
        devices
            .into_iter()
            .any(|id| id == phone || is_accessory(id))
    })
}

#[cfg(feature = "wireless")]
use crate::wireless::start as open_wireless;

/// Returns no listener: this build has no Bluetooth.
///
/// # Errors
///
/// Always, with a message for the user.
///
/// Satisfies: F-13, DS-12
#[cfg(not(feature = "wireless"))]
fn open_wireless(
    _address: SocketAddr,
    _options: &Wireless,
    _stop: Arc<AtomicBool>,
) -> Result<WirelessLink, String> {
    Err("this build has no wireless; build with --features wireless".to_owned())
}

/// Returns the content of `path`.
///
/// # Errors
///
/// A message that names the file and why it cannot be read.
pub(crate) fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

/// What a line on standard input asks for.
#[derive(Debug, PartialEq)]
enum Typed {
    /// End the program.
    Quit,
    /// Take the audio focus for this, or return it.
    Focus(Option<Interruption>),
}

/// Returns what `line` asks for, or `None` if it is not understood.
fn typed(line: &str) -> Option<Typed> {
    Some(match line.trim() {
        "" => Typed::Quit,
        "lower" => Typed::Focus(Some(Interruption::Lower)),
        "pause" => Typed::Focus(Some(Interruption::Pause)),
        "stop" => Typed::Focus(Some(Interruption::Stop)),
        "back" => Typed::Focus(None),
        _ => return None,
    })
}

/// Reads standard input: sends what is typed about the audio focus to
/// `focus`, and sets `stop` on an empty line. A closed input does neither. The
/// thread ends with the process.
fn read_input(stop: Arc<AtomicBool>, focus: Sender<Option<Interruption>>) {
    thread::spawn(move || {
        // Bytes, not `lines`: one that is not UTF-8 must not end the thread.
        for line in io::stdin().lock().split(b'\n').map_while(Result::ok) {
            match typed(&String::from_utf8_lossy(&line)) {
                Some(Typed::Quit) => return stop.store(true, Ordering::Relaxed),
                Some(Typed::Focus(how)) => drop(focus.send(how)),
                None => say!("not understood"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    //! Tests of the application against the fake phone, with a stand-in for
    //! the window; no device, network or display.

    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    use aa_core::{CloseReason, Event, Key, TouchAction, TouchPointer};
    use aa_fake_phone::{FakePhone, Script};
    use aa_platform::{AudioError, TouchSample, TransportError};
    use rcgen::generate_simple_self_signed;

    use super::*;

    /// What the stand-in window saw and will give.
    #[derive(Default)]
    struct Window {
        /// Video pushed to it.
        shown: Vec<Vec<u8>>,
        /// Times it was restarted.
        restarts: u32,
        /// Touches that wait.
        touches: VecDeque<TouchSample>,
        /// What the next push returns.
        refuse: Option<VideoError>,
        /// What checking returns.
        broken: Option<VideoError>,
        /// Times the touches were reset.
        resets: u32,
        /// Key events that wait.
        keys: VecDeque<KeySample>,
        /// What it says about wanting the video.
        wanted: Option<(u64, bool)>,
        /// Audio focus words that wait.
        focus: VecDeque<Option<Interruption>>,
        /// What it was told, printed.
        told: Vec<String>,
    }

    /// A stand-in for the window that the test can still read.
    struct FakeScreen(Rc<RefCell<Window>>);

    impl Screen for FakeScreen {
        /// Keeps `event`, printed.
        fn publish(&mut self, event: &Event) {
            self.0.borrow_mut().told.push(format!("{event:?}"));
        }

        /// Returns what the test set.
        fn video_wanted(&mut self) -> Option<(u64, bool)> {
            self.0.borrow().wanted
        }

        /// Returns the next waiting word.
        fn poll_focus(&mut self) -> Option<Option<Interruption>> {
            self.0.borrow_mut().focus.pop_front()
        }
    }

    impl VideoOutput for FakeScreen {
        /// Counts the restart.
        ///
        /// # Errors
        ///
        /// None.
        fn restart(&mut self) -> Result<(), VideoError> {
            self.0.borrow_mut().restarts += 1;
            Ok(())
        }

        /// Keeps `data`, unless told to refuse.
        ///
        /// # Errors
        ///
        /// The error the test set.
        fn push(&mut self, data: &[u8], _: Option<u64>) -> Result<(), VideoError> {
            let mut window = self.0.borrow_mut();
            if let Some(error) = window.refuse.clone() {
                return Err(error);
            }
            window.shown.push(data.to_vec());
            Ok(())
        }

        /// Returns the failure the test set.
        ///
        /// # Errors
        ///
        /// That failure.
        fn check(&mut self) -> Result<(), VideoError> {
            self.0.borrow().broken.clone().map_or(Ok(()), Err)
        }
    }

    impl TouchSource for FakeScreen {
        /// Returns the next waiting touch.
        fn poll_touch(&mut self) -> Option<TouchSample> {
            self.0.borrow_mut().touches.pop_front()
        }

        /// Drops the waiting touches and counts.
        fn reset_touch(&mut self) {
            let mut window = self.0.borrow_mut();
            window.touches.clear();
            window.resets += 1;
        }
    }

    impl KeySource for FakeScreen {
        /// Returns the next waiting key event.
        fn poll_key(&mut self) -> Option<KeySample> {
            self.0.borrow_mut().keys.pop_front()
        }

        /// Drops the waiting key events.
        fn reset_keys(&mut self) {
            self.0.borrow_mut().keys.clear();
        }
    }

    /// Returns an application with a stand-in window, its engine, and a phone
    /// that accepts its certificate, with the video and touch channels open.
    fn running() -> (App, Engine, FakePhone, Rc<RefCell<Window>>) {
        let own = generate_simple_self_signed(vec!["head unit".to_owned()]).expect("generate");
        let tls = TlsClient::new(
            own.cert.pem().as_bytes(),
            own.signing_key.serialize_pem().as_bytes(),
        )
        .expect("credentials");
        let window = Rc::new(RefCell::new(Window::default()));
        let mut app = App::new(
            tls,
            Link::Tcp(([127, 0, 0, 1], 9).into()),
            Some(Box::new(FakeScreen(Rc::clone(&window)))),
        );
        let mut engine = app.engine(Instant::now()).expect("engine");
        let mut phone = FakePhone::new(own.cert.der().to_vec(), Script::Normal).expect("phone");
        pump(&mut app, &mut engine, &mut phone);
        for channel in [VIDEO_CHANNEL, TOUCH_CHANNEL] {
            phone.open_channel(channel).expect("open");
        }
        pump(&mut app, &mut engine, &mut phone);
        phone.received();
        (app, engine, phone, window)
    }

    /// Does what the runner does until both sides are quiet, and returns the
    /// events.
    fn pump(app: &mut App, engine: &mut Engine, phone: &mut FakePhone) -> Vec<Event> {
        let mut events = Vec::new();
        let mut moved = true;
        while moved {
            moved = false;
            app.drive(engine, Instant::now());
            while let Some(event) = engine.poll_event() {
                app.report(Report::Event(&event));
                events.push(event);
            }
            while let Some(frame) = engine.poll_transmit() {
                moved = true;
                phone.receive(&frame).expect("the phone accepts the frame");
            }
            while let Some(frame) = phone.poll_transmit() {
                moved = true;
                engine.receive(&frame, Instant::now());
            }
        }
        events
    }

    /// Video of the phone reaches the window, and a touch on it reaches the
    /// phone.
    ///
    /// Test case: TC-210
    /// Verifies: F-08, F-09
    #[test]
    fn video_is_shown_and_touch_is_sent() {
        let (mut app, mut engine, mut phone, window) = running();
        phone
            .send(VIDEO_CHANNEL, 0x8001, &[0x08, 0x01, 0x10, 0x00])
            .expect("start");
        phone.send(VIDEO_CHANNEL, 1, b"sps").expect("data");
        pump(&mut app, &mut engine, &mut phone);
        assert_eq!(window.borrow().shown, [b"sps".to_vec()]);
        assert_eq!(window.borrow().restarts, 1);
        let tap = TouchSample::new(TouchAction::Down, 0, vec![TouchPointer::new(0, 1, 2)]);
        window.borrow_mut().touches.push_back(tap);
        pump(&mut app, &mut engine, &mut phone);
        assert!(matches!(
            phone.received().as_slice(),
            [(TOUCH_CHANNEL, 0x8001, _)]
        ));
    }

    /// A key and a turn of the knob of the window reach the phone.
    ///
    /// Test case: TC-277
    /// Verifies: F-14
    #[test]
    fn keys_reach_the_phone() {
        let (mut app, mut engine, mut phone, window) = running();
        window.borrow_mut().keys.extend([
            KeySample::Key {
                key: Key::Home,
                down: true,
            },
            KeySample::Rotary(1),
        ]);
        pump(&mut app, &mut engine, &mut phone);
        assert!(matches!(
            phone.received().as_slice(),
            [(TOUCH_CHANNEL, 0x8001, _), (TOUCH_CHANNEL, 0x8001, _)]
        ));
    }

    /// A window that falls behind ends the session, so that the phone starts
    /// the stream again; a closed window stops the program with the reason.
    ///
    /// Test case: TC-211
    /// Verifies: F-07, Q-02
    #[test]
    fn a_failing_window_ends_the_session_or_the_program() {
        for (error, stops) in [
            (VideoError::Full, false),
            (VideoError::Stream("bad data".to_owned()), false),
            (VideoError::Closed("gone".to_owned()), true),
        ] {
            let (mut app, mut engine, mut phone, window) = running();
            window.borrow_mut().refuse = Some(error);
            phone
                .send(VIDEO_CHANNEL, 0x8001, &[0x08, 0x01, 0x10, 0x00])
                .expect("start");
            phone.send(VIDEO_CHANNEL, 1, b"sps").expect("data");
            let mut events = pump(&mut app, &mut engine, &mut phone);
            // The runner's next turn, in which the application acts.
            events.extend(pump(&mut app, &mut engine, &mut phone));
            assert_eq!(app.stop.load(Ordering::Relaxed), stops);
            assert_eq!(app.failure.is_some(), stops);
            if !stops {
                assert_eq!(
                    events.last(),
                    Some(&Event::Closed(CloseReason::LocalShutdown))
                );
            }
        }
    }

    /// A window that is closed while no video arrives stops the program, also
    /// between sessions, with the first reason.
    ///
    /// Test case: TC-212
    /// Verifies: F-07
    #[test]
    fn a_closed_window_is_noticed_without_video() {
        let closed = VideoError::Closed("first".to_owned());
        for between_sessions in [false, true] {
            let (mut app, mut engine, mut phone, window) = running();
            window.borrow_mut().broken = Some(closed.clone());
            if between_sessions {
                app.report(Report::Waiting(Duration::ZERO));
            } else {
                pump(&mut app, &mut engine, &mut phone);
            }
            window.borrow_mut().broken = Some(VideoError::Closed("later".to_owned()));
            app.report(Report::Waiting(Duration::ZERO));
            assert!(app.stop.load(Ordering::Relaxed));
            assert_eq!(app.failure, Some(closed.to_string()));
        }
    }

    /// A window that falls behind in session after session stops the program,
    /// also with a session without video in between.
    ///
    /// Test case: TC-237
    /// Verifies: F-07, Q-02
    #[test]
    fn a_window_that_keeps_falling_behind_stops_the_program() {
        let (mut app, _, _, _) = running();
        for _ in 1..MAX_SESSIONS_BEHIND {
            app.engine(Instant::now()).expect("engine");
            app.fail(&VideoError::Full);
            // Reported again before the session has ended.
            app.fail(&VideoError::Full);
            // A session that shows no video.
            let mut engine = app.engine(Instant::now()).expect("engine");
            app.drive(&mut engine, Instant::now() + KEPT_UP);
        }
        assert!(!app.stop.load(Ordering::Relaxed));
        app.engine(Instant::now()).expect("engine");
        app.fail(&VideoError::Full);
        assert!(app.stop.load(Ordering::Relaxed));
        let failure = app.failure.expect("a reason");
        assert!(failure.contains("sessions in a row"), "{failure}");
    }

    /// A window that showed video for a while before falling behind starts the
    /// count again.
    ///
    /// Test case: TC-238
    /// Verifies: F-07
    #[test]
    fn a_window_that_falls_behind_now_and_then_is_kept() {
        let (mut app, _, _, _) = running();
        for _ in 0..=MAX_SESSIONS_BEHIND {
            let mut engine = app.engine(Instant::now()).expect("engine");
            app.report(Report::Event(&Event::VideoStarted {
                channel: VIDEO_CHANNEL,
            }));
            app.drive(&mut engine, Instant::now() + KEPT_UP);
            app.fail(&VideoError::Full);
        }
        assert!(!app.stop.load(Ordering::Relaxed));
    }

    /// A stand-in microphone that shows whether it records, and then has one
    /// piece of sound.
    struct FakeMicrophone {
        /// Whether it records.
        recording: Rc<RefCell<bool>>,
        /// Whether the piece of this recording was taken.
        given: bool,
    }

    impl AudioInput for FakeMicrophone {
        /// Records.
        ///
        /// # Errors
        ///
        /// None.
        fn start(&mut self) -> Result<(), AudioError> {
            *self.recording.borrow_mut() = true;
            self.given = false;
            Ok(())
        }

        /// Stops.
        fn stop(&mut self) {
            *self.recording.borrow_mut() = false;
        }

        /// Returns the piece of sound once while recording.
        ///
        /// # Errors
        ///
        /// None.
        fn poll(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
            let give = *self.recording.borrow() && !self.given;
            self.given |= give;
            Ok(give.then(|| b"pcm".to_vec()))
        }
    }

    /// The microphone records only while the phone has it open, its sound
    /// reaches the phone, and a lost link stops it.
    ///
    /// Test case: TC-252
    /// Verifies: F-12
    #[test]
    fn the_microphone_records_only_while_open() {
        let (mut app, mut engine, mut phone, _) = running();
        let recording = Rc::new(RefCell::new(false));
        app.microphone = Some(Box::new(FakeMicrophone {
            recording: Rc::clone(&recording),
            given: false,
        }));
        phone.open_channel(MICROPHONE_CHANNEL).expect("open");
        pump(&mut app, &mut engine, &mut phone);
        phone.received();
        let request = |phone: &mut FakePhone, open| {
            phone
                .send(MICROPHONE_CHANNEL, 0x8005, &[0x08, open])
                .expect("request");
        };
        request(&mut phone, 1);
        pump(&mut app, &mut engine, &mut phone);
        assert!(*recording.borrow());
        // The runner's next turn, in which the sound is sent.
        pump(&mut app, &mut engine, &mut phone);
        let received = phone.received();
        assert!(
            received.iter().any(|(channel, id, body)| {
                (*channel, *id) == (MICROPHONE_CHANNEL, 0) && body.ends_with(b"pcm")
            }),
            "{received:?}"
        );
        request(&mut phone, 0);
        pump(&mut app, &mut engine, &mut phone);
        assert!(!*recording.borrow());
        request(&mut phone, 1);
        pump(&mut app, &mut engine, &mut phone);
        app.report(Report::LinkLost(&TransportError::Closed));
        assert!(!*recording.borrow());
    }

    /// A microphone that always has more does not hold up the session.
    ///
    /// Test case: TC-262
    /// Verifies: F-12, Q-02
    #[test]
    fn an_endless_microphone_does_not_hold_the_session() {
        /// A stand-in microphone that always has another piece.
        struct Endless(Rc<RefCell<u32>>);
        impl AudioInput for Endless {
            /// Records.
            ///
            /// # Errors
            ///
            /// None.
            fn start(&mut self) -> Result<(), AudioError> {
                Ok(())
            }

            /// Stops.
            fn stop(&mut self) {}

            /// Returns sound, and fails after far more pieces than one turn
            /// may take.
            ///
            /// # Errors
            ///
            /// After 10,000 pieces.
            fn poll(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
                *self.0.borrow_mut() += 1;
                if *self.0.borrow() > 10_000 {
                    return Err(AudioError("never ended".to_owned()));
                }
                Ok(Some(b"pcm".to_vec()))
            }
        }
        let (mut app, mut engine, ..) = running();
        let polls = Rc::new(RefCell::new(0));
        app.microphone = Some(Box::new(Endless(Rc::clone(&polls))));
        app.drive(&mut engine, Instant::now());
        assert_eq!(*polls.borrow(), MAX_RECORDED_A_TURN);
    }

    /// Each session starts with no finger down.
    ///
    /// Test case: TC-213
    /// Verifies: F-07, F-09
    #[test]
    fn a_new_session_resets_the_touches() {
        let (mut app, _, _, window) = running();
        assert_eq!(window.borrow().resets, 1);
        app.engine(Instant::now()).expect("engine");
        assert_eq!(window.borrow().resets, 2);
    }

    /// The Bluetooth thread is told how each session starts and ends.
    ///
    /// Test case: TC-340
    /// Verifies: F-13
    #[test]
    fn a_wireless_session_is_reported_to_the_bluetooth_thread() {
        let certified = generate_simple_self_signed(vec!["test".into()]).expect("certificate");
        let tls = TlsClient::new(
            certified.cert.pem().as_bytes(),
            certified.signing_key.serialize_pem().as_bytes(),
        )
        .expect("credentials");
        let listener = aa_adapter_tcp::listen(([127, 0, 0, 1], 0).into()).expect("listens");
        let address = listener.local_addr().expect("bound");
        let (signals, received) = std::sync::mpsc::channel();
        let (_failed, failure) = std::sync::mpsc::channel();
        let mut app = App::new(tls, Link::Wireless(address), None);
        app.wireless = Some(WirelessLink {
            listener,
            signals,
            failure,
        });
        let _phone = std::net::TcpStream::connect(address).expect("connects");
        app.connect(Attempt::Recover).expect("accepts");
        for reason in [
            CloseReason::PhoneGoodbye { reason: 1 },
            CloseReason::Timeout,
        ] {
            app.report(Report::Event(&Event::Closed(reason)));
        }
        app.report(Report::LinkLost(&TransportError::Closed));
        assert_eq!(
            received.try_iter().collect::<Vec<_>>(),
            [
                Signal::Connected,
                Signal::Goodbye(1),
                Signal::Lost,
                Signal::Lost
            ]
        );
    }

    /// Returns a wireless application with a stand-in cable, its switch, what
    /// the Bluetooth thread is told and a waiting Wi-Fi phone.
    fn wireless_app() -> (
        App,
        Rc<Cell<bool>>,
        std::sync::mpsc::Receiver<Signal>,
        std::net::TcpStream,
    ) {
        let certified = generate_simple_self_signed(vec!["test".into()]).expect("certificate");
        let tls = TlsClient::new(
            certified.cert.pem().as_bytes(),
            certified.signing_key.serialize_pem().as_bytes(),
        )
        .expect("credentials");
        let listener = aa_adapter_tcp::listen(([127, 0, 0, 1], 0).into()).expect("listens");
        let address = listener.local_addr().expect("bound");
        let (signals, received) = std::sync::mpsc::channel();
        let (_failed, failure) = std::sync::mpsc::channel();
        let mut app = App::new(tls, Link::Wireless(address), None);
        app.wireless = Some(WirelessLink {
            listener,
            signals,
            failure,
        });
        let plugged = Rc::new(Cell::new(false));
        let seen = Rc::clone(&plugged);
        app.cable = Some(Cable::new(Box::new(move || seen.get())));
        let phone = std::net::TcpStream::connect(address).expect("connects");
        (app, plugged, received, phone)
    }

    /// Returns whether `engine` has ended its session.
    fn ended(engine: &mut Engine) -> bool {
        std::iter::from_fn(|| engine.poll_event()).any(|event| matches!(event, Event::Closed(_)))
    }

    /// Plugging the phone in ends the wireless session and shuts wireless out.
    ///
    /// Test case: TC-351
    /// Verifies: F-07, F-13
    #[test]
    fn a_cable_ends_a_wireless_session() {
        let (mut app, plugged, received, _phone) = wireless_app();
        app.connect(Attempt::Fresh).expect("accepts over Wi-Fi");
        let now = Instant::now();
        let mut engine = app.engine(now).expect("engine");
        app.drive(&mut engine, now);
        assert!(!ended(&mut engine));
        plugged.set(true);
        app.drive(&mut engine, now + USB_CHECK / 2);
        assert!(!ended(&mut engine));
        app.drive(&mut engine, now + USB_CHECK);
        assert!(ended(&mut engine));
        assert_eq!(
            received.try_iter().collect::<Vec<_>>(),
            [Signal::Connected, Signal::Usb(true)]
        );
    }

    /// Test case: TC-352
    /// Verifies: F-07, F-13
    #[test]
    fn a_usb_session_is_not_ended_by_the_check() {
        let (mut app, plugged, received, _phone) = wireless_app();
        plugged.set(true);
        app.usb_session = true;
        let now = Instant::now();
        let mut engine = app.engine(now).expect("engine");
        app.drive(&mut engine, now);
        assert!(!ended(&mut engine));
        assert_eq!(received.try_iter().count(), 0);
    }

    /// A connection made while USB had the phone is old news afterwards.
    ///
    /// Test case: TC-357
    /// Verifies: F-07, F-13
    #[test]
    fn a_connection_left_from_before_the_cable_is_dropped() {
        let (mut app, plugged, received, _phone) = wireless_app();
        let now = Instant::now();
        plugged.set(true);
        assert!(app.use_usb(now));
        plugged.set(false);
        assert!(app.use_usb(now));
        assert!(!app.use_usb(now + Duration::from_secs(10)));
        let listener = &app.wireless.as_ref().expect("wireless").listener;
        assert!(matches!(
            listener.accept(Duration::from_millis(100)),
            Err(TransportError::Timeout)
        ));
        assert_eq!(
            received.try_iter().collect::<Vec<_>>(),
            [Signal::Usb(true), Signal::Unplugged, Signal::Usb(false)]
        );
    }

    /// The video and the touches are declared in the same size.
    ///
    /// Test case: TC-361
    /// Verifies: F-08, F-09
    #[test]
    fn the_services_use_the_chosen_resolution() {
        let video = VideoConfig::new(Resolution::R1280x720, FrameRate::Fps30, DENSITY_DPI);
        let chosen = window_services(video);
        assert!(chosen.contains(&Service::video(VIDEO_CHANNEL, video)));
        assert!(chosen.contains(&Service::touch(TOUCH_CHANNEL, 1280, 720).with_keys(WINDOW_KEYS)));
    }

    /// An empty line quits, four words move the audio focus, and anything else
    /// does nothing.
    ///
    /// Test case: TC-366
    /// Verifies: F-11
    #[test]
    fn typed_lines_are_understood() {
        for (line, meant) in [
            ("\n", Some(Typed::Quit)),
            ("lower\n", Some(Typed::Focus(Some(Interruption::Lower)))),
            ("pause\n", Some(Typed::Focus(Some(Interruption::Pause)))),
            ("stop\r\n", Some(Typed::Focus(Some(Interruption::Stop)))),
            (" back \n", Some(Typed::Focus(None))),
            ("louder\n", None),
        ] {
            assert_eq!(typed(line), meant, "{line:?}");
        }
    }

    /// The track and the route are printed, and a line that did not change is
    /// not printed again.
    ///
    /// Test case: TC-372
    /// Verifies: F-17
    #[test]
    fn news_of_the_phone_is_printed_once() {
        let mut news = News::default();
        let turned = Event::NavigationChanged { active: true };
        assert_eq!(news.line(&turned).as_deref(), Some("navigation: started"));
        assert_eq!(news.line(&turned), None);
        let ended = Event::NavigationChanged { active: false };
        assert_eq!(news.line(&ended).as_deref(), Some("navigation: ended"));
        assert_eq!(news.line(&turned).as_deref(), Some("navigation: started"));
        assert_eq!(news.line(&Event::Authenticated), None);
    }

    /// A printed line is cut short and cannot reorder or steer the terminal.
    ///
    /// Test case: TC-374
    /// Verifies: F-17, Q-01
    #[test]
    fn long_and_directed_text_is_tamed() {
        let mut news = News::default();
        let event = Event::NavigationChanged { active: true };
        assert!(news.line(&event).is_some());
        let tamed = crate::news::tamed(&format!("a\u{1b}b\u{202e}c\u{2066}{}", "x".repeat(500)));
        assert!(tamed.starts_with("abcx"), "{tamed}");
        assert_eq!(tamed.chars().count(), 200);
    }

    /// A long name does not push a second call off the line, and a new session
    /// prints the same news again.
    ///
    /// Test case: TC-377
    /// Verifies: F-17
    #[test]
    fn calls_and_new_sessions_are_not_hidden() {
        let mut news = News::default();
        let started = Event::NavigationChanged { active: true };
        assert!(news.line(&started).is_some());
        assert_eq!(news.line(&Event::ServicesAdvertised), None);
        assert!(news.line(&started).is_some());
        assert_eq!(crate::news::short(&"x".repeat(300)).chars().count(), 40);
    }

    /// A portrait screen gets a portrait video unless a size is named, and the
    /// touches are declared in the size of what the phone draws.
    ///
    /// Test case: TC-382
    /// Verifies: F-08, F-09
    #[test]
    fn the_screen_shape_sets_the_video() {
        let mut pipelines = Pipelines {
            screen: Some((480, 800)),
            ..Pipelines::default()
        };
        let video = video_config(&pipelines);
        assert_eq!(video.resolution, Resolution::R720x1280);
        assert_eq!(video.content_size(), (720, 1200));
        assert!(
            window_services(video)
                .contains(&Service::touch(TOUCH_CHANNEL, 720, 1200).with_keys(WINDOW_KEYS))
        );
        pipelines.resolution = Some(Resolution::R800x480);
        assert_eq!(video_config(&pipelines).resolution, Resolution::R800x480);
        assert_eq!(
            video_config(&Pipelines::default()).content_size(),
            (800, 480)
        );
    }

    /// The window is told what happens, also that a lost link ended the
    /// session.
    ///
    /// Test case: TC-404
    /// Verifies: F-19
    #[test]
    fn the_screen_is_told_of_the_session() {
        let (mut app, _engine, _phone, window) = running();
        app.report(Report::Event(&Event::NavigationChanged { active: true }));
        app.report(Report::LinkLost(&TransportError::Closed));
        let told = window.borrow().told.clone();
        assert!(told.contains(&"ServicesAdvertised".to_owned()), "{told:?}");
        assert!(
            told.iter()
                .any(|event| event.starts_with("NavigationChanged"))
        );
        assert_eq!(
            told.last().map(String::as_str),
            Some("Closed(LocalShutdown)")
        );
    }

    /// A screen that nobody watches leaves the video with the head unit, and
    /// gives it back when somebody does.
    ///
    /// Test case: TC-405
    /// Verifies: F-19, F-08
    #[test]
    fn the_video_follows_who_watches() {
        let (mut app, mut engine, mut phone, window) = running();
        window.borrow_mut().wanted = Some((0, false));
        app.drive(&mut engine, Instant::now());
        // The setup of the video channel, codec H.264.
        phone
            .send(VIDEO_CHANNEL, 0x8000, &[0x08, 0x03])
            .expect("setup");
        pump(&mut app, &mut engine, &mut phone);
        let focus = |phone: &mut FakePhone| -> Vec<u8> {
            let got = phone.received().into_iter();
            got.filter(|(channel, id, _)| *channel == VIDEO_CHANNEL && *id == 0x8008)
                .map(|(_, _, body)| body[1])
                .collect()
        };
        // Mode 2: the head unit has the screen.
        assert_eq!(focus(&mut phone), [2]);
        window.borrow_mut().wanted = Some((1, true));
        let start = Instant::now();
        app.drive(&mut engine, start);
        app.drive(&mut engine, start + Duration::from_secs(1));
        pump(&mut app, &mut engine, &mut phone);
        // Mode 1: projected.
        assert_eq!(focus(&mut phone), [1]);
    }

    /// A build that can play nothing refuses the UI service, which would offer
    /// the phone sound and a microphone.
    ///
    /// Test case: TC-408
    /// Verifies: F-19, I-08
    #[test]
    fn the_ui_service_needs_sound() {
        // A build with `GStreamer` has both.
        if cfg!(feature = "gstreamer") {
            return;
        }
        let token = std::env::temp_dir().join("aa-service-unused-token");
        let pipelines = Pipelines {
            web: Some(1),
            web_token_file: Some(token.to_string_lossy().into_owned()),
            ..Pipelines::default()
        };
        let error = open_shown(&pipelines).err().expect("refused");
        assert!(error.contains("gstreamer"), "{error}");
        assert!(!token.exists());
    }
}
