//! Tests of the SDL window on SDL's dummy video driver.
//!
//! Responsibilities: that video reaches the decoder, the bound and the errors
//! of the video, and that events of the window become touches and keys.
//!
//! Does not own: decoding, a real window, or the tracking rules (see
//! `tracker.rs` and `keys.rs`).
//!
//! Dependencies: SDL2, `aa-platform`.
//!
//! Constraints: no display. SDL runs on one thread for the whole process, with
//! one window at a time, so the tests take turns.

#![cfg(feature = "sdl")]

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use aa_adapter_sdl::{Decoder, Picture, PictureSender, Sdl, SdlDisplay};
use aa_core::{CloseReason, Event as SessionEvent, Key, TouchAction, TouchPointer};
use aa_platform::{KeySample, KeySource, TouchSample, TouchSource, VideoError, VideoOutput};
use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::{Keycode, Mod};
use sdl2::mouse::MouseButton;

/// Longest wait for the SDL thread, far above what it needs.
const PATIENCE: Duration = Duration::from_secs(10);
/// Coded size of the video of the tests, in pixels.
const CODED: (u16, u16) = (800, 480);

/// More bytes than the window lets wait.
const BACKLOG: usize = 5 * 1024 * 1024;

/// What the fake decoder was given.
#[derive(Debug, PartialEq)]
enum Call {
    /// Video.
    Data(Vec<u8>),
    /// A reset.
    Reset,
    /// The thread looked at the decoder after giving it video.
    Looked,
    /// The decoder was dropped.
    Dropped,
}

/// A decoder that notes its calls and shows a grey picture for each piece of
/// data. Data `b"bad"` fails; data `b"stall"` waits until the test lets it go.
struct Fake {
    /// Where the calls are noted.
    calls: Sender<Call>,
    /// Where pictures go.
    pictures: PictureSender,
    /// Held by a test that stalls the decoder.
    stall: Receiver<()>,
    /// Whether video arrived since the last look.
    fed: bool,
    /// Whether looks are noted.
    looks: bool,
    /// Bytes said to wait inside, from `b"backlog"` until a reset.
    waits: usize,
}

impl Decoder for Fake {
    /// Notes the data, waits if it says to, and shows a grey picture.
    fn decode(&mut self, data: &[u8]) -> Result<(), String> {
        self.fed = true;
        self.looks |= data.starts_with(b"stall");
        if data == b"backlog" {
            self.waits = BACKLOG;
        }
        let _ = self.calls.send(Call::Data(data.to_vec()));
        if data.starts_with(b"stall") {
            let _ = self.stall.recv_timeout(PATIENCE);
        }
        if data == b"bad" {
            return Err("bad data".to_owned());
        }
        self.pictures.send(grey(CODED));
        Ok(())
    }

    /// Notes the reset.
    fn reset(&mut self) -> Result<(), String> {
        self.waits = 0;
        let _ = self.calls.send(Call::Reset);
        Ok(())
    }

    /// The bytes said to wait.
    fn waiting(&self) -> usize {
        self.waits
    }

    /// Notes a look that follows video, once a test has stalled the decoder.
    fn check(&mut self) -> Result<(), String> {
        if std::mem::take(&mut self.fed) && self.looks {
            let _ = self.calls.send(Call::Looked);
        }
        Ok(())
    }
}

impl Drop for Fake {
    /// Notes that the decoder is gone.
    fn drop(&mut self) {
        let _ = self.calls.send(Call::Dropped);
    }
}

/// Returns a grey picture of `size`.
fn grey((width, height): (u16, u16)) -> Picture {
    let (width, height) = (usize::from(width), usize::from(height));
    let chroma = vec![128; width / 2 * (height / 2)];
    Picture {
        width: width.try_into().expect("width"),
        height: height.try_into().expect("height"),
        planes: [vec![128; width * height], chroma.clone(), chroma],
        strides: [width, width / 2, width / 2],
    }
}

/// A window with a fake decoder, and the turn of its test.
struct Window {
    /// The window under test. Dropped before the turn is given up.
    display: SdlDisplay,
    /// The calls of the decoder.
    calls: Receiver<Call>,
    /// Lets a stalled decoder go.
    go: Sender<()>,
    /// Keeps other tests out.
    _turn: MutexGuard<'static, ()>,
}

/// Returns a window of the video `CODED` with `margins`, once its turn has
/// come.
fn window(margins: (u16, u16)) -> Window {
    static SDL: OnceLock<Sdl> = OnceLock::new();
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let sdl = SDL.get_or_init(|| {
        sdl2::hint::set("SDL_VIDEODRIVER", "dummy");
        Sdl::start().expect("SDL")
    });
    let (noted, calls) = channel();
    let (go, stall) = channel();
    let display = sdl
        .display(CODED, margins, move |pictures| {
            Ok(Box::new(Fake {
                calls: noted,
                pictures,
                stall,
                fed: false,
                looks: false,
                waits: 0,
            }))
        })
        .expect("window");
    Window {
        display,
        calls,
        go,
        _turn: turn,
    }
}

/// Waits until `done` returns true.
///
/// # Panics
///
/// Panics after [`PATIENCE`].
fn wait_until(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "the window did not get there");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Returns a press or release of the first mouse button at `x`, `y` of the
/// window.
fn mouse(down: bool, x: i32, y: i32) -> Event {
    let (timestamp, window_id, which, clicks) = (0, 0, 0, 1);
    let mouse_btn = MouseButton::Left;
    if down {
        Event::MouseButtonDown {
            timestamp,
            window_id,
            which,
            mouse_btn,
            clicks,
            x,
            y,
        }
    } else {
        Event::MouseButtonUp {
            timestamp,
            window_id,
            which,
            mouse_btn,
            clicks,
            x,
            y,
        }
    }
}

/// Returns a press or release of `keycode`.
fn key(down: bool, keycode: Keycode) -> Event {
    let (timestamp, window_id, keymod, repeat) = (0, 0, Mod::NOMOD, false);
    let (keycode, scancode) = (Some(keycode), None);
    if down {
        Event::KeyDown {
            timestamp,
            window_id,
            keycode,
            scancode,
            keymod,
            repeat,
        }
    } else {
        Event::KeyUp {
            timestamp,
            window_id,
            keycode,
            scancode,
            keymod,
            repeat,
        }
    }
}

/// Returns the next `count` touches.
fn touches(display: &mut SdlDisplay, count: usize) -> Vec<TouchSample> {
    let mut all = Vec::new();
    wait_until(|| {
        all.extend(display.poll_touch());
        all.len() >= count
    });
    all
}

/// The data reaches the decoder, piece by piece and in order.
///
/// Test case: TC-415
/// Verifies: F-08, DS-11
#[test]
fn video_reaches_the_decoder() {
    let mut window = window((0, 0));
    window.display.push(b"one", None).expect("push");
    window.display.push(b"two", Some(1)).expect("push");
    for data in [&b"one"[..], b"two"] {
        let call = window.calls.recv_timeout(PATIENCE);
        assert_eq!(call, Ok(Call::Data(data.to_vec())));
    }
    assert_eq!(window.display.check(), Ok(()));
}

/// Video that waits for a decoder that does not keep up is bounded.
///
/// Test case: TC-416
/// Verifies: Q-02
#[test]
fn waiting_video_is_bounded() {
    let mut window = window((0, 0));
    window.display.push(b"stall", None).expect("push");
    // Once the decoder has it, nothing waits.
    window.calls.recv_timeout(PATIENCE).expect("call");
    let piece = vec![0; 1024 * 1024];
    let taken = (0..10)
        .take_while(|_| window.display.push(&piece, Some(1)).is_ok())
        .count();
    // Video is taken while no more than 4 MiB wait.
    assert_eq!(taken, 5);
    assert_eq!(window.display.push(&piece, Some(1)), Err(VideoError::Full));
    let _ = window.go.send(());
}

/// A failure of the decoder is told once and ends the stream until a restart,
/// which resets the decoder.
///
/// Test case: TC-417
/// Verifies: F-07, F-08
#[test]
fn a_bad_stream_can_be_started_again() {
    let mut window = window((0, 0));
    window.display.push(b"bad", Some(1)).expect("push");
    let mut told = Ok(());
    wait_until(|| {
        told = window.display.check();
        told.is_err()
    });
    assert!(matches!(told, Err(VideoError::Stream(_))), "{told:?}");
    assert_eq!(window.display.check(), Ok(()));
    window.display.restart().expect("restart");
    window.display.push(b"good", Some(2)).expect("push");
    let calls: Vec<Call> = (0..3)
        .map(|_| window.calls.recv_timeout(PATIENCE).expect("call"))
        .collect();
    let expected = [
        Call::Data(b"bad".to_vec()),
        Call::Reset,
        Call::Data(b"good".to_vec()),
    ];
    assert_eq!(calls, expected);
}

/// Closing the window ends the video for good, also with no video arriving.
///
/// Test case: TC-418
/// Verifies: F-08
#[test]
fn a_closed_window_is_noticed() {
    let mut window = window((0, 0));
    assert_eq!(window.display.check(), Ok(()));
    window.display.inject(Event::Quit { timestamp: 0 });
    wait_until(|| window.display.check().is_err());
    for result in [window.display.check(), window.display.restart()] {
        assert!(matches!(result, Err(VideoError::Closed(_))), "{result:?}");
    }
    assert!(matches!(
        window.display.push(b"late", Some(1)),
        Err(VideoError::Closed(_))
    ));
}

/// The window shows the video without its margins, and a press is a touch on
/// that pixel, also in a resized window.
///
/// Test case: TC-419
/// Verifies: F-08, F-09
#[test]
fn a_press_is_a_touch_in_video_pixels() {
    let mut window = window((100, 40));
    window.display.inject(mouse(true, 4, 2));
    window.display.inject(mouse(false, 4, 2));
    let at = |action, x, y| TouchSample::new(action, 0, vec![TouchPointer::new(0, x, y)]);
    assert_eq!(
        touches(&mut window.display, 2),
        [at(TouchAction::Down, 4, 2), at(TouchAction::Up, 4, 2)]
    );
    // Twice the 700 by 440 of the video, with 100 columns to spare on each side.
    window.display.inject(Event::Window {
        timestamp: 0,
        window_id: 0,
        win_event: WindowEvent::SizeChanged(1600, 880),
    });
    window.display.inject(mouse(true, 108, 4));
    assert_eq!(
        touches(&mut window.display, 1),
        [at(TouchAction::Down, 4, 2)]
    );
}

/// Keys of the window are keys of a head unit.
///
/// Test case: TC-276
/// Verifies: F-14, F-07
#[test]
fn window_keys_are_reported() {
    let mut window = window((0, 0));
    window.display.inject(key(true, Keycode::Home));
    // A call that waits for the SDL thread, so that the key was handled.
    window.display.restart().expect("restart");
    window.display.reset_keys();
    window.display.inject(key(true, Keycode::Escape));
    window.display.inject(key(false, Keycode::Escape));
    for down in [true, false] {
        let mut sample = None;
        // A release is held back for a moment.
        wait_until(|| {
            sample = window.display.poll_key();
            sample.is_some()
        });
        let key = Key::Back;
        assert_eq!(sample, Some(KeySample::Key { key, down }));
    }
}

/// A finger that is down when the touches are reset is forgotten, with what it
/// did.
///
/// Test case: TC-209
/// Verifies: F-07, F-09
#[test]
fn reset_forgets_fingers() {
    let mut window = window((0, 0));
    window.display.inject(mouse(true, 4, 2));
    // A call that waits for the SDL thread, so that the press was handled.
    window.display.restart().expect("restart");
    window.display.reset_touch();
    window.display.inject(mouse(false, 4, 2));
    // A call that waits for the SDL thread, so that both events were handled.
    window.display.restart().expect("restart");
    assert_eq!(window.display.poll_touch(), None);
}

/// A finger whose release is lost because too many events waited is lifted.
///
/// Test case: TC-216
/// Verifies: F-09, Q-02
#[test]
fn a_lost_release_lifts_the_finger() {
    let mut window = window((0, 0));
    for _ in 0..1000 {
        window.display.inject(mouse(true, 4, 2));
    }
    window.display.inject(mouse(false, 4, 2));
    window.display.restart().expect("restart");
    let touches: Vec<TouchSample> = std::iter::from_fn(|| window.display.poll_touch()).collect();
    assert_eq!(
        touches.last().map(|touch| touch.action),
        Some(TouchAction::Up)
    );
}

/// Video that waits is all given to the decoder before the window is drawn
/// again, so that a slow window cannot fall behind the phone.
///
/// Test case: TC-433
/// Verifies: Q-02, F-08
#[test]
fn waiting_video_is_decoded_before_the_next_drawing() {
    let mut window = window((0, 0));
    window.display.push(b"stall", None).expect("push");
    window.calls.recv_timeout(PATIENCE).expect("call");
    for data in [&b"a"[..], b"b", b"c"] {
        window.display.push(data, Some(1)).expect("push");
    }
    let _ = window.go.send(());
    let calls: Vec<Call> = (0..3)
        .map(|_| window.calls.recv_timeout(PATIENCE).expect("call"))
        .collect();
    let expected = [b"a", b"b", b"c"].map(|data| Call::Data(data.to_vec()));
    assert_eq!(calls, expected);
}

/// A window is closed, and its decoder gone, once its handle is dropped.
///
/// Test case: TC-434
/// Verifies: F-07, F-08
#[test]
fn dropping_the_handle_closes_the_window() {
    let Window {
        display,
        calls,
        _turn,
        ..
    } = window((0, 0));
    drop(display);
    assert_eq!(calls.try_recv(), Ok(Call::Dropped));
}

/// A restart empties the backlog before it returns, so that the first video of
/// the new session is taken.
///
/// Test case: TC-435
/// Verifies: Q-02, F-07, F-08
#[test]
fn video_is_taken_at_once_after_a_restart() {
    let mut window = window((0, 0));
    for _ in 0..50 {
        window.display.push(b"backlog", None).expect("push");
        wait_until(|| window.display.push(b"more", None).is_err());
        window.display.restart().expect("restart");
        window.display.push(b"new", None).expect("push");
        window.display.restart().expect("restart");
    }
}

/// A finger whose release the window may never see is lifted when the window
/// loses the focus.
///
/// Test case: TC-436
/// Verifies: F-09
#[test]
fn a_finger_is_lifted_when_the_window_loses_the_focus() {
    let mut window = window((0, 0));
    window.display.push(b"a", None).expect("push");
    window.calls.recv_timeout(PATIENCE).expect("call");
    window.display.inject(mouse(true, 100, 100));
    let mut samples = Vec::new();
    wait_until(|| {
        samples.extend(window.display.poll_touch());
        !samples.is_empty()
    });
    window.display.inject(Event::Window {
        timestamp: 0,
        window_id: 0,
        win_event: WindowEvent::FocusLost,
    });
    wait_until(|| {
        samples.extend(window.display.poll_touch());
        samples.len() > 1
    });
    assert_eq!(samples.len(), 2);
    assert_ne!(samples[0], samples[1]);
}

/// Presses and releases the first mouse button at `x`, `y` of the window, and
/// returns once the window has taken both.
fn click(window: &mut Window, x: i32, y: i32) {
    window.display.inject(mouse(true, x, y));
    window.display.inject(mouse(false, x, y));
    // A restart is answered after what was sent before it.
    window.display.restart().expect("restart");
}

/// On the head unit's own screen the video is not wanted and no tap reaches the
/// phone. Only a tap on the button in the middle goes back.
///
/// Test case: TC-457
/// Verifies: F-08, F-09
#[test]
fn only_the_button_leads_back_from_the_own_screen() {
    let mut window = window((0, 0));
    window.display.push(b"a", None).expect("push");
    assert_eq!(window.display.video_wanted(), (0, true));
    window.display.inject(mouse(true, 100, 100));
    let down = touches(&mut window.display, 1);
    window.display.set_own_screen(true);
    assert_eq!(window.display.video_wanted(), (0, false));
    // A finger that was down is lifted.
    let lifted = touches(&mut window.display, 1);
    assert_ne!(down, lifted);
    click(&mut window, 10, 10);
    assert_eq!(window.display.video_wanted(), (0, false));
    assert_eq!(window.display.poll_touch(), None);
    // A release of what was pressed elsewhere does not press the button.
    window.display.inject(mouse(false, 400, 240));
    window.display.restart().expect("restart");
    assert_eq!(window.display.video_wanted(), (0, false));
    click(&mut window, 400, 240);
    assert_eq!(window.display.video_wanted(), (1, true));
    assert_eq!(window.display.poll_touch(), None);
    // Taps are the phone's again.
    window.display.inject(mouse(true, 400, 240));
    assert_eq!(touches(&mut window.display, 1).len(), 1);
}

/// A phone that takes the screen back by itself asks for the video anew.
///
/// Test case: TC-458
/// Verifies: F-08
#[test]
fn the_phone_can_take_the_screen_back() {
    let mut window = window((0, 0));
    window.display.set_own_screen(false);
    assert_eq!(window.display.video_wanted(), (0, true));
    window.display.set_own_screen(true);
    window.display.set_own_screen(false);
    assert_eq!(window.display.video_wanted(), (1, true));
}

/// Enter presses the button too, and a new session starts with the video.
///
/// Test case: TC-459
/// Verifies: F-07, F-08, F-14
#[test]
fn the_own_screen_ends_with_enter_or_a_new_session() {
    let mut window = window((0, 0));
    window.display.push(b"a", None).expect("push");
    window.display.set_own_screen(true);
    window.display.inject(key(true, Keycode::Return));
    window.display.inject(key(false, Keycode::Return));
    window.display.restart().expect("restart");
    assert_eq!(window.display.video_wanted(), (1, true));
    assert_eq!(window.display.poll_key(), None);
    window.display.set_own_screen(true);
    // What a session does before it starts.
    window.display.reset_touch();
    assert_eq!(window.display.video_wanted(), (1, true));
}

/// The phone's request for the head unit's screen, and for its own again, is
/// followed.
///
/// Test case: TC-460
/// Verifies: F-08
#[test]
fn the_phone_says_which_screen_is_shown() {
    let mut window = window((0, 0));
    for (native, wanted) in [(true, (0, false)), (false, (1, true))] {
        window
            .display
            .follow(&SessionEvent::VideoFocusRequested { channel: 2, native });
        assert_eq!(window.display.video_wanted(), wanted);
    }
    // A lost phone leaves no screen to go back from.
    let native = true;
    window
        .display
        .follow(&SessionEvent::VideoFocusRequested { channel: 2, native });
    window
        .display
        .follow(&SessionEvent::Closed(CloseReason::LocalShutdown));
    assert_eq!(window.display.video_wanted(), (1, true));
}
