//! What shows, plays and records: the window or UI service, the speakers and
//! the microphone, from the adapters that the command line chooses.
//!
//! Responsibilities: choosing between `GStreamer` and `FFmpeg`, and opening
//! what the choice needs.
//!
//! Does not own: the session (see `session`), or what the adapters do.
//!
//! Dependencies: the media, SDL and UI service adapters.
//!
//! Constraints: opening may start threads and devices, which can take time.

use aa_platform::AudioInput;

use crate::pages;
use crate::session::{Pipelines, Screen, video_config};
use crate::sound::Sound;

/// The media adapters of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Media {
    /// `aa-adapter-gstreamer`: video, sound and microphone.
    Gstreamer,
    /// `aa-adapter-ffmpeg` for video and, for the UI service, for sound; SDL
    /// for the sound of the window.
    Ffmpeg,
}

impl Media {
    /// Returns the name of the value of `--media` and of the Cargo feature.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Gstreamer => "gstreamer",
            Self::Ffmpeg => "ffmpeg",
        }
    }

    /// Returns whether this build has the adapters.
    fn built(self) -> bool {
        match self {
            Self::Gstreamer => cfg!(feature = "gstreamer"),
            Self::Ffmpeg => cfg!(feature = "ffmpeg"),
        }
    }
}

/// What a run shows, plays and records with.
pub(crate) struct Opened {
    /// The window or UI service, if the build and the command line give one.
    pub screen: Option<Box<dyn Screen>>,
    /// The speakers; `None` also if they cannot be opened.
    pub sound: Option<Sound>,
    /// The microphone, not opened yet.
    pub microphone: Option<Box<dyn AudioInput>>,
}

/// Returns the adapters that `pipelines` names, or else `GStreamer` if it is
/// built, or else `FFmpeg`; `None` for a build with neither.
///
/// # Errors
///
/// A message for the user if the named ones are not built, if `--gs-` options
/// are given and the adapters are not `GStreamer`, or if the build has none and
/// `pipelines` asks for something of a window.
///
/// Satisfies: F-08, F-11, F-12
fn chosen(pipelines: &Pipelines) -> Result<Option<Media>, String> {
    if let Some(media) = pipelines.media
        && !media.built()
    {
        let name = media.name();
        return Err(format!(
            "this build has no {name}; build with the {name} feature"
        ));
    }
    let media = pipelines.media.or_else(|| {
        [Media::Gstreamer, Media::Ffmpeg]
            .into_iter()
            .find(|media| media.built())
    });
    let described =
        pipelines.video.is_some() || pipelines.audio_out.is_some() || pipelines.audio_in.is_some();
    if described && media != Some(Media::Gstreamer) {
        return Err("the --gs- options need GStreamer".to_owned());
    }
    // The UI service has its own message.
    if media.is_none() && pipelines.web.is_none() && *pipelines != Pipelines::default() {
        return Err(
            "this build has no window or sound; build with the gstreamer or ffmpeg feature"
                .to_owned(),
        );
    }
    Ok(media)
}

/// Opens the UI service if `pipelines` names one, or else the window, and the
/// speakers and microphone that go with it.
///
/// # Errors
///
/// A message for the user if the screen cannot be opened.
///
/// Satisfies: F-08, F-09, F-11, F-12, F-19
pub(crate) fn open(pipelines: &Pipelines) -> Result<Opened, String> {
    let media = chosen(pipelines)?;
    let (Some(port), Some(token_file)) = (pipelines.web, &pipelines.web_token_file) else {
        return open_window(media, pipelines);
    };
    // Without it the phone would be offered sound that nothing plays.
    let Some(media) = media else {
        return Err(
            "the UI service needs sound; build with the gstreamer or ffmpeg feature".to_owned(),
        );
    };
    let size = video_config(pipelines).content_size();
    let screen = pages::open(port, token_file, size)?;
    say!("serving the UI on 127.0.0.1:{port}; its token is in {token_file}");
    Ok(Opened {
        screen: Some(Box::new(screen)),
        sound: sound(media, pipelines),
        microphone: microphone(media, pipelines),
    })
}

/// Opens the window of `media` with its sound, or nothing for a build without
/// adapters.
///
/// # Errors
///
/// A message for the user if there is no display or the video cannot be
/// decoded.
#[cfg_attr(
    not(any(feature = "gstreamer", feature = "ffmpeg")),
    allow(
        unused_variables,
        clippy::unnecessary_wraps,
        reason = "a build without adapters has no window to open or to fail"
    )
)]
fn open_window(media: Option<Media>, pipelines: &Pipelines) -> Result<Opened, String> {
    match media {
        #[cfg(feature = "gstreamer")]
        Some(Media::Gstreamer) => {
            use aa_adapter_gstreamer::GstDecoder;

            let described = pipelines.video.clone();
            let (_, screen) = window(pipelines, move |pictures| {
                let decoder = GstDecoder::new(described.as_deref(), pictures)?;
                Ok(Box::new(decoder))
            })?;
            Ok(Opened {
                screen: Some(screen),
                sound: sound(Media::Gstreamer, pipelines),
                microphone: microphone(Media::Gstreamer, pipelines),
            })
        }
        #[cfg(feature = "ffmpeg")]
        Some(Media::Ffmpeg) => {
            use aa_adapter_ffmpeg::FfmpegDecoder;

            let (sdl, screen) = window(pipelines, |pictures| {
                Ok(Box::new(FfmpegDecoder::new(pictures)?))
            })?;
            Ok(Opened {
                screen: Some(screen),
                sound: ffmpeg::window_sound(&sdl),
                microphone: Some(Box::new(sdl.audio_input(aa_core::MICROPHONE_RATE_HZ))),
            })
        }
        _ => Ok(Opened {
            screen: None,
            sound: None,
            microphone: None,
        }),
    }
}

/// Opens the SDL window, with the video decoder that `decoder` makes.
///
/// # Errors
///
/// A message for the user if there is no display or no decoder.
#[cfg(any(feature = "gstreamer", feature = "ffmpeg"))]
fn window(
    pipelines: &Pipelines,
    decoder: impl FnOnce(
        aa_adapter_sdl::PictureSender,
    ) -> Result<Box<dyn aa_adapter_sdl::Decoder>, String>
    + Send
    + 'static,
) -> Result<(aa_adapter_sdl::Sdl, Box<dyn Screen>), String> {
    let video = video_config(pipelines);
    let sdl = aa_adapter_sdl::Sdl::start().map_err(|error| format!("no window: {error}"))?;
    let display = sdl
        .display(
            video.resolution.size(),
            (video.margin_width, video.margin_height),
            decoder,
        )
        .map_err(|error| error.to_string())?;
    Ok((sdl, Box::new(display)))
}

/// Returns the speakers of `media` outside the SDL window, or says why there is
/// no sound and returns `None`.
fn sound(media: Media, pipelines: &Pipelines) -> Option<Sound> {
    match media {
        #[cfg(feature = "gstreamer")]
        Media::Gstreamer => gstreamer::sound(pipelines.audio_out.as_deref()),
        #[cfg(feature = "ffmpeg")]
        Media::Ffmpeg => ffmpeg::pulse_sound(),
        // `chosen` gives only adapters that are built.
        #[cfg(not(all(feature = "gstreamer", feature = "ffmpeg")))]
        _ => {
            let _ = pipelines;
            None
        }
    }
}

/// Returns the microphone of `media` outside the SDL window, which is not
/// opened yet, or says why there is none.
fn microphone(media: Media, pipelines: &Pipelines) -> Option<Box<dyn AudioInput>> {
    match media {
        #[cfg(feature = "gstreamer")]
        Media::Gstreamer => gstreamer::microphone(pipelines.audio_in.as_deref()),
        #[cfg(feature = "ffmpeg")]
        Media::Ffmpeg => Some(Box::new(aa_adapter_ffmpeg::PulseInput::new(
            None,
            aa_core::MICROPHONE_RATE_HZ,
        ))),
        // `chosen` gives only adapters that are built.
        #[cfg(not(all(feature = "gstreamer", feature = "ffmpeg")))]
        _ => {
            let _ = pipelines;
            None
        }
    }
}

/// Returns speakers for the three streams, each made by `open`, or says why
/// there is no sound and returns `None`.
#[cfg(any(feature = "gstreamer", feature = "ffmpeg"))]
fn three(
    open: impl Fn(
        aa_core::AudioStream,
    ) -> Result<Box<dyn aa_platform::AudioOutput>, aa_platform::AudioError>
    + 'static,
) -> Option<Sound> {
    use aa_core::AudioStream;

    let outputs = move || {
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

/// What `GStreamer` plays and records with.
#[cfg(feature = "gstreamer")]
mod gstreamer {
    use aa_adapter_gstreamer::{GstAudioInput, GstAudioOutput};
    use aa_platform::{AudioInput, AudioOutput};

    use super::three;
    use crate::sound::Sound;

    /// Returns the speakers that `pipeline` describes, `autoaudiosink` if none.
    pub(super) fn sound(pipeline: Option<&str>) -> Option<Sound> {
        let pipeline = pipeline.unwrap_or("autoaudiosink").to_owned();
        three(move |stream| {
            GstAudioOutput::new(&pipeline, stream.sample_rate_hz(), stream.channels())
                .map(|output| Box::new(output) as Box<dyn AudioOutput>)
        })
    }

    /// Returns the microphone that `pipeline` describes, `autoaudiosrc` if
    /// none.
    pub(super) fn microphone(pipeline: Option<&str>) -> Option<Box<dyn AudioInput>> {
        GstAudioInput::new(pipeline.unwrap_or("autoaudiosrc"))
            .map(|input| Box::new(input) as Box<dyn AudioInput>)
            .map_err(|error| complain!("no microphone: {error}"))
            .ok()
    }
}

/// What plays beside the `FFmpeg` decoder.
#[cfg(feature = "ffmpeg")]
mod ffmpeg {
    use aa_adapter_ffmpeg::PulseOutput;
    use aa_adapter_sdl::Sdl;
    use aa_platform::{AudioError, AudioOutput};

    use super::three;
    use crate::sound::Sound;

    /// Returns `channels` as the outputs count them.
    ///
    /// # Errors
    ///
    /// [`AudioError`] for more than 255.
    fn count(channels: u32) -> Result<u8, AudioError> {
        u8::try_from(channels).map_err(|error| AudioError(error.to_string()))
    }

    /// Returns speakers through SDL, for the window.
    pub(super) fn window_sound(sdl: &Sdl) -> Option<Sound> {
        let sdl = sdl.clone();
        three(move |stream| {
            sdl.audio_output(stream.sample_rate_hz(), count(stream.channels())?)
                .map(|output| Box::new(output) as Box<dyn AudioOutput>)
        })
    }

    /// Returns speakers on the `PulseAudio` server, for the UI service.
    pub(super) fn pulse_sound() -> Option<Sound> {
        three(|stream| {
            PulseOutput::new(None, stream.sample_rate_hz(), count(stream.channels())?)
                .map(|output| Box::new(output) as Box<dyn AudioOutput>)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build that can play nothing refuses the UI service, which would offer
    /// the phone sound and a microphone.
    ///
    /// Test case: TC-408
    /// Verifies: F-19, I-08
    #[test]
    fn the_ui_service_needs_sound() {
        // A build with either has sound.
        if cfg!(any(feature = "gstreamer", feature = "ffmpeg")) {
            return;
        }
        let token = std::env::temp_dir().join("aa-service-unused-token");
        let pipelines = Pipelines {
            web: Some(1),
            web_token_file: Some(token.to_string_lossy().into_owned()),
            ..Pipelines::default()
        };
        let error = open(&pipelines).err().expect("refused");
        assert!(error.contains("gstreamer"), "{error}");
        assert!(!token.exists());
    }

    /// Adapters that are not built are refused by the name of their feature,
    /// and `--gs-` options are refused without `GStreamer`.
    ///
    /// Test case: TC-450
    /// Verifies: F-08, I-03
    #[test]
    fn only_built_adapters_are_chosen() {
        for media in [Media::Gstreamer, Media::Ffmpeg] {
            let named = Pipelines {
                media: Some(media),
                ..Pipelines::default()
            };
            match chosen(&named) {
                Ok(found) => assert!(media.built() && found == Some(media)),
                Err(error) => {
                    assert!(!media.built() && error.contains(media.name()), "{error}");
                }
            }
        }
        let described = Pipelines {
            video: Some("x".to_owned()),
            ..Pipelines::default()
        };
        assert_eq!(chosen(&described).is_ok(), cfg!(feature = "gstreamer"));
    }

    /// A build without adapters refuses what only a window can do.
    ///
    /// Test case: TC-453
    /// Verifies: F-08, I-03
    #[test]
    fn a_window_size_needs_an_adapter() {
        let sized = Pipelines {
            screen: Some((800, 480)),
            ..Pipelines::default()
        };
        assert_eq!(
            chosen(&sized).is_ok(),
            cfg!(any(feature = "gstreamer", feature = "ffmpeg"))
        );
    }
}
