//! Speakers and microphone through the `PulseAudio` devices of `libavdevice`.
//!
//! Responsibilities: the audio output and input of `aa-platform`, the bound on
//! sound that waits, and one thread for each device.
//!
//! Does not own: which streams there are or how loud each should be.
//!
//! Dependencies: `aa-platform`, `FFmpeg` 7, a `PulseAudio` server (`PipeWire`
//! serves one).
//!
//! Constraints: pushing and polling never block; opening waits for the server,
//! at most [`OPEN_TIMEOUT`]. A server that does not answer in that time turns
//! audio off for the rest of the process. `FFmpeg` blocks while it plays and
//! records, so each device has a thread.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel, sync_channel,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use aa_platform::{AudioError, AudioInput, AudioOutput};
use ffmpeg_next::format::context::Output;
use ffmpeg_next::format::sample::Type;
use ffmpeg_next::{ChannelLayout, Dictionary, Packet, codec, device, encoder, format};

/// Bytes of one sample: signed 16 bits.
const SAMPLE_BYTES: u32 = 2;
/// Sound that the server holds before it plays it, in milliseconds. Project
/// default.
const SERVER_BUFFER_MS: &str = "200";
/// Parts of a second in the sound that starts playback and in a recorded piece:
/// 20 ms. Project default.
const PIECES_A_SECOND: u32 = 50;
/// Most recorded pieces that wait; newer ones are dropped. About a quarter of a
/// second, so that what is sent is never much older. Project default.
const MAX_RECORDED: usize = 12;
/// The name that stands for the default device.
const DEFAULT_DEVICE: &str = "default";
/// What a mixer calls a stream.
const STREAM_NAME: &str = "Android Auto";
/// Longest wait for a server to open a device; `FFmpeg` itself waits 30 s.
/// Project default.
const OPEN_TIMEOUT: Duration = Duration::from_secs(2);

/// Set once a server has not answered. Nothing is opened after that, so that no
/// session waits again and no more than one thread stays blocked.
static SILENT: AtomicBool = AtomicBool::new(false);

/// Where a device says why it stopped.
type Failure = Arc<Mutex<Option<String>>>;

/// Returns the failure of a device, if it has one.
fn failed(failure: &Failure) -> Result<(), AudioError> {
    let reason = failure
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    reason.map_or(Ok(()), |reason| Err(AudioError(reason)))
}

/// Keeps why a device stopped.
fn fail(failure: &Failure, reason: String) {
    *failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
}

/// Returns `error` as text.
fn reason(error: ffmpeg_next::Error) -> String {
    format!("PulseAudio: {error}")
}

/// Returns why nothing is opened once a server has not answered.
fn silent() -> AudioError {
    let seconds = OPEN_TIMEOUT.as_secs();
    AudioError(format!(
        "PulseAudio: no answer within {seconds} s; audio is off until the program restarts"
    ))
}

/// Runs `device` on a new thread and returns once it says that it is open. A
/// `device` that opens too late finds that nobody listens and must close.
///
/// # Errors
///
/// The reason the thread or the device cannot start, or that the server has not
/// answered, now or before.
fn start_thread(
    name: &str,
    device: impl FnOnce(Sender<Result<(), String>>) + Send + 'static,
) -> Result<(), AudioError> {
    if SILENT.load(Ordering::Relaxed) {
        return Err(silent());
    }
    let (opened, answer) = channel();
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || device(opened))
        .map_err(|error| AudioError(error.to_string()))?;
    match answer.recv_timeout(OPEN_TIMEOUT) {
        Ok(result) => result.map_err(AudioError),
        Err(RecvTimeoutError::Timeout) => {
            SILENT.store(true, Ordering::Relaxed);
            Err(silent())
        }
        Err(RecvTimeoutError::Disconnected) => Err(AudioError("the sound thread ended".to_owned())),
    }
}

/// Returns the options of a device on `server`, or on the default server.
fn options(server: Option<&str>) -> Dictionary<'static> {
    let mut options = Dictionary::new();
    if let Some(server) = server {
        options.set("server", server);
    }
    options
}

/// Returns an open output on the default device of `server`.
///
/// # Errors
///
/// The reason `FFmpeg` gives.
fn open_output(server: Option<&str>, rate_hz: u32, channels: u8) -> Result<Output, String> {
    ffmpeg_next::init().map_err(reason)?;
    // The name is a stream name here, but `FFmpeg` also opens it as a file.
    let mut output = format::output_as("/dev/null", "pulse").map_err(reason)?;
    let pcm = encoder::find(codec::Id::PCM_S16LE).ok_or("FFmpeg cannot write samples")?;
    let mut audio = codec::context::Context::new_with_codec(pcm)
        .encoder()
        .audio()
        .map_err(reason)?;
    audio.set_rate(i32::try_from(rate_hz).map_err(|error| error.to_string())?);
    audio.set_channel_layout(ChannelLayout::default(channels.into()));
    audio.set_format(format::Sample::I16(Type::Packed));
    let audio = audio.open_as(pcm).map_err(reason)?;
    output
        .add_stream(pcm)
        .map_err(reason)?
        .set_parameters(&audio);
    let mut options = options(server);
    options.set("stream_name", STREAM_NAME);
    options.set("buffer_duration", SERVER_BUFFER_MS);
    // Short sounds are played, not held until the buffer is full.
    let start = rate_hz * u32::from(channels) * SAMPLE_BYTES / PIECES_A_SECOND;
    options.set("prebuf", &start.to_string());
    output.write_header_with(options).map_err(reason)?;
    Ok(output)
}

/// What the playing thread shares with its handle.
struct Playback {
    /// What to write.
    samples: Receiver<Vec<u8>>,
    /// Bytes of one sample of every channel.
    frame_bytes: usize,
    /// Bytes that wait in `samples`.
    pending: Arc<AtomicUsize>,
    /// Set to end.
    stop: Arc<AtomicBool>,
    /// Where to say why it stopped.
    failure: Failure,
}

/// Writes what arrives to `output`, until it is told to stop, the handle is
/// gone or it fails, and then closes the device.
fn play(mut output: Output, playback: &Playback) {
    let mut at = 0;
    for piece in &playback.samples {
        // What still waits for a closed output is not played.
        if playback.stop.load(Ordering::Relaxed) {
            break;
        }
        playback.pending.fetch_sub(piece.len(), Ordering::Relaxed);
        let frames = i64::try_from(piece.len() / playback.frame_bytes).unwrap_or(0);
        let mut packet = Packet::copy(&piece);
        packet.set_stream(0);
        packet.set_pts(Some(at));
        packet.set_dts(Some(at));
        packet.set_duration(frames);
        at += frames;
        if let Err(error) = packet.write(&mut output) {
            fail(&playback.failure, reason(error));
            break;
        }
    }
    // Only this stops the thread of the device and disconnects. Without it,
    // that thread goes on to use the freed output and the program crashes.
    if let Err(error) = output.write_trailer() {
        fail(&playback.failure, reason(error));
    }
}

/// Speakers for signed 16-bit little-endian samples of one format. Closed when
/// dropped, which drops what still waits.
///
/// `Send` and `Sync`; playing needs `&mut self`.
///
/// # Examples
///
/// ```no_run
/// use aa_adapter_ffmpeg::PulseOutput;
/// use aa_platform::AudioOutput;
///
/// let mut speakers = PulseOutput::new(None, 48_000, 2)?;
/// speakers.push(&[0; 3840])?;
/// # Ok::<(), aa_platform::AudioError>(())
/// ```
///
/// Satisfies: F-11
#[derive(Debug)]
pub struct PulseOutput {
    /// Where samples go to the thread.
    samples: Sender<Vec<u8>>,
    /// Bytes sent and not yet taken by the thread.
    pending: Arc<AtomicUsize>,
    /// Most bytes that wait: a second of sound.
    limit: usize,
    /// Bytes of one sample of every channel.
    frame_bytes: usize,
    /// Why it cannot play any more.
    failure: Failure,
    /// Tells the thread to end.
    stop: Arc<AtomicBool>,
    /// How loud, from 0 to 1.
    volume: f64,
}

impl PulseOutput {
    /// Returns running speakers on the default device of `server`, or of the
    /// default server: `rate_hz` samples a second on `channels` interleaved
    /// channels, both above 0.
    ///
    /// # Errors
    ///
    /// [`AudioError`] if the server or the device cannot be opened, or a
    /// server has not answered within two seconds, now or before.
    ///
    /// Satisfies: F-11
    pub fn new(server: Option<&str>, rate_hz: u32, channels: u8) -> Result<Self, AudioError> {
        let frame_bytes = usize::from(channels) * usize::try_from(SAMPLE_BYTES).unwrap_or(2);
        let limit = usize::try_from(rate_hz)
            .unwrap_or(usize::MAX)
            .saturating_mul(frame_bytes);
        let (samples, received) = channel();
        let pending = Arc::new(AtomicUsize::new(0));
        let failure = Failure::default();
        let stop = Arc::new(AtomicBool::new(false));
        let server = server.map(str::to_owned);
        let playback = Playback {
            samples: received,
            frame_bytes,
            pending: Arc::clone(&pending),
            stop: Arc::clone(&stop),
            failure: Arc::clone(&failure),
        };
        start_thread("pulse-output", move |opened| {
            match open_output(server.as_deref(), rate_hz, channels) {
                Ok(output) => {
                    let _ = opened.send(Ok(()));
                    play(output, &playback);
                }
                Err(error) => {
                    let _ = opened.send(Err(error));
                }
            }
        })?;
        Ok(Self {
            samples,
            pending,
            limit,
            frame_bytes,
            failure,
            stop,
            volume: 1.0,
        })
    }
}

impl AudioOutput for PulseOutput {
    /// Takes a copy of the whole samples of `samples`. Samples beyond a second
    /// of waiting sound are dropped.
    ///
    /// # Errors
    ///
    /// [`AudioError`] once the device has failed, or once audio is off because
    /// a server has not answered.
    ///
    /// Satisfies: F-11, Q-02
    fn push(&mut self, samples: &[u8]) -> Result<(), AudioError> {
        if SILENT.load(Ordering::Relaxed) {
            return Err(silent());
        }
        failed(&self.failure)?;
        let bytes = samples.len() - samples.len() % self.frame_bytes.max(1);
        if bytes == 0 || self.pending.load(Ordering::Relaxed) + bytes > self.limit {
            return Ok(());
        }
        let volume = self.volume;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a volume of at most 1 keeps the sample in range"
        )]
        let loud = samples[..bytes]
            .chunks_exact(2)
            .flat_map(|pair| {
                let sample = f64::from(i16::from_le_bytes([pair[0], pair[1]])) * volume;
                (sample as i16).to_le_bytes()
            })
            .collect();
        self.pending.fetch_add(bytes, Ordering::Relaxed);
        // A thread that ended says why, unless it has just done so.
        self.samples.send(loud).map_err(|_| {
            failed(&self.failure)
                .err()
                .unwrap_or_else(|| AudioError("the sound thread ended".to_owned()))
        })
    }

    /// Sets how loud the samples are played, from 0 to 1.
    ///
    /// Satisfies: F-11
    fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 1.0);
    }
}

impl Drop for PulseOutput {
    /// Drops what waits. The thread closes the device after the piece it
    /// writes.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the recording thread records with and shares with its handle.
struct Capture {
    /// The server, or the default one.
    server: Option<String>,
    /// Samples a second.
    rate_hz: u32,
    /// Where the pieces go.
    recorded: SyncSender<Vec<u8>>,
    /// Set to end.
    stop: Arc<AtomicBool>,
    /// Where to say why it stopped.
    failure: Failure,
}

/// Records as `capture` says until it is told to stop or the device fails,
/// after saying through `opened` whether the device is open.
fn record(capture: &Capture, opened: &Sender<Result<(), String>>) {
    let rate_hz = capture.rate_hz;
    let open = || -> Result<_, String> {
        ffmpeg_next::init().map_err(reason)?;
        let pulse = device::input::audio()
            .find(|kind| kind.name() == "pulse")
            .ok_or("FFmpeg has no PulseAudio input")?;
        let mut options = options(capture.server.as_deref());
        options.set("stream_name", STREAM_NAME);
        options.set("sample_rate", &rate_hz.to_string());
        options.set("channels", "1");
        let piece = rate_hz * SAMPLE_BYTES / PIECES_A_SECOND;
        options.set("fragment_size", &piece.to_string());
        let input = format::open_with(DEFAULT_DEVICE, &pulse, options).map_err(reason)?;
        Ok(input.input())
    };
    let mut input = match open() {
        Ok(input) => input,
        Err(error) => {
            let _ = opened.send(Err(error));
            return;
        }
    };
    // Nobody listens if this took too long; returning closes the device.
    if opened.send(Ok(())).is_err() {
        return;
    }
    while !capture.stop.load(Ordering::Relaxed) {
        // A new one each time: reading over a filled packet does not free it.
        let mut packet = Packet::empty();
        match packet.read(&mut input) {
            Ok(()) => {
                let piece = packet.data().unwrap_or_default().to_vec();
                // A full queue drops the piece. A gone one means that opening
                // was given up on just as it finished.
                if let Err(TrySendError::Disconnected(_)) = capture.recorded.try_send(piece) {
                    return;
                }
            }
            Err(error) => return fail(&capture.failure, reason(error)),
        }
    }
}

/// A recording thread as the microphone holds it.
#[derive(Debug)]
struct Recording {
    /// What it records.
    pieces: Receiver<Vec<u8>>,
    /// Tells it to end.
    stop: Arc<AtomicBool>,
    /// Why it stopped by itself.
    failure: Failure,
}

/// The microphone: mono signed 16-bit little-endian samples. The device is
/// open only between `start` and `stop`.
///
/// `Send`, not `Sync`.
///
/// # Examples
///
/// ```no_run
/// use aa_adapter_ffmpeg::PulseInput;
/// use aa_platform::AudioInput;
///
/// let mut microphone = PulseInput::new(None, 16_000);
/// microphone.start()?;
/// let samples = microphone.poll()?;
/// # Ok::<(), aa_platform::AudioError>(())
/// ```
///
/// Satisfies: F-12
// shortcut(#49): no echo cancellation, so it also records the speakers.
#[derive(Debug)]
pub struct PulseInput {
    /// The server, or the default one.
    server: Option<String>,
    /// Samples a second.
    rate_hz: u32,
    /// The running recording.
    recording: Option<Recording>,
}

impl PulseInput {
    /// Returns the microphone of `server`, or of the default server, which is
    /// not opened yet. It records `rate_hz` samples a second.
    ///
    /// Satisfies: F-12
    #[must_use]
    pub fn new(server: Option<&str>, rate_hz: u32) -> Self {
        Self {
            server: server.map(str::to_owned),
            rate_hz,
            recording: None,
        }
    }
}

impl AudioInput for PulseInput {
    /// Opens the device and records.
    ///
    /// # Errors
    ///
    /// [`AudioError`] if the server or the device cannot be opened, or a
    /// server has not answered within two seconds, now or before.
    ///
    /// Satisfies: F-12
    fn start(&mut self) -> Result<(), AudioError> {
        self.stop();
        let (recorded, pieces) = sync_channel(MAX_RECORDED);
        let stop = Arc::new(AtomicBool::new(false));
        let failure = Failure::default();
        let capture = Capture {
            server: self.server.clone(),
            rate_hz: self.rate_hz,
            recorded,
            stop: Arc::clone(&stop),
            failure: Arc::clone(&failure),
        };
        start_thread("pulse-input", move |opened| record(&capture, &opened))?;
        self.recording = Some(Recording {
            pieces,
            stop,
            failure,
        });
        Ok(())
    }

    /// Stops recording and drops what waits. The thread closes the device
    /// after the piece it waits for.
    ///
    /// Satisfies: F-12
    fn stop(&mut self) {
        if let Some(recording) = self.recording.take() {
            recording.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Returns the oldest recorded samples that wait, or `None`.
    ///
    /// # Errors
    ///
    /// [`AudioError`] once the device has failed.
    ///
    /// Satisfies: F-12, Q-02
    fn poll(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
        let Some(recording) = &self.recording else {
            return Ok(None);
        };
        failed(&recording.failure)?;
        Ok(recording.pieces.try_recv().ok())
    }
}

impl Drop for PulseInput {
    /// Ends the recording.
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speakers that were opened before audio was turned off refuse to play.
    ///
    /// Test case: TC-455
    /// Verifies: F-11
    #[test]
    fn open_speakers_go_off_too() {
        let (samples, _received) = channel();
        let mut speakers = PulseOutput {
            samples,
            pending: Arc::default(),
            limit: 4,
            frame_bytes: 4,
            failure: Failure::default(),
            stop: Arc::default(),
            volume: 1.0,
        };
        assert!(speakers.push(&[0; 4]).is_ok());
        SILENT.store(true, Ordering::Relaxed);
        assert_eq!(speakers.push(&[0; 4]), Err(silent()));
    }
}
