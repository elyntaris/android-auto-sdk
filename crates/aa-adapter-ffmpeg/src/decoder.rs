//! The H.264 decoder of the window, through `libavcodec`.
//!
//! Responsibilities: decoding the phone's stream into planar pictures and
//! sending them to the window.
//!
//! Does not own: the window (see `aa-adapter-sdl`) or when to reset.
//!
//! Dependencies: `aa-adapter-sdl`, `FFmpeg` 7.
//!
//! Constraints: decoding runs on the caller's thread, in software, and holds no
//! pictures back.

use aa_adapter_sdl::{Decoder, Picture, PictureSender};
use ffmpeg_next::codec::{self, Id, threading};
use ffmpeg_next::format::Pixel;
use ffmpeg_next::util::error::EAGAIN;
use ffmpeg_next::{Dictionary, Error, Packet, decoder, frame};

/// Most bytes of configuration that wait for their picture. A configuration is
/// some tens of bytes. Project default.
const MAX_CONFIGURATION_BYTES: usize = 64 * 1024;
/// Most pixels of a picture: 1920 by 1088, the largest size the phone is asked
/// for in whole macroblocks. A larger one is refused before it is allocated.
const MAX_PIXELS: &str = "2088960";

/// Decodes H.264 in software.
///
/// `Send`, not `Sync`.
///
/// # Examples
///
/// ```no_run
/// use aa_adapter_ffmpeg::FfmpegDecoder;
/// use aa_adapter_sdl::{Decoder, pictures};
///
/// let (sender, shown) = pictures();
/// let mut decoder = FfmpegDecoder::new(sender)?;
/// decoder.decode(&[0, 0, 0, 1])?;
/// let picture = shown.take();
/// # Ok::<(), String>(())
/// ```
///
/// Satisfies: F-08, DS-11
pub struct FfmpegDecoder {
    /// The `libavcodec` decoder.
    video: decoder::Video,
    /// Where pictures go.
    pictures: PictureSender,
    /// Data without a picture, to go in front of the next one.
    configuration: Vec<u8>,
}

impl FfmpegDecoder {
    /// Returns a decoder that sends each picture to `pictures`. Allocates.
    ///
    /// # Errors
    ///
    /// The reason, if `FFmpeg` has no H.264 decoder or it cannot be opened.
    ///
    /// Satisfies: F-08, DS-11
    pub fn new(pictures: PictureSender) -> Result<Self, String> {
        ffmpeg_next::init().map_err(reason)?;
        Ok(Self {
            video: open_video()?,
            pictures,
            configuration: Vec::new(),
        })
    }

    /// Sends the pictures that are ready.
    ///
    /// # Errors
    ///
    /// The reason, if a picture cannot be decoded or is not in planar YUV
    /// 4:2:0.
    fn show(&mut self) -> Result<(), String> {
        let mut decoded = frame::Video::empty();
        loop {
            match self.video.receive_frame(&mut decoded) {
                Ok(()) => self.pictures.send(picture(&decoded)?),
                // No picture is ready.
                Err(Error::Eof | Error::Other { errno: EAGAIN }) => return Ok(()),
                Err(error) => return Err(reason(error)),
            }
        }
    }
}

impl Decoder for FfmpegDecoder {
    /// Decodes a copy of `data` and sends what comes out. Data with no picture
    /// in it, the codec configuration, is kept for the next piece.
    ///
    /// # Errors
    ///
    /// The reason, if the data cannot be decoded.
    ///
    /// Satisfies: F-08, Q-01, DS-11
    fn decode(&mut self, data: &[u8]) -> Result<(), String> {
        if !has_picture(data) {
            if self.configuration.len() + data.len() > MAX_CONFIGURATION_BYTES {
                return Err("too much data without a picture".to_owned());
            }
            self.configuration.extend_from_slice(data);
            return Ok(());
        }
        self.configuration.extend_from_slice(data);
        let packet = Packet::copy(&self.configuration);
        self.configuration.clear();
        self.video.send_packet(&packet).map_err(reason)?;
        self.show()
    }

    /// Forgets the stream and its configuration, with a new `libavcodec`
    /// decoder.
    ///
    /// # Errors
    ///
    /// The reason, if it cannot be opened.
    ///
    /// Satisfies: F-07, F-08, DS-11
    fn reset(&mut self) -> Result<(), String> {
        self.video = open_video()?;
        self.configuration.clear();
        Ok(())
    }
}

/// Returns an open H.264 decoder.
///
/// # Errors
///
/// The reason, if `FFmpeg` has none or it cannot be opened.
fn open_video() -> Result<decoder::Video, String> {
    let h264 = decoder::find(Id::H264).ok_or("FFmpeg has no H.264 decoder")?;
    let mut context = codec::context::Context::new_with_codec(h264);
    // Frame threads would hold pictures back.
    context.set_threading(threading::Config {
        kind: threading::Type::Slice,
        ..threading::Config::default()
    });
    context.set_flags(codec::Flags::LOW_DELAY);
    let mut options = Dictionary::new();
    options.set("max_pixels", MAX_PIXELS);
    // A damaged picture is an error, not patched over.
    options.set("err_detect", "explode");
    context
        .decoder()
        .open_as_with(h264, options)
        .and_then(decoder::Opened::video)
        .map_err(reason)
}

/// Returns whether `data` holds a NAL unit of a picture, which has type 1 to 5.
fn has_picture(data: &[u8]) -> bool {
    data.windows(4)
        .any(|unit| unit.starts_with(&[0, 0, 1]) && matches!(unit[3] & 0x1F, 1..=5))
}

/// Returns a copy of `decoded`.
///
/// # Errors
///
/// The reason, if it is not in planar YUV 4:2:0.
fn picture(decoded: &frame::Video) -> Result<Picture, String> {
    // `J`: the same layout with the full range of values.
    if !matches!(decoded.format(), Pixel::YUV420P | Pixel::YUVJ420P) {
        return Err(format!("unsupported pixels: {:?}", decoded.format()));
    }
    let plane = |index| decoded.data(index).to_vec();
    Ok(Picture {
        width: decoded.width(),
        height: decoded.height(),
        planes: [plane(0), plane(1), plane(2)],
        strides: [decoded.stride(0), decoded.stride(1), decoded.stride(2)],
    })
}

/// Returns `error` as text.
fn reason(error: Error) -> String {
    format!("FFmpeg: {error}")
}
