//! The one thread that calls SDL: the window, its events, the decoder and the
//! sound devices.
//!
//! Responsibilities: making the window at the first picture or for
//! the own screen, drawing, scaling, and turning SDL events into pointer and key
//! events.
//!
//! Does not own: what an event means (see `tracker` and `keys`) or decoding.
//!
//! Dependencies: `sdl2`, the `decoder`, `own`, `sound` and `tracker` modules.
//!
//! Constraints: SDL may be called from one thread of a process only, and serves
//! one window at a time.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use sdl2::EventPump;
use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::Keycode;
use sdl2::mouse::MouseButton;
use sdl2::pixels::{Color, PixelFormatEnum};
use sdl2::rect::Rect;
use sdl2::render::{Texture, TextureCreator, WindowCanvas};
use sdl2::video::WindowContext;

use crate::PointerEvent;
use crate::decoder::{Decoder, Picture, PictureSender, Slot};
use crate::own;
use crate::sound::{Devices, SoundCommand};

/// Longest wait for a command before the events of the window are read again.
/// Choice of this program: short enough that a touch is not felt to wait.
const EVENT_INTERVAL: Duration = Duration::from_millis(5);
/// Most commands done between two drawings: all that wait are done, so that a
/// slow drawing does not set the pace of the decoder, but a sender that never
/// pauses must not keep the window from being drawn. Far above what arrives
/// while one picture is drawn.
const MAX_COMMANDS_A_TURN: usize = 256;
/// Widest and tallest picture that is drawn, in pixels. Far above the largest
/// size the phone is asked for.
const MAX_SIDE: u32 = 4096;
/// The number SDL gives the mouse events that it makes from a touch
/// (`SDL_TOUCH_MOUSEID`).
const TOUCH_MOUSE_ID: u32 = u32::MAX;
/// Title of the window.
const TITLE: &str = "Android Auto";

/// Makes the decoder on the thread of the window.
pub(crate) type Factory = Box<dyn FnOnce(PictureSender) -> Result<Box<dyn Decoder>, String> + Send>;

/// What the handle of a window asks of the thread.
pub(crate) enum Command {
    /// Open a window.
    Open(Box<Opening>),
    /// Decode video of the stream with this number.
    Data(u64, Vec<u8>),
    /// Start the decoder again and say how it went.
    Reset(Sender<Result<(), String>>),
    /// A picture waits.
    Picture,
    /// Show the own screen or the video again, as [`Shared::own`] says.
    OwnScreen,
    /// Handle an event as if the window had it.
    Inject(Box<Event>),
    /// Close the window and say when it is gone.
    Close(Sender<()>),
    /// Open, play or close a sound device.
    Sound(SoundCommand),
}

impl std::fmt::Debug for Command {
    /// Writes the kind of the command only: the data is the phone's screen.
    ///
    /// # Errors
    ///
    /// Returns the error of the formatter's sink.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open(_) => "Open",
            Self::Data(..) => "Data",
            Self::Reset(_) => "Reset",
            Self::Picture => "Picture",
            Self::OwnScreen => "OwnScreen",
            Self::Inject(_) => "Inject",
            Self::Close(_) => "Close",
            Self::Sound(_) => "Sound",
        })
    }
}

/// What the handle and the thread share about one window.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// Bytes of video sent to the thread and not taken by it.
    pub waiting: AtomicUsize,
    /// Bytes the decoder says it holds.
    pub held: AtomicUsize,
    /// Number of the stream; a restart begins the next one.
    pub stream: AtomicU64,
    /// Why the stream failed, until it is told.
    pub failure: Mutex<Option<String>>,
    /// Why the window is gone, from then on.
    pub closed: Mutex<Option<String>>,
    /// Set when a pointer event was dropped, which may have been a release.
    pub pointers_lost: AtomicBool,
    /// Set when a press or release of a key was dropped or may never come.
    pub keys_lost: AtomicBool,
    /// Set while the window shows the head unit's own screen.
    pub own: AtomicBool,
    /// How often the video was asked for again after that screen.
    pub asked: AtomicU64,
}

/// What it takes to open a window.
pub(crate) struct Opening {
    /// Width and height of the video, with margins, in pixels.
    pub coded: (u16, u16),
    /// Columns and rows of margins, half on each side.
    pub margins: (u16, u16),
    /// Makes the decoder.
    pub decoder: Factory,
    /// State shared with the handle.
    pub shared: Arc<Shared>,
    /// Where pointer events go.
    pub pointers: SyncSender<PointerEvent>,
    /// Where presses (`true`) and releases of named keys go.
    pub keys: SyncSender<(&'static str, bool)>,
    /// Says whether the window could be opened.
    pub opened: Sender<Result<(), String>>,
}

/// Starts the thread and returns where its commands go, once SDL runs.
///
/// # Errors
///
/// The reason, if the thread cannot start or SDL has no display.
pub(crate) fn start() -> Result<Sender<Command>, String> {
    let (commands, received) = channel();
    let (ready, started) = channel();
    let wake = commands.clone();
    thread::Builder::new()
        .name("sdl".to_owned())
        .spawn(move || run(&received, &wake, &ready))
        .map_err(|error| error.to_string())?;
    started
        .recv()
        .map_err(|_| "the SDL thread ended".to_owned())??;
    Ok(commands)
}

/// Runs SDL until every handle is gone.
fn run(commands: &Receiver<Command>, wake: &Sender<Command>, ready: &Sender<Result<(), String>>) {
    // SDL would otherwise turn `SIGINT` and `SIGTERM` into a window event and
    // the program could not see them; and it would report each touch twice.
    sdl2::hint::set("SDL_NO_SIGNAL_HANDLERS", "1");
    sdl2::hint::set("SDL_TOUCH_MOUSE_EVENTS", "0");
    // Smooth scaling of a resized window.
    sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "1");
    let started = sdl2::init().and_then(|sdl| {
        let video = sdl.video()?;
        let events = sdl.event_pump()?;
        // Without sound the window still works; opening a device says why.
        let devices = Devices::new(sdl.clone());
        Ok((sdl, video, events, devices))
    });
    let (_sdl, video, mut events, devices) = match started {
        Ok(parts) => parts,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    // Shared with the window, which serves the commands while it is open.
    let devices = Rc::new(RefCell::new(devices));
    // The sender `wake` keeps this channel open, so the loop ends with the
    // process.
    while let Ok(command) = commands.recv() {
        let opening = match command {
            Command::Open(opening) => opening,
            Command::Sound(command) => {
                devices.borrow_mut().obey(command);
                continue;
            }
            _ => continue,
        };
        // Events of an earlier window are not this one's.
        for _ in events.poll_iter() {}
        if let Some(mut window) = Window::open(*opening, wake, Rc::clone(&devices)) {
            window.serve(&video, commands, &mut events);
            let asked = window.done.take();
            // The decoder is gone before the handle goes on.
            drop(window);
            if let Some(done) = asked {
                let _ = done.send(());
            }
        }
    }
}

/// One window, from its opening until its handle closes it.
struct Window {
    /// Decodes the video.
    decoder: Box<dyn Decoder>,
    /// The newest picture.
    slot: Slot,
    /// State shared with the handle.
    shared: Arc<Shared>,
    /// Where pointer events go.
    pointers: SyncSender<PointerEvent>,
    /// Where key events go.
    keys: SyncSender<(&'static str, bool)>,
    /// Width and height of the video without margins.
    content: (u16, u16),
    /// Columns and rows of margins, half on each side.
    margins: (u16, u16),
    /// Width and height of the window.
    size: (u32, u32),
    /// Whether the decoder failed and waits for a reset.
    broken: bool,
    /// Whether what is shown must be drawn again.
    redraw: bool,
    /// Who waits for the window to be gone.
    done: Option<Sender<()>>,
    /// The sound devices of the thread.
    devices: Rc<RefCell<Devices>>,
    /// Whether the button of the own screen is held.
    pressed: bool,
}

impl Window {
    /// Makes the decoder and tells the handle whether that worked.
    fn open(
        opening: Opening,
        wake: &Sender<Command>,
        devices: Rc<RefCell<Devices>>,
    ) -> Option<Self> {
        let slot = Slot::default();
        let pictures = PictureSender {
            slot: Arc::clone(&slot),
            wake: wake.clone(),
        };
        let decoder = match (opening.decoder)(pictures) {
            Ok(decoder) => decoder,
            Err(reason) => {
                let _ = opening.opened.send(Err(reason));
                return None;
            }
        };
        let (width, height) = opening.coded;
        let (columns, rows) = opening.margins;
        let content = (width.saturating_sub(columns), height.saturating_sub(rows));
        let _ = opening.opened.send(Ok(()));
        Some(Self {
            decoder,
            slot,
            shared: opening.shared,
            pointers: opening.pointers,
            keys: opening.keys,
            content,
            margins: opening.margins,
            size: (content.0.into(), content.1.into()),
            broken: false,
            redraw: false,
            done: None,
            devices,
            pressed: false,
        })
    }

    /// Serves the window until its handle closes it. The window on the screen
    /// appears with the first picture, or with the own screen if the phone asks
    /// for that before it sends one.
    fn serve(
        &mut self,
        video: &sdl2::VideoSubsystem,
        commands: &Receiver<Command>,
        events: &mut EventPump,
    ) {
        let first = loop {
            if !self.step(commands, events) {
                return;
            }
            let picture = self.picture();
            // Without a window there is no button to ask for the video with.
            if picture.is_some() || self.shared.own.load(Ordering::Relaxed) {
                break picture;
            }
        };
        let (width, height) = self.size;
        let canvas = video
            .window(TITLE, width, height)
            .resizable()
            .build()
            .map_err(|error| error.to_string())
            .and_then(|window| {
                window
                    .into_canvas()
                    .build()
                    .map_err(|error| error.to_string())
            });
        match canvas {
            Ok(mut canvas) => {
                let creator = canvas.texture_creator();
                self.draw_until_closed(&mut canvas, &creator, first, commands, events);
            }
            Err(reason) => {
                self.lose_window(reason);
                while self.step(commands, events) {}
            }
        }
    }

    /// Draws `first`, if there is one, and every picture after it.
    fn draw_until_closed(
        &mut self,
        canvas: &mut WindowCanvas,
        creator: &TextureCreator<WindowContext>,
        first: Option<Picture>,
        commands: &Receiver<Command>,
        events: &mut EventPump,
    ) {
        let mut texture: Option<Texture<'_>> = None;
        let mut next = first;
        // The own screen may be all there is to draw.
        self.redraw = true;
        loop {
            if let Some(picture) = next.take() {
                if let Err(reason) = update(&mut texture, creator, &picture) {
                    self.fail(reason);
                }
                self.redraw = true;
            }
            if std::mem::take(&mut self.redraw)
                && let Err(reason) = self.present(canvas, texture.as_ref())
            {
                self.lose_window(reason);
            }
            if !self.step(commands, events) {
                return;
            }
            if self.lost() {
                canvas.window_mut().hide();
            }
            next = self.picture();
        }
    }

    /// Draws the own screen, or else the video without its margins, as large
    /// as the window holds it in its shape. Black until there is a picture.
    ///
    /// # Errors
    ///
    /// The reason SDL gives.
    fn present(
        &self,
        canvas: &mut WindowCanvas,
        texture: Option<&Texture<'_>>,
    ) -> Result<(), String> {
        if self.shared.own.load(Ordering::Relaxed) {
            return own::draw(canvas, self.size);
        }
        let (columns, rows) = self.margins;
        let source = Rect::new(
            i32::from(columns / 2),
            i32::from(rows / 2),
            self.content.0.into(),
            self.content.1.into(),
        );
        let place = Place::of(self.size, self.content);
        canvas.set_draw_color(Color::BLACK);
        canvas.clear();
        if let Some(texture) = texture {
            canvas.copy(texture, source, place.rect())?;
        }
        canvas.present();
        Ok(())
    }

    /// Waits for a command for at most [`EVENT_INTERVAL`], does it and those
    /// that wait behind it, and handles the events of the window. Returns false
    /// once the window is to close.
    fn step(&mut self, commands: &Receiver<Command>, events: &mut EventPump) -> bool {
        let first = match commands.recv_timeout(EVENT_INTERVAL) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return false,
        };
        for command in first
            .into_iter()
            .chain(commands.try_iter().take(MAX_COMMANDS_A_TURN))
        {
            if !self.obey(command) {
                return false;
            }
        }
        for event in events.poll_iter() {
            self.on_event(&event);
        }
        if let Err(reason) = self.decoder.check()
            && !self.broken
        {
            self.fail(reason);
        }
        self.devices.borrow().check();
        self.note_held();
        true
    }

    /// Says how much video waits inside the decoder.
    fn note_held(&self) {
        self.shared
            .held
            .store(self.decoder.waiting(), Ordering::Relaxed);
    }

    /// Does what `command` asks. Returns false if it asks to close.
    fn obey(&mut self, command: Command) -> bool {
        match command {
            Command::Data(stream, data) => {
                self.decode(stream, &data);
                self.note_held();
            }
            Command::Reset(done) => {
                self.broken = false;
                let reset = self.decoder.reset();
                // Before the answer: the caller pushes as soon as it has it.
                self.note_held();
                let _ = done.send(reset);
                // What the old stream left is not shown.
                self.picture();
            }
            Command::Inject(event) => self.on_event(&event),
            Command::Close(done) => {
                self.done = Some(done);
                return false;
            }
            // A second window is not opened while one is served.
            Command::Open(opening) => {
                let _ = opening
                    .opened
                    .send(Err("a window is already open".to_owned()));
            }
            Command::Picture => {}
            Command::OwnScreen => {
                // What was down on the video is not down on the new screen.
                if self.shared.own.load(Ordering::Relaxed) {
                    self.cancel_pointers();
                }
                self.pressed = false;
                self.redraw = true;
            }
            Command::Sound(command) => self.devices.borrow_mut().obey(command),
        }
        true
    }

    /// Gives `data` to the decoder if it is of the stream that runs.
    fn decode(&mut self, stream: u64, data: &[u8]) {
        self.shared.waiting.fetch_sub(data.len(), Ordering::Relaxed);
        if self.broken || stream != self.shared.stream.load(Ordering::Relaxed) {
            return;
        }
        if let Err(reason) = self.decoder.decode(data) {
            self.fail(reason);
        }
    }

    /// Takes the newest picture, if one waits.
    fn picture(&mut self) -> Option<Picture> {
        self.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Ends the stream until a reset.
    fn fail(&mut self, reason: String) {
        self.broken = true;
        *self
            .shared
            .failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(reason);
    }

    /// Ends the window for good.
    fn lose_window(&mut self, reason: String) {
        self.shared
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(reason);
    }

    /// Returns whether the window is gone.
    fn lost(&self) -> bool {
        self.shared
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Takes note of one event of the window.
    fn on_event(&mut self, event: &Event) {
        match *event {
            Event::Quit { .. }
            | Event::Window {
                win_event: WindowEvent::Close,
                ..
            } => self.lose_window("the window was closed".to_owned()),
            Event::Window { win_event, .. } => self.on_window(win_event),
            // Before the keys of the head unit: the phone is not on this screen.
            Event::KeyDown {
                keycode: Some(Keycode::Return),
                repeat: false,
                ..
            } if self.shared.own.load(Ordering::Relaxed) => self.leave_own_screen(),
            Event::KeyDown {
                keycode: Some(keycode),
                repeat: false,
                ..
            } => self.key(keycode, true),
            Event::KeyUp {
                keycode: Some(keycode),
                ..
            } => self.key(keycode, false),
            _ if self.shared.own.load(Ordering::Relaxed) => self.press_button(event),
            _ => {
                if let Some(pointer) = self.pointer(event)
                    && self.pointers.try_send(pointer).is_err()
                {
                    self.shared.pointers_lost.store(true, Ordering::Relaxed);
                }
            }
        }
    }

    /// Takes note of a change of the window itself.
    fn on_window(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::SizeChanged(width, height) => {
                if let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) {
                    self.size = (width, height);
                    self.redraw = true;
                }
            }
            WindowEvent::Exposed => self.redraw = true,
            // A release after this goes to another window, and a desktop that
            // takes a touch away sends none.
            WindowEvent::FocusLost => {
                self.shared.keys_lost.store(true, Ordering::Relaxed);
                self.cancel_pointers();
            }
            _ => {}
        }
    }

    /// Lifts every finger.
    fn cancel_pointers(&mut self) {
        if self.pointers.try_send(PointerEvent::Cancel).is_err() {
            self.shared.pointers_lost.store(true, Ordering::Relaxed);
        }
    }

    /// Goes back to the video if `event` lets go of the button of the own
    /// screen after pressing it; on the release, so that nothing of the tap
    /// reaches the phone.
    fn press_button(&mut self, event: &Event) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "a finger is at a fraction of a window of a few thousand pixels"
        )]
        let finger = |x: f32, y: f32| {
            (
                (x * self.size.0 as f32) as i32,
                (y * self.size.1 as f32) as i32,
            )
        };
        let (down, (x, y)) = match *event {
            Event::MouseButtonDown {
                which,
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } if which != TOUCH_MOUSE_ID => (true, (x, y)),
            Event::MouseButtonUp {
                which,
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } if which != TOUCH_MOUSE_ID => (false, (x, y)),
            Event::FingerDown { x, y, .. } => (true, finger(x, y)),
            Event::FingerUp { x, y, .. } => (false, finger(x, y)),
            _ => return,
        };
        let on = own::on_button(self.size, x, y);
        if down {
            self.pressed = on;
        } else if std::mem::take(&mut self.pressed) && on {
            self.leave_own_screen();
        }
    }

    /// Asks for the video again in place of the own screen.
    fn leave_own_screen(&mut self) {
        self.shared.asked.fetch_add(1, Ordering::Relaxed);
        // After the count, so that whoever sees the video wanted sees it too.
        self.shared.own.store(false, Ordering::Release);
        self.redraw = true;
    }

    /// Queues the press (`down`) or release of `keycode`, if it is a key of the
    /// head unit.
    fn key(&mut self, keycode: Keycode, down: bool) {
        let Some(name) = name(keycode) else {
            return;
        };
        if self.keys.try_send((name, down)).is_err() {
            self.shared.keys_lost.store(true, Ordering::Relaxed);
        }
    }

    /// Returns what `event` says about the mouse or a finger, if it is about
    /// one.
    fn pointer(&self, event: &Event) -> Option<PointerEvent> {
        let place = Place::of(self.size, self.content);
        let video = |x: f64, y: f64| {
            let (x, y) = place.video(x, y);
            let (columns, rows) = self.margins;
            (x + f64::from(columns / 2), y + f64::from(rows / 2))
        };
        // A finger is at a fraction of the window.
        let finger = |x: f32, y: f32| {
            video(
                f64::from(x) * f64::from(self.size.0),
                f64::from(y) * f64::from(self.size.1),
            )
        };
        // Only the low bits tell fingers apart that are down together.
        let id = |finger: i64| u32::try_from(finger & i64::from(u32::MAX)).unwrap_or(0);
        Some(match *event {
            Event::MouseButtonDown {
                which,
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } if which != TOUCH_MOUSE_ID => {
                let (x, y) = video(x.into(), y.into());
                PointerEvent::MousePress { x, y }
            }
            Event::MouseButtonUp {
                which,
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } if which != TOUCH_MOUSE_ID => {
                let (x, y) = video(x.into(), y.into());
                PointerEvent::MouseRelease { x, y }
            }
            Event::MouseMotion { which, x, y, .. } if which != TOUCH_MOUSE_ID => {
                let (x, y) = video(x.into(), y.into());
                PointerEvent::MouseMove { x, y }
            }
            Event::FingerDown {
                finger_id, x, y, ..
            } => {
                let (x, y) = finger(x, y);
                PointerEvent::Down {
                    id: id(finger_id),
                    x,
                    y,
                }
            }
            Event::FingerMotion {
                finger_id, x, y, ..
            } => {
                let (x, y) = finger(x, y);
                PointerEvent::Move {
                    id: id(finger_id),
                    x,
                    y,
                }
            }
            Event::FingerUp {
                finger_id, x, y, ..
            } => {
                let (x, y) = finger(x, y);
                PointerEvent::Up {
                    id: id(finger_id),
                    x,
                    y,
                }
            }
            _ => return None,
        })
    }
}

/// Where the video lies in a window: in the middle, as large as it fits in its
/// shape.
struct Place {
    /// Columns left of the video.
    left: f64,
    /// Rows above the video.
    top: f64,
    /// Pixels of the window for one of the video.
    scale: f64,
    /// Width and height of the video in the window.
    size: (f64, f64),
}

impl Place {
    /// Returns the place of a video of `content` in a window of `window`.
    fn of(window: (u32, u32), content: (u16, u16)) -> Self {
        let (width, height) = (f64::from(content.0.max(1)), f64::from(content.1.max(1)));
        let scale = (f64::from(window.0) / width)
            .min(f64::from(window.1) / height)
            .max(f64::MIN_POSITIVE);
        let size = (width * scale, height * scale);
        Self {
            left: (f64::from(window.0) - size.0) / 2.0,
            top: (f64::from(window.1) - size.1) / 2.0,
            scale,
            size,
        }
    }

    /// Returns the pixel of the video at `x`, `y` of the window, which may lie
    /// outside the video.
    fn video(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - self.left) / self.scale, (y - self.top) / self.scale)
    }

    /// Returns the place as SDL takes it.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the values are within a window"
    )]
    fn rect(&self) -> Rect {
        Rect::new(
            self.left as i32,
            self.top as i32,
            self.size.0 as u32,
            self.size.1 as u32,
        )
    }
}

/// Puts `picture` into `texture`, which is made anew if the size changed.
///
/// # Errors
///
/// The reason, if the picture cannot be drawn.
fn update<'a>(
    texture: &mut Option<Texture<'a>>,
    creator: &'a TextureCreator<WindowContext>,
    picture: &Picture,
) -> Result<(), String> {
    let (width, height) = (picture.width, picture.height);
    let drawable = |side: u32| side > 0 && side <= MAX_SIDE && side.is_multiple_of(2);
    if !drawable(width) || !drawable(height) {
        return Err(format!("a picture of {width}x{height} cannot be drawn"));
    }
    let fits = texture.as_ref().is_some_and(|texture| {
        let size = texture.query();
        (size.width, size.height) == (width, height)
    });
    if !fits {
        let made = creator
            .create_texture_streaming(PixelFormatEnum::IYUV, width, height)
            .map_err(|error| error.to_string())?;
        *texture = Some(made);
    }
    let Some(texture) = texture else {
        return Ok(());
    };
    let [y, u, v] = &picture.planes;
    let [y_stride, u_stride, v_stride] = picture.strides;
    texture
        .update_yuv(None, y, y_stride, u, u_stride, v, v_stride)
        .map_err(|error| error.to_string())
}

/// Returns the name of the head unit key that `keycode` is, as
/// [`KeyTracker`](crate::KeyTracker) takes it.
fn name(keycode: Keycode) -> Option<&'static str> {
    Some(match keycode {
        Keycode::Home => "Home",
        Keycode::Escape => "Escape",
        Keycode::Up => "Up",
        Keycode::Down => "Down",
        Keycode::Left => "Left",
        Keycode::Right => "Right",
        Keycode::Return => "Return",
        Keycode::Space => "space",
        Keycode::N => "n",
        Keycode::P => "p",
        Keycode::M => "m",
        Keycode::LeftBracket => "bracketleft",
        Keycode::RightBracket => "bracketright",
        _ => return None,
    })
}
