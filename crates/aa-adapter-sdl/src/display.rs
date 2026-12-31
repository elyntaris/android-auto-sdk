//! The handle of the window, which the session holds.
//!
//! Responsibilities: the video output, touch source and key source of
//! `aa-platform` over the thread of the window, and the bound on video that
//! waits.
//!
//! Does not own: the window itself (see `thread`).
//!
//! Dependencies: `aa-platform`, the `thread`, `tracker` and `keys` modules.
//!
//! Constraints: pushing and polling never block.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use aa_platform::{KeySample, KeySource, TouchSample, TouchSource, VideoError, VideoOutput};
use sdl2::event::Event;

use crate::decoder::{Decoder, PictureSender};
use crate::thread::{Command, Opening, Shared};
use crate::{KeyTracker, PointerEvent, TouchTracker};

/// Most bytes of video that wait to be decoded (4 MiB, the largest message of
/// the core by default). Project default.
const MAX_WAITING_BYTES: usize = 4 * 1024 * 1024;
/// Longest wait for the thread to close a window, so that a stuck decoder does
/// not hold the program up. Project default.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Most window events that wait to be read; more are dropped, and the fingers
/// lifted. Far above what arrives between two turns of a session loop.
const MAX_WAITING_EVENTS: usize = 256;

/// The running SDL thread. Make one per process.
///
/// `Send` and `Sync`; a clone is the same thread.
///
/// Satisfies: F-08, DS-11
#[derive(Clone, Debug)]
pub struct Sdl {
    /// Where the commands of the thread go.
    commands: Sender<Command>,
}

impl Sdl {
    /// Returns where the commands of the thread go.
    pub(crate) fn commands(&self) -> &Sender<Command> {
        &self.commands
    }

    /// Starts SDL on a thread of its own, on the display of the environment.
    /// SDL does not take over the signals of the process.
    ///
    /// # Errors
    ///
    /// The reason, if there is no display that SDL can use.
    ///
    /// Satisfies: F-08
    pub fn start() -> Result<Self, String> {
        Ok(Self {
            commands: crate::thread::start()?,
        })
    }

    /// Returns a window for video of `coded` pixels, of which `margins` columns
    /// and rows, half on each side, are not shown. `decoder` is called on the
    /// thread of the window. The window appears with the first picture, or with
    /// the own screen if that is asked for first. One window can be open at a
    /// time.
    ///
    /// # Errors
    ///
    /// [`VideoError::Closed`] with the reason if the decoder cannot be made or
    /// a window is already open.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use aa_adapter_sdl::{Decoder, Sdl};
    /// use aa_platform::VideoOutput;
    ///
    /// /// Takes the video and shows nothing; a real one sends pictures.
    /// struct Discard;
    ///
    /// impl Decoder for Discard {
    ///     fn decode(&mut self, _data: &[u8]) -> Result<(), String> {
    ///         Ok(())
    ///     }
    ///     fn reset(&mut self) -> Result<(), String> {
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let sdl = Sdl::start()?;
    /// let mut window = sdl.display((800, 480), (0, 0), |_pictures| Ok(Box::new(Discard)))?;
    /// window.push(&[0, 0, 0, 1], None)?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// Satisfies: F-08, F-09, DS-11
    pub fn display(
        &self,
        coded: (u16, u16),
        margins: (u16, u16),
        decoder: impl FnOnce(PictureSender) -> Result<Box<dyn Decoder>, String> + Send + 'static,
    ) -> Result<SdlDisplay, VideoError> {
        let shared = Arc::new(Shared::default());
        let (pointer_sender, pointers) = sync_channel(MAX_WAITING_EVENTS);
        let (key_sender, pressed) = sync_channel(MAX_WAITING_EVENTS);
        let (opened, answer) = channel();
        let opening = Opening {
            coded,
            margins,
            decoder: Box::new(decoder),
            shared: Arc::clone(&shared),
            pointers: pointer_sender,
            keys: key_sender,
            opened,
        };
        let gone = || VideoError::Closed("the SDL thread ended".to_owned());
        self.commands
            .send(Command::Open(Box::new(opening)))
            .map_err(|_| gone())?;
        answer
            .recv()
            .map_err(|_| gone())?
            .map_err(VideoError::Closed)?;
        let (width, height) = coded;
        Ok(SdlDisplay {
            commands: self.commands.clone(),
            shared,
            events: pointers,
            tracker: TouchTracker::new(width, height).with_margins(margins.0, margins.1),
            touches: VecDeque::new(),
            pressed,
            keys: KeyTracker::default(),
            samples: VecDeque::new(),
        })
    }
}

/// A window that shows the phone's video and takes touches and keys on it.
/// Closed when dropped.
///
/// `Send`, not `Sync`.
///
/// Satisfies: F-08, F-09, F-14, DS-11
#[derive(Debug)]
pub struct SdlDisplay {
    /// Where the commands of the thread go.
    commands: Sender<Command>,
    /// State shared with the thread.
    shared: Arc<Shared>,
    /// Pointer events of the window.
    events: Receiver<PointerEvent>,
    /// The fingers that are down.
    tracker: TouchTracker,
    /// Touches made from events and not yet taken.
    touches: VecDeque<TouchSample>,
    /// Presses (`true`) and releases of named keys.
    pressed: Receiver<(&'static str, bool)>,
    /// The keys that are held.
    keys: KeyTracker,
    /// Key events made and not yet taken.
    samples: VecDeque<KeySample>,
}

impl SdlDisplay {
    /// Handles `event` as if the window had it: for tests, and for a program
    /// that reads another input device.
    pub fn inject(&mut self, event: Event) {
        // A thread that ended is reported by `check`.
        let _ = self.commands.send(Command::Inject(Box::new(event)));
    }

    /// Shows the head unit's own screen with a button that leads back (`own`),
    /// or the video again. Use it when the phone asks for that screen, and
    /// follow [`video_wanted`](Self::video_wanted). Never blocks.
    ///
    /// Satisfies: F-08, DS-11
    pub fn set_own_screen(&mut self, own: bool) {
        let was = self.shared.own.swap(own, Ordering::Relaxed);
        if was == own {
            return;
        }
        if !own {
            self.shared.asked.fetch_add(1, Ordering::Relaxed);
        }
        // A thread that ended is reported by `check`.
        let _ = self.commands.send(Command::OwnScreen);
    }

    /// Shows the own screen when the phone asks for the head unit's, and the
    /// video when it asks to show that again. A session that closed leaves the
    /// own screen too. Other events change nothing.
    ///
    /// Satisfies: F-08, DS-11
    pub fn follow(&mut self, event: &aa_core::Event) {
        match *event {
            aa_core::Event::VideoFocusRequested { native, .. } => self.set_own_screen(native),
            aa_core::Event::Closed(_) => self.drop_own_screen(),
            _ => {}
        }
    }

    /// Ends the own screen without counting it as asked: a new session needs
    /// no pause before its video.
    fn drop_own_screen(&mut self) {
        if self.shared.own.swap(false, Ordering::Relaxed) {
            // A thread that ended is reported by `check`.
            let _ = self.commands.send(Command::OwnScreen);
        }
    }

    /// Returns how often the video was asked for again after the own screen,
    /// and whether it is wanted.
    ///
    /// Satisfies: F-08, DS-11
    #[must_use]
    pub fn video_wanted(&self) -> (u64, bool) {
        // Pairs with the thread, which counts before it shows the video.
        let wanted = !self.shared.own.load(Ordering::Acquire);
        (self.shared.asked.load(Ordering::Relaxed), wanted)
    }

    /// Returns why the window is gone, if it is.
    ///
    /// # Errors
    ///
    /// [`VideoError::Closed`] from the end on.
    fn open(&self) -> Result<(), VideoError> {
        let closed = self
            .shared
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        closed
            .as_ref()
            .map_or(Ok(()), |reason| Err(VideoError::Closed(reason.clone())))
    }
}

impl VideoOutput for SdlDisplay {
    /// Resets the decoder and drops the video that waits, so that the next data
    /// is a new stream. Waits for the thread of the window.
    ///
    /// # Errors
    ///
    /// [`VideoError::Closed`] if the window is gone or the decoder does not
    /// start again.
    ///
    /// Satisfies: F-07, F-08, DS-11
    fn restart(&mut self) -> Result<(), VideoError> {
        self.open()?;
        self.shared.stream.fetch_add(1, Ordering::Relaxed);
        let gone = || VideoError::Closed("the SDL thread ended".to_owned());
        let (done, answer) = channel();
        self.commands
            .send(Command::Reset(done))
            .map_err(|_| gone())?;
        answer
            .recv()
            .map_err(|_| gone())?
            .map_err(VideoError::Closed)?;
        // A failure of the old stream is over.
        *self
            .shared
            .failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }

    /// Queues a copy of `data` for the decoder. The time is not used: each
    /// picture is shown when it is ready.
    ///
    /// # Errors
    ///
    /// [`VideoError::Full`] if more than 4 MiB already wait,
    /// [`VideoError::Stream`] if the stream failed and
    /// [`VideoError::Closed`] if the window is gone.
    ///
    /// Satisfies: F-08, Q-02, DS-11
    fn push(&mut self, data: &[u8], _timestamp_us: Option<u64>) -> Result<(), VideoError> {
        self.check()?;
        let waiting = self.shared.waiting.load(Ordering::Relaxed);
        if waiting + self.shared.held.load(Ordering::Relaxed) > MAX_WAITING_BYTES {
            return Err(VideoError::Full);
        }
        self.shared.waiting.fetch_add(data.len(), Ordering::Relaxed);
        let stream = self.shared.stream.load(Ordering::Relaxed);
        self.commands
            .send(Command::Data(stream, data.to_vec()))
            .map_err(|_| VideoError::Closed("the SDL thread ended".to_owned()))
    }

    /// Says whether the window is there and the stream runs.
    ///
    /// # Errors
    ///
    /// [`VideoError::Closed`] once the window is gone, and
    /// [`VideoError::Stream`] once for a failed stream.
    ///
    /// Satisfies: F-07, F-08, DS-11
    fn check(&mut self) -> Result<(), VideoError> {
        self.open()?;
        let failed = self
            .shared
            .failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        failed.map_or(Ok(()), |reason| Err(VideoError::Stream(reason)))
    }
}

impl TouchSource for SdlDisplay {
    /// Returns the oldest touch that waits, or `None`.
    ///
    /// Satisfies: F-09, DS-11
    fn poll_touch(&mut self) -> Option<TouchSample> {
        while let Ok(event) = self.events.try_recv() {
            self.touches.extend(self.tracker.handle(event));
        }
        if self.shared.pointers_lost.swap(false, Ordering::Relaxed) {
            self.touches
                .extend(self.tracker.handle(PointerEvent::Cancel));
        }
        self.touches.pop_front()
    }

    /// Drops the fingers, the events and the touches that wait, and leaves the
    /// own screen, so that a new session starts with the video.
    ///
    /// Satisfies: F-07, F-09, DS-11
    fn reset_touch(&mut self) {
        while self.events.try_recv().is_ok() {}
        self.shared.pointers_lost.store(false, Ordering::Relaxed);
        self.tracker.handle(PointerEvent::Cancel);
        self.touches.clear();
        self.drop_own_screen();
    }
}

impl KeySource for SdlDisplay {
    /// Returns the oldest key event that waits, or `None`.
    ///
    /// Satisfies: F-14, DS-11
    fn poll_key(&mut self) -> Option<KeySample> {
        let now = Instant::now();
        while let Ok((name, down)) = self.pressed.try_recv() {
            self.samples.extend(self.keys.handle(name, down, now));
        }
        // After the queue, so that the press of a repeat is seen first.
        self.samples.extend(self.keys.due(now));
        if self.shared.keys_lost.swap(false, Ordering::Relaxed) {
            self.samples.extend(self.keys.release_all());
        }
        self.samples.pop_front()
    }

    /// Drops the held keys and the events that wait.
    ///
    /// Satisfies: F-07, F-14, DS-11
    fn reset_keys(&mut self) {
        while self.pressed.try_recv().is_ok() {}
        self.shared.keys_lost.store(false, Ordering::Relaxed);
        self.keys = KeyTracker::default();
        self.samples.clear();
    }
}

impl Drop for SdlDisplay {
    /// Closes the window and waits, for at most 2 seconds, until it and its
    /// decoder are gone.
    fn drop(&mut self) {
        let (done, gone) = channel();
        // A thread that ended has no window left.
        if self.commands.send(Command::Close(done)).is_ok() {
            let _ = gone.recv_timeout(CLOSE_TIMEOUT);
        }
    }
}
