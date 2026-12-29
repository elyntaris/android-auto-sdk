//! The video decoder: H.264 into a `GStreamer` pipeline, pictures out of it.
//!
//! Responsibilities: the pipeline, its errors and handing its pictures to the
//! window.
//!
//! Does not own: drawing or reading the window (see `aa-adapter-sdl`).
//!
//! Dependencies: `gstreamer`, `gstreamer-app`, `gstreamer-video`,
//! `aa-adapter-sdl`, the `part` module.
//!
//! Constraints: no call blocks on the video. `GStreamer` runs its own threads,
//! from which pictures are sent.

use std::fmt;

use aa_adapter_sdl::{Decoder, Picture, PictureSender};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSinkCallbacks, AppSrc};
use gstreamer_video::prelude::*;
use gstreamer_video::{VideoFrameRef, VideoInfo};

use crate::part::{Ends, failure, part};

/// The decoder used when none is described: in software, which shows one
/// picture without waiting for the next. A hardware decoder, such as
/// `vah264dec` 1.24, holds each picture until the next arrives.
const DEFAULT_DECODER: &str = "avdec_h264 name=decoder";
/// Planes of a picture: Y, U and V.
const PLANES: u32 = 3;

/// Decodes the phone's video for a window.
///
/// Owns its pipeline and stops it when dropped. `Send`, not `Sync`.
///
/// # Examples
///
/// ```no_run
/// use aa_adapter_gstreamer::GstDecoder;
/// use aa_adapter_sdl::{Decoder, pictures};
///
/// let (sender, shown) = pictures();
/// let mut decoder = GstDecoder::new(None, sender)?;
/// decoder.decode(&[0, 0, 0, 1])?;
/// let picture = shown.take();
/// # Ok::<(), String>(())
/// ```
///
/// Satisfies: F-08, DS-11
#[derive(Debug)]
pub struct GstDecoder {
    /// Decodes.
    pipeline: gst::Pipeline,
    /// Where the stream enters.
    source: AppSrc,
}

impl GstDecoder {
    /// Returns a running pipeline that sends each picture to `pictures`. The
    /// stream is decoded as `description` says, in the syntax of
    /// `gst-launch-1.0`, such as `v4l2h264dec`, or else in software by
    /// `avdec_h264`, named `decoder`. It takes H.264 with start codes, one
    /// picture a buffer, and must give raw video, without a sink.
    /// Allocates and starts `GStreamer` threads.
    ///
    /// The description may name any element, so it must come from whoever runs
    /// the program, never from the phone.
    ///
    /// # Errors
    ///
    /// The reason if `GStreamer` cannot start or the description cannot be used.
    ///
    /// Satisfies: F-08, Q-01, DS-11
    pub fn new(description: Option<&str>, pictures: PictureSender) -> Result<Self, String> {
        gst::init().map_err(reason)?;
        let description = description.unwrap_or(DEFAULT_DECODER);
        // `alignment=au`: each piece of the stream is a whole picture, so it is
        // decoded without waiting for the next one. One phone sends one picture
        // per message (TC-922).
        let pipeline = gst::parse::launch(
            "appsrc name=source is-live=true format=time do-timestamp=true \
             caps=video/x-h264,stream-format=byte-stream,alignment=au \
             ! h264parse name=parser \
             videoconvert name=convert ! video/x-raw,format=I420 \
             ! appsink name=decoded sync=false max-buffers=1 drop=true",
        )
        .map_err(reason)?
        .downcast::<gst::Pipeline>()
        .map_err(|_| reason("not a pipeline"))?;
        // Found before the caller's elements, which may have these names, are
        // in.
        let element = |name: &str| {
            pipeline
                .by_name(name)
                .ok_or_else(|| format!("the element {name} is missing"))
        };
        let source = element("source")?
            .downcast::<AppSrc>()
            .map_err(|_| reason("not a source"))?;
        let sink = element("decoded")?
            .downcast::<AppSink>()
            .map_err(|_| reason("not a sink"))?;
        let (parser, convert) = (element("parser")?, element("convert")?);
        let decodes = part(description, Ends::Through)?;
        pipeline.add(&decodes).map_err(reason)?;
        gst::Element::link_many([&parser, decodes.upcast_ref(), &convert])
            .map_err(|error| failure(description, error))?;
        sink.set_callbacks(
            AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    pictures.send(picture(&sample).ok_or(gst::FlowError::Error)?);
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let made = Self { pipeline, source };
        made.set_state(gst::State::Playing)?;
        Ok(made)
    }

    /// Returns the pipeline, for a caller that watches it. Changing its
    /// elements or state may stop the video.
    ///
    /// Satisfies: F-08
    #[must_use]
    pub fn pipeline(&self) -> &gst::Pipeline {
        &self.pipeline
    }

    /// Moves the pipeline to `state`.
    ///
    /// # Errors
    ///
    /// The reason, if an element refuses.
    fn set_state(&self, state: gst::State) -> Result<(), String> {
        self.pipeline.set_state(state).map(drop).map_err(reason)
    }
}

impl Decoder for GstDecoder {
    /// Queues a copy of `data` for the pipeline.
    ///
    /// # Errors
    ///
    /// The reason, if the pipeline takes no more.
    ///
    /// Satisfies: F-08, DS-11
    fn decode(&mut self, data: &[u8]) -> Result<(), String> {
        let buffer = gst::Buffer::from_mut_slice(data.to_vec());
        self.source.push_buffer(buffer).map(drop).map_err(reason)
    }

    /// Stops and starts the pipeline, so that the next data is a new stream.
    ///
    /// # Errors
    ///
    /// The reason, if the pipeline does not start.
    ///
    /// Satisfies: F-07, F-08, DS-11
    fn reset(&mut self) -> Result<(), String> {
        self.set_state(gst::State::Ready)?;
        // The errors of the old stream are over.
        let _ = self.check();
        self.set_state(gst::State::Playing)
    }

    /// Takes the errors that the pipeline reported.
    ///
    /// # Errors
    ///
    /// The first of them.
    ///
    /// Satisfies: F-07, F-08, DS-11
    fn check(&mut self) -> Result<(), String> {
        let mut first = None;
        while let Some(message) = self
            .pipeline
            .bus()
            .and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error]))
        {
            if let gst::MessageView::Error(error) = message.view() {
                first.get_or_insert(error.error().to_string());
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Returns the bytes that wait in front of the pipeline.
    ///
    /// Satisfies: Q-02
    fn waiting(&self) -> usize {
        usize::try_from(self.source.current_level_bytes()).unwrap_or(usize::MAX)
    }
}

impl Drop for GstDecoder {
    /// Stops the pipeline.
    fn drop(&mut self) {
        // Nothing can act on a failure here.
        let _ = self.set_state(gst::State::Null);
    }
}

/// Returns the picture of `sample`, or `None` if it is not one in planar YUV.
fn picture(sample: &gst::Sample) -> Option<Picture> {
    let info = VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let plane = |index: u32| {
        let data = frame.plane_data(index).ok()?.to_vec();
        let stride = *frame.plane_stride().get(usize::try_from(index).ok()?)?;
        Some((data, usize::try_from(stride).ok()?))
    };
    if frame.n_planes() != PLANES {
        return None;
    }
    let ((y, y_stride), (u, u_stride), (v, v_stride)) = (plane(0)?, plane(1)?, plane(2)?);
    Some(Picture {
        width: info.width(),
        height: info.height(),
        planes: [y, u, v],
        strides: [y_stride, u_stride, v_stride],
    })
}

/// Returns `error` as text.
fn reason(error: impl fmt::Display) -> String {
    error.to_string()
}
