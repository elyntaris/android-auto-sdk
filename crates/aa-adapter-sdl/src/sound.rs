//! Speakers and microphone through SDL's audio.
//!
//! Responsibilities: the audio output and input of `aa-platform`, the bound on
//! sound that waits, and the devices, which live on the SDL thread.
//!
//! Does not own: which streams there are or how loud each should be.
//!
//! Dependencies: `sdl2`, `aa-platform`, the `thread` module.
//!
//! Constraints: pushing and polling never block; opening waits for the thread.
//! Each output is a device of its own on the default device.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use aa_platform::{AudioError, AudioInput, AudioOutput};
use sdl2::audio::{AudioCallback, AudioDevice, AudioQueue, AudioSpecDesired, AudioStatus};

use crate::Sdl;
use crate::thread::Command;

/// Samples of a channel in one recorded piece: 16 ms at 16 kHz.
const RECORDED_SAMPLES: u16 = 256;
/// Most recorded pieces that wait; newer ones are dropped. About a quarter of a
/// second, so that what is sent is never much older. Project default.
const MAX_RECORDED: usize = 16;
/// Longest wait for the thread to open a device, so that a stuck decoder does
/// not hold the session up for good. Project default.
const OPEN_TIMEOUT: Duration = Duration::from_secs(2);
/// What a device that SDL stopped is said to have done.
const LOST: &str = "the sound device was lost";

/// Where a device says why it cannot be used.
type Failure = Arc<Mutex<Option<String>>>;

/// What a handle asks of the SDL thread about sound.
pub(crate) enum SoundCommand {
    /// Open speakers.
    OpenOutput {
        /// Number of the device.
        id: u64,
        /// Samples a second.
        rate_hz: u32,
        /// Interleaved channels.
        channels: u8,
        /// Most bytes that wait in the device.
        limit: usize,
        /// Bytes sent and not yet taken by the thread.
        pending: Arc<AtomicUsize>,
        /// Why it cannot play any more.
        failure: Failure,
        /// Says how opening went.
        opened: Sender<Result<(), String>>,
    },
    /// Play samples.
    Play(u64, Vec<i16>),
    /// Open the microphone and record into `recorded`.
    OpenInput {
        /// Number of the device.
        id: u64,
        /// Samples a second, one channel.
        rate_hz: u32,
        /// Where the pieces go.
        recorded: SyncSender<Vec<u8>>,
        /// Why it cannot record any more.
        failure: Failure,
        /// Says how opening went.
        opened: Sender<Result<(), String>>,
    },
    /// Close a device.
    Close(u64),
}

/// The callback of the microphone.
struct Recorder {
    /// Where the pieces go.
    recorded: SyncSender<Vec<u8>>,
}

impl AudioCallback for Recorder {
    type Channel = i16;

    /// Passes on a copy of `samples`, on SDL's audio thread.
    fn callback(&mut self, samples: &mut [i16]) {
        let bytes = samples.iter().flat_map(|sample| sample.to_le_bytes());
        // A full queue drops the piece.
        let _ = self.recorded.try_send(bytes.collect());
    }
}

/// Speakers as the thread holds them.
struct Speaker {
    /// The device.
    queue: AudioQueue<i16>,
    /// Most bytes that wait in it.
    limit: usize,
    /// Bytes sent and not yet taken by the thread.
    pending: Arc<AtomicUsize>,
    /// Why it cannot play any more.
    failure: Failure,
}

/// The open devices, on the SDL thread.
pub(crate) struct Devices {
    /// SDL, to start its audio with.
    sdl: sdl2::Sdl,
    /// SDL's audio, or why there is none, once a device was asked for.
    audio: Option<Result<sdl2::AudioSubsystem, String>>,
    /// Open speakers by number.
    speakers: HashMap<u64, Speaker>,
    /// Open microphones by number.
    microphones: HashMap<u64, (AudioDevice<Recorder>, Failure)>,
}

impl Devices {
    /// Returns no open devices over `sdl`. SDL's audio is not started yet,
    /// because starting it waits for the sound server.
    pub(crate) fn new(sdl: sdl2::Sdl) -> Self {
        Self {
            sdl,
            audio: None,
            speakers: HashMap::new(),
            microphones: HashMap::new(),
        }
    }

    /// Does what `command` asks.
    pub(crate) fn obey(&mut self, command: SoundCommand) {
        match command {
            SoundCommand::OpenOutput {
                id,
                rate_hz,
                channels,
                limit,
                pending,
                failure,
                opened,
            } => {
                let queue = self.speakers_for(rate_hz, channels);
                let _ = opened.send(queue.map(|queue| {
                    let speaker = Speaker {
                        queue,
                        limit,
                        pending,
                        failure,
                    };
                    self.speakers.insert(id, speaker);
                }));
            }
            SoundCommand::Play(id, samples) => self.play(id, &samples),
            SoundCommand::OpenInput {
                id,
                rate_hz,
                recorded,
                failure,
                opened,
            } => {
                let device = self.microphone(rate_hz, recorded);
                let _ = opened.send(device.map(|device| {
                    self.microphones.insert(id, (device, failure));
                }));
            }
            SoundCommand::Close(id) => {
                self.speakers.remove(&id);
                self.microphones.remove(&id);
            }
        }
    }

    /// Notes the devices that SDL stopped, as it does with one that is
    /// unplugged; queueing to it still succeeds.
    pub(crate) fn check(&self) {
        for speaker in self.speakers.values() {
            if speaker.queue.status() == AudioStatus::Stopped {
                lose(&speaker.failure);
            }
        }
        for (device, failure) in self.microphones.values() {
            if device.status() == AudioStatus::Stopped {
                lose(failure);
            }
        }
    }

    /// Returns SDL's audio, which the first call starts.
    ///
    /// # Errors
    ///
    /// The reason SDL gave on that call.
    fn audio(&mut self) -> Result<&sdl2::AudioSubsystem, String> {
        let sdl = &self.sdl;
        let audio = self.audio.get_or_insert_with(|| sdl.audio());
        audio.as_ref().map_err(Clone::clone)
    }

    /// Returns running speakers.
    ///
    /// # Errors
    ///
    /// The reason SDL gives.
    fn speakers_for(&mut self, rate_hz: u32, channels: u8) -> Result<AudioQueue<i16>, String> {
        let audio = self.audio()?;
        let queue = audio.open_queue::<i16, _>(None, &spec(rate_hz, channels, None)?)?;
        queue.resume();
        Ok(queue)
    }

    /// Returns a recording microphone.
    ///
    /// # Errors
    ///
    /// The reason SDL gives.
    fn microphone(
        &mut self,
        rate_hz: u32,
        recorded: SyncSender<Vec<u8>>,
    ) -> Result<AudioDevice<Recorder>, String> {
        let audio = self.audio()?;
        let wanted = spec(rate_hz, 1, Some(RECORDED_SAMPLES))?;
        let device = audio.open_capture(None, &wanted, |_| Recorder { recorded })?;
        device.resume();
        Ok(device)
    }

    /// Queues `samples` on speakers `id`, unless too much already waits.
    fn play(&mut self, id: u64, samples: &[i16]) {
        let Some(speaker) = self.speakers.get(&id) else {
            return;
        };
        let bytes = size_of_val(samples);
        speaker.pending.fetch_sub(bytes, Ordering::Relaxed);
        let waiting = usize::try_from(speaker.queue.size()).unwrap_or(usize::MAX);
        if waiting.saturating_add(bytes) > speaker.limit {
            return;
        }
        if let Err(reason) = speaker.queue.queue_audio(samples) {
            *speaker
                .failure
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(reason);
        }
    }
}

/// Keeps that a device was lost.
fn lose(failure: &Failure) {
    failure
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(|| LOST.to_owned());
}

/// Returns why a device cannot be used, if it cannot.
///
/// # Errors
///
/// The reason.
fn usable(failure: &Failure) -> Result<(), AudioError> {
    let reason = failure
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    reason.map_or(Ok(()), |reason| Err(AudioError(reason)))
}

/// Returns what to ask SDL for.
///
/// # Errors
///
/// The reason, if `rate_hz` is more than SDL counts.
fn spec(rate_hz: u32, channels: u8, samples: Option<u16>) -> Result<AudioSpecDesired, String> {
    Ok(AudioSpecDesired {
        freq: Some(i32::try_from(rate_hz).map_err(|error| error.to_string())?),
        channels: Some(channels),
        samples,
    })
}

/// Returns the number of the next device.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Sends a command that opens device `id` and waits for the answer. A device
/// that is not answered for in time is closed once it does open, so that none
/// stays open without a handle.
///
/// # Errors
///
/// The reason the device cannot be opened.
fn open(
    commands: &Sender<Command>,
    id: u64,
    command: impl FnOnce(Sender<Result<(), String>>) -> SoundCommand,
) -> Result<(), AudioError> {
    let gone = || AudioError("the SDL thread ended".to_owned());
    let (opened, answer) = channel();
    commands
        .send(Command::Sound(command(opened)))
        .map_err(|_| gone())?;
    let Ok(answer) = answer.recv_timeout(OPEN_TIMEOUT) else {
        // Queued behind the opening, so it closes what that opens.
        let _ = commands.send(Command::Sound(SoundCommand::Close(id)));
        return Err(AudioError("the SDL thread did not answer".to_owned()));
    };
    answer.map_err(AudioError)
}

/// Speakers for signed 16-bit little-endian samples of one format. Closed when
/// dropped.
///
/// `Send` and `Sync`; playing needs `&mut self`.
///
/// Satisfies: F-11, DS-11
#[derive(Debug)]
pub struct SdlAudioOutput {
    /// Where the commands of the thread go.
    commands: Sender<Command>,
    /// Number of the device.
    id: u64,
    /// Bytes sent and not yet taken by the thread.
    pending: Arc<AtomicUsize>,
    /// Most bytes that wait at each end: half a second of sound.
    limit: usize,
    /// Why it cannot play any more.
    failure: Failure,
    /// How loud, from 0 to 1.
    volume: f64,
}

impl AudioOutput for SdlAudioOutput {
    /// Takes a copy of `samples`, ignoring a last odd byte. Samples beyond
    /// about a second of waiting sound are dropped.
    ///
    /// # Errors
    ///
    /// [`AudioError`] once the device has failed.
    ///
    /// Satisfies: F-11, Q-02
    fn push(&mut self, samples: &[u8]) -> Result<(), AudioError> {
        let gone = || AudioError("the SDL thread ended".to_owned());
        usable(&self.failure)?;
        let bytes = samples.len() - samples.len() % 2;
        if self.pending.load(Ordering::Relaxed) + bytes > self.limit {
            return Ok(());
        }
        let volume = self.volume;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a volume of at most 1 keeps the sample in range"
        )]
        let loud = samples[..bytes]
            .chunks_exact(2)
            .map(|pair| (f64::from(i16::from_le_bytes([pair[0], pair[1]])) * volume) as i16)
            .collect();
        self.pending.fetch_add(bytes, Ordering::Relaxed);
        self.commands
            .send(Command::Sound(SoundCommand::Play(self.id, loud)))
            .map_err(|_| gone())
    }

    /// Sets how loud the samples are played, from 0 to 1.
    ///
    /// Satisfies: F-11
    fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 1.0);
    }
}

impl Drop for SdlAudioOutput {
    /// Closes the device.
    fn drop(&mut self) {
        // A thread that ended has closed it.
        let _ = self
            .commands
            .send(Command::Sound(SoundCommand::Close(self.id)));
    }
}

/// The microphone: mono signed 16-bit little-endian samples. The device is
/// open only between `start` and `stop`.
///
/// `Send`, not `Sync`.
///
/// Satisfies: F-12, DS-11
// shortcut(#49): no echo cancellation, so it also records the speakers.
#[derive(Debug)]
pub struct SdlAudioInput {
    /// Where the commands of the thread go.
    commands: Sender<Command>,
    /// Samples a second.
    rate_hz: u32,
    /// The open device, what it records and why it stopped.
    recording: Option<(u64, Receiver<Vec<u8>>, Failure)>,
}

impl AudioInput for SdlAudioInput {
    /// Opens the microphone and records.
    ///
    /// # Errors
    ///
    /// [`AudioError`] if there is no microphone or it cannot be opened.
    ///
    /// Satisfies: F-12
    fn start(&mut self) -> Result<(), AudioError> {
        self.stop();
        let (id, rate_hz) = (next_id(), self.rate_hz);
        let (recorded, pieces) = sync_channel(MAX_RECORDED);
        let failure = Failure::default();
        open(&self.commands, id, |opened| SoundCommand::OpenInput {
            id,
            rate_hz,
            recorded,
            failure: Arc::clone(&failure),
            opened,
        })?;
        self.recording = Some((id, pieces, failure));
        Ok(())
    }

    /// Closes the microphone and drops what waits.
    ///
    /// Satisfies: F-12
    fn stop(&mut self) {
        if let Some((id, ..)) = self.recording.take() {
            // A thread that ended has closed it.
            let _ = self.commands.send(Command::Sound(SoundCommand::Close(id)));
        }
    }

    /// Returns the oldest recorded samples that wait, or `None`.
    ///
    /// # Errors
    ///
    /// [`AudioError`] once the device is lost.
    ///
    /// Satisfies: F-12, Q-02
    fn poll(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
        let Some((_, pieces, failure)) = &self.recording else {
            return Ok(None);
        };
        usable(failure)?;
        Ok(pieces.try_recv().ok())
    }
}

impl Drop for SdlAudioInput {
    /// Closes the microphone.
    fn drop(&mut self) {
        self.stop();
    }
}

impl Sdl {
    /// Returns running speakers on the default device.
    ///
    /// # Errors
    ///
    /// [`AudioError`] if there is no device or it cannot be opened.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use aa_adapter_sdl::Sdl;
    /// use aa_platform::AudioOutput;
    ///
    /// let mut speakers = Sdl::start()?.audio_output(48_000, 2)?;
    /// speakers.push(&[0; 3840])?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// `rate_hz` is the samples a second and `channels` the number of
    /// interleaved channels, both above 0.
    ///
    /// Satisfies: F-11, DS-11
    pub fn audio_output(&self, rate_hz: u32, channels: u8) -> Result<SdlAudioOutput, AudioError> {
        let id = next_id();
        // Half a second may wait for the thread and half in the device.
        let half = u64::from(rate_hz) * u64::from(channels);
        let limit = usize::try_from(half).unwrap_or(usize::MAX);
        let pending = Arc::new(AtomicUsize::new(0));
        let failure = Failure::default();
        open(self.commands(), id, |opened| SoundCommand::OpenOutput {
            id,
            rate_hz,
            channels,
            limit,
            pending: Arc::clone(&pending),
            failure: Arc::clone(&failure),
            opened,
        })?;
        Ok(SdlAudioOutput {
            commands: self.commands().clone(),
            id,
            pending,
            limit,
            failure,
            volume: 1.0,
        })
    }

    /// Returns the microphone, which is not opened yet. It records `rate_hz`
    /// mono samples a second.
    ///
    /// Satisfies: F-12, DS-11
    #[must_use]
    pub fn audio_input(&self, rate_hz: u32) -> SdlAudioInput {
        SdlAudioInput {
            commands: self.commands().clone(),
            rate_hz,
            recording: None,
        }
    }
}
