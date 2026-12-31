//! `aa-service`: the service application of the SDK.
//!
//! Responsibilities: the command line, and the `probe` command, which switches
//! a phone to accessory mode and opens it. The `run` command is in `session`.
//!
//! Does not own: USB access (see `aa-adapter-usb`) or the session (see
//! `aa-runtime`).
//!
//! Dependencies: `aa-adapter-usb`, the `session`, `cable`, `media` and `pages` modules
//! and, with the `wireless` feature, the `wireless` module over
//! `aa-adapter-bluez`.
//!
//! Constraints: sends USB requests to the device given on the command line or
//! to a phone that is already in accessory mode. `run` without a link also
//! sends them to each device that could be a phone.

#![forbid(unsafe_code)]

/// Writes a line to standard output, like `println!`, but drops it when nobody
/// reads any more: a panic would end a session without a goodbye.
macro_rules! say {
    ($($line:tt)*) => {{
        use std::io::Write as _;
        // Nothing can be done about a lost reader.
        let _ = writeln!(std::io::stdout(), $($line)*);
    }};
}

/// Like [`say!`], for standard error: `eprintln!` panics in the same way.
macro_rules! complain {
    ($($line:tt)*) => {{
        use std::io::Write as _;
        // Nothing can be done about a lost reader.
        let _ = writeln!(std::io::stderr(), $($line)*);
    }};
}

mod cable;
mod media;
mod news;
mod pages;
mod session;
mod sound;
#[cfg(feature = "wireless")]
mod wireless;

use aa_core::Resolution;
use std::env;
use std::net::SocketAddr;
use std::process::ExitCode;

use aa_adapter_usb::{
    AccessoryIdentity, AoaError, Bus, NusbBus, UsbId, is_accessory, open_accessory,
};

use media::Media;
use session::{Link, Pipelines, Settings, USB_TIMEOUT, Wireless, run_command};

/// Shown when the command line is not understood.
const USAGE: &str = "usage: aa-service probe --usb-device vvvv:pppp
       aa-service run --cert <file> --key <file> [--usb-device vvvv:pppp | --tcp-connect ip:port |
                  --wifi-listen ip:port --wifi-ssid <name> --wifi-password-file <file>
                  --wifi-bssid <address> [--bt-phone <address>] [--usb-device vvvv:pppp]]
                  [--media gstreamer|ffmpeg]
                  [--video-size 800x480|1280x720|1920x1080|720x1280|1080x1920]
                  [--screen <width>x<height>]
                  [--gs-video <decoder> |
                   --ws-port <port> --ws-token-file <file>]
                  [--gs-audio-out <pipeline>] [--gs-audio-in <pipeline>]";
/// Longest name of a Wi-Fi network, in bytes: the SSID limit of IEEE 802.11.
const MAX_SSID_BYTES: usize = 32;
/// Exit status for a wrong command line, as is common for Unix tools.
const EXIT_USAGE: u8 = 2;

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Request {
    /// Check that a phone enters accessory mode.
    Probe(UsbId),
    /// Hold sessions with a phone.
    Run(Box<Settings>),
}

/// Runs the command given on the command line.
///
/// Exit status: 0 on success, 1 if the command failed, 2 for a wrong command
/// line. Errors go to standard error.
fn main() -> ExitCode {
    // Not `env::args`, which panics on an argument that is not Unicode. A lossy
    // copy cannot parse as a USB ID or address, so such an argument is rejected
    // there; as a file name it is not found.
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let request = match parse_args(&args) {
        Ok(request) => request,
        Err(message) => {
            complain!("{message}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let result = match request {
        Request::Probe(phone) => probe(&NusbBus, phone)
            .map(|accessory| say!("accessory open: {accessory}"))
            .map_err(|error| error.to_string()),
        Request::Run(settings) => run_command(&settings),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            complain!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Returns what `args`, the arguments after the program name, ask for.
///
/// # Errors
///
/// A message for the user if `args` is not a valid command.
fn parse_args(args: &[String]) -> Result<Request, String> {
    let usage = || USAGE.to_owned();
    match args {
        [command, option, phone] if command == "probe" && option == "--usb-device" => {
            parse_id(phone).map(Request::Probe)
        }
        [command, cert, certificate, key, key_file, rest @ ..]
            if command == "run" && cert == "--cert" && key == "--key" =>
        {
            let (link, rest) = match rest {
                [link, target, rest @ ..] if LINKS.contains(&link.as_str()) => {
                    (parse_link(link, target)?, rest)
                }
                _ => (Link::AnyUsb, rest),
            };
            let (pipelines, mut network) = parse_options(rest).ok_or_else(usage)?;
            // Only a wireless run takes a phone over USB as well.
            let usb = match network.device.take() {
                Some(_) if !matches!(link, Link::Wireless(_)) => return Err(usage()),
                device => device.as_deref().map(parse_id).transpose()?,
            };
            let wireless = if matches!(link, Link::Wireless(_)) {
                Some(Box::new(network.complete().ok_or_else(usage)?))
            } else if network == Network::default() {
                None
            } else {
                return Err(usage());
            };
            Ok(Request::Run(Box::new(Settings {
                certificate: certificate.into(),
                key: key_file.into(),
                link,
                pipelines,
                wireless,
                usb,
            })))
        }
        _ => Err(usage()),
    }
}

/// The options of `run` that name a link, each followed by its value.
const LINKS: [&str; 3] = ["--usb-device", "--tcp-connect", "--wifi-listen"];

/// Returns the USB ID that `text` names.
///
/// # Errors
///
/// A message for the user if `text` is not of the form `vvvv:pppp`.
fn parse_id(text: &str) -> Result<UsbId, String> {
    text.parse().map_err(|error| format!("{error}\n{USAGE}"))
}

/// Returns the link that `option`, one of [`LINKS`], and its `target` name.
///
/// # Errors
///
/// A message for the user if `target` does not fit the option.
fn parse_link(option: &str, target: &str) -> Result<Link, String> {
    let usage = || USAGE.to_owned();
    Ok(match option {
        "--usb-device" => Link::Usb(parse_id(target)?),
        "--tcp-connect" => Link::Tcp(target.parse().map_err(|_| usage())?),
        // The phone is told this address, so it must name one.
        _ => Link::Wireless(
            target
                .parse()
                .ok()
                .filter(|a: &SocketAddr| !a.ip().is_unspecified() && a.port() != 0)
                .ok_or_else(usage)?,
        ),
    })
}

/// The `--wifi-*`, `--bt-phone` and `--usb-device` options of a wireless run, as far
/// as they were given.
///
/// Satisfies: F-13, DS-12
#[derive(Default, PartialEq)]
struct Network {
    /// `--wifi-ssid`.
    ssid: Option<String>,
    /// `--wifi-password-file`.
    password_file: Option<String>,
    /// `--wifi-bssid`.
    bssid: Option<String>,
    /// `--bt-phone`.
    phone: Option<String>,
    /// `--usb-device`, for a phone over USB as well.
    device: Option<String>,
}

impl Network {
    /// Returns the network if the name, password file and access point are all
    /// there and the name fits.
    ///
    /// Satisfies: F-13, DS-12
    fn complete(self) -> Option<Wireless> {
        let ssid = self
            .ssid
            .filter(|ssid| (1..=MAX_SSID_BYTES).contains(&ssid.len()))?;
        Some(Wireless {
            ssid,
            password_file: self.password_file?.into(),
            bssid: self.bssid?,
            phone: self.phone,
        })
    }
}

/// Returns the media adapters that `text` names.
///
/// Satisfies: F-08
fn media(text: &str) -> Option<Media> {
    [Media::Gstreamer, Media::Ffmpeg]
        .into_iter()
        .find(|media| media.name() == text)
}

/// Returns the video size that `text` names.
///
/// Satisfies: F-08
fn resolution(text: &str) -> Option<Resolution> {
    [
        Resolution::R800x480,
        Resolution::R1280x720,
        Resolution::R1920x1080,
        Resolution::R720x1280,
        Resolution::R1080x1920,
    ]
    .into_iter()
    .find(|resolution| {
        let (width, height) = resolution.size();
        text == format!("{width}x{height}")
    })
}

/// Returns width and height that `text` words as `<width>x<height>`, both above
/// zero.
///
/// Satisfies: F-08
fn screen(text: &str) -> Option<(u16, u16)> {
    let (width, height) = text.split_once('x')?;
    let size = (width.parse().ok()?, height.parse().ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Returns what the options at the end of `run` name, or `None` if an option
/// is unknown, repeated or has no value, names a size or media that is not
/// supported, or if both `--gs-video` and `--ws-port` are given, a `--gs-`
/// option with `--media ffmpeg`, or one of `--ws-port` and `--ws-token-file`
/// without the other.
fn parse_options(options: &[String]) -> Option<(Pipelines, Network)> {
    let mut pipelines = Pipelines::default();
    let mut network = Network::default();
    for option in options.chunks(2) {
        let [name, value] = option else {
            return None;
        };
        let slot = match name.as_str() {
            "--video-size" if pipelines.resolution.is_none() => {
                pipelines.resolution = Some(resolution(value)?);
                continue;
            }
            "--media" if pipelines.media.is_none() => {
                pipelines.media = Some(media(value)?);
                continue;
            }
            "--screen" if pipelines.screen.is_none() => {
                pipelines.screen = Some(screen(value)?);
                continue;
            }
            "--ws-port" if pipelines.web.is_none() => {
                pipelines.web = Some(value.parse().ok().filter(|port| *port != 0)?);
                continue;
            }
            "--ws-token-file" => &mut pipelines.web_token_file,
            "--gs-video" => &mut pipelines.video,
            "--gs-audio-out" => &mut pipelines.audio_out,
            "--gs-audio-in" => &mut pipelines.audio_in,
            "--wifi-ssid" => &mut network.ssid,
            "--wifi-password-file" => &mut network.password_file,
            "--wifi-bssid" => &mut network.bssid,
            "--bt-phone" => &mut network.phone,
            "--usb-device" => &mut network.device,
            _ => return None,
        };
        if slot.replace(value.clone()).is_some() {
            return None;
        }
    }
    let two_windows = pipelines.video.is_some() && pipelines.web.is_some();
    let half_a_service = pipelines.web.is_some() != pipelines.web_token_file.is_some();
    let gs =
        pipelines.video.is_some() || pipelines.audio_out.is_some() || pipelines.audio_in.is_some();
    let two_media = gs && pipelines.media == Some(Media::Ffmpeg);
    (!two_windows && !half_a_service && !two_media).then_some((pipelines, network))
}

/// Opens `phone` as an accessory, closes it again and returns the ID it has in
/// accessory mode.
///
/// Blocks for the USB requests plus at most [`USB_TIMEOUT`].
///
/// # Errors
///
/// As [`open_accessory`].
///
/// Satisfies: F-01
fn probe(bus: &impl Bus, phone: UsbId) -> Result<UsbId, AoaError> {
    let _link = open_accessory(bus, phone, &AccessoryIdentity::default(), USB_TIMEOUT)?;
    // The link does not carry the ID, so look it up while the device is open.
    bus.devices()?
        .into_iter()
        .find(|id| is_accessory(*id))
        .ok_or(AoaError::NoDevice)
}

#[cfg(test)]
mod tests {
    //! Unit tests of the command line; they touch no device.

    use super::*;

    /// Parses `line`, split at spaces.
    fn parse(line: &str) -> Result<Request, String> {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse_args(&args)
    }

    /// Only a complete command is accepted; anything else prints the usage and
    /// touches no device.
    ///
    /// Test case: TC-060
    /// Verifies: F-01
    #[test]
    fn only_a_complete_command_is_accepted() {
        let phone = UsbId {
            vendor: 0x1234,
            product: 0xABCD,
        };
        assert_eq!(
            parse("probe --usb-device 1234:abcd"),
            Ok(Request::Probe(phone))
        );
        let run = |link| {
            Ok(Request::Run(Box::new(Settings {
                certificate: "c.pem".into(),
                key: "k.pem".into(),
                link,
                pipelines: Pipelines::default(),
                wireless: None,
                usb: None,
            })))
        };
        assert_eq!(
            parse("run --cert c.pem --key k.pem --usb-device 1234:abcd"),
            run(Link::Usb(phone))
        );
        // Without a link, any phone on USB.
        assert_eq!(parse("run --cert c.pem --key k.pem"), run(Link::AnyUsb));
        assert_eq!(
            parse("run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:5277"),
            run(Link::Tcp(([127, 0, 0, 1], 5277).into()))
        );
        let named =
            parse("run --cert c.pem --key k.pem --usb-device 1234:abcd --gs-video vah264dec");
        assert!(
            matches!(&named, Ok(Request::Run(settings)) if settings.pipelines.video.as_deref() == Some("vah264dec")),
            "{named:?}"
        );
        for bad in [
            "",
            "probe",
            "probe --usb-device",
            "probe --usb-device phone",
            "probe --device 1234:abcd",
            "run --cert c.pem --key k.pem --usb-device 1234:abcd --resolution 800x480",
            "run --cert c.pem --key k.pem --tcp 127.0.0.1:5277",
            "run --cert c.pem --key k.pem --wireless 10.42.0.1:5288",
            "run --cert c.pem --key k.pem --device 1234:abcd",
            "probe --usb-device 1234:abcd extra",
            "scan --usb-device 1234:abcd",
            "run --cert c.pem --key k.pem --gs-video a --usb-device 1234:abcd",
            "run --cert c.pem --key k.pem --wifi-ssid net",
            "run --cert c.pem --key k.pem --tcp-connect localhost",
            "run --cert c.pem --key k.pem --serial 1",
            "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:5277 --gs-video",
            "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:5277 --gs-video-sink ximagesink",
            "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:5277 --window ximagesink",
            "run --key k.pem --cert c.pem --tcp-connect 127.0.0.1:5277",
        ] {
            assert!(parse(bad).unwrap_err().contains(USAGE), "{bad:?}");
        }
    }

    /// Each pipeline option takes its description, in any order, once, and
    /// `--gs-video-sink`, which the window took the place of, is refused.
    ///
    /// Test case: TC-260
    /// Verifies: F-08, F-11, F-12
    #[test]
    fn pipelines_are_taken_from_the_command_line() {
        let line = "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:5277";
        let run = |options: &[&str]| {
            let args: Vec<String> = line
                .split(' ')
                .chain(options.iter().copied())
                .map(str::to_owned)
                .collect();
            parse_args(&args)
        };
        let all = run(&[
            "--gs-audio-in",
            "a ! b",
            "--gs-video",
            "c ! d",
            "--gs-audio-out",
            "e",
        ]);
        let expected = Pipelines {
            media: None,
            video: Some("c ! d".to_owned()),
            resolution: None,
            screen: None,
            web: None,
            web_token_file: None,
            audio_out: Some("e".to_owned()),
            audio_in: Some("a ! b".to_owned()),
        };
        assert!(
            matches!(&all, Ok(Request::Run(settings)) if settings.pipelines == expected),
            "{all:?}"
        );
        for bad in [
            &["--gs-video"][..],
            &["--gs-video", "a", "--gs-video", "b"],
            &["--gs-video-sink", "b"],
            &["--speaker", "a"],
        ] {
            assert!(run(bad).unwrap_err().contains(USAGE), "{bad:?}");
        }
    }
    /// `--media` names the adapters, once, and `--gs-` options belong to
    /// `GStreamer`.
    ///
    /// Test case: TC-449
    /// Verifies: F-08, F-11, F-12
    #[test]
    fn the_media_adapters_are_taken_from_the_command_line() {
        let run = "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:1";
        for (value, media) in [("gstreamer", Media::Gstreamer), ("ffmpeg", Media::Ffmpeg)] {
            let parsed = parse(&format!("{run} --media {value}"));
            assert!(
                matches!(&parsed, Ok(Request::Run(s)) if s.pipelines.media == Some(media)),
                "{parsed:?}"
            );
        }
        for bad in [
            "--media",
            "--media vlc",
            "--media ffmpeg --media ffmpeg",
            "--media ffmpeg --gs-video x",
            "--gs-audio-out x --media ffmpeg",
            "--media ffmpeg --gs-audio-in x",
        ] {
            assert!(parse(&format!("{run} {bad}")).is_err(), "{bad:?}");
        }
    }

    /// A wireless run needs the network's name, password file and access
    /// point; they mean nothing without `--wifi-listen`.
    ///
    /// Test case: TC-328
    /// Verifies: F-13
    #[test]
    fn wireless_options_are_taken_from_the_command_line() {
        let base = "run --cert c.pem --key k.pem --wifi-listen 10.42.0.1:5288";
        let wifi = "--wifi-ssid net --wifi-password-file p --wifi-bssid AA:BB:CC:DD:EE:FF";
        let parsed = parse(&format!(
            "{base} {wifi} --bt-phone 00:11:22:33:44:55 --gs-video x"
        ));
        let Ok(Request::Run(settings)) = &parsed else {
            panic!("{parsed:?}");
        };
        assert_eq!(settings.link, Link::Wireless(([10, 42, 0, 1], 5288).into()));
        assert_eq!(
            settings.wireless,
            Some(Box::new(Wireless {
                ssid: "net".into(),
                password_file: "p".into(),
                bssid: "AA:BB:CC:DD:EE:FF".into(),
                phone: Some("00:11:22:33:44:55".into()),
            }))
        );
        assert_eq!(settings.pipelines.video.as_deref(), Some("x"));
        let long = "x".repeat(33);
        for bad in [
            base.to_owned(),
            format!("{base} --wifi-ssid net --wifi-password-file p"),
            format!("{base} {wifi} --wifi-ssid other"),
            format!(
                "{base} --wifi-ssid {long} --wifi-password-file p --wifi-bssid AA:BB:CC:DD:EE:FF"
            ),
            format!("run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:1 {wifi}"),
            format!("run --cert c.pem --key k.pem --wifi-listen 0.0.0.0:5288 {wifi}"),
            format!("run --cert c.pem --key k.pem --wifi-listen 10.42.0.1:0 {wifi}"),
        ] {
            assert!(parse(&bad).unwrap_err().contains(USAGE), "{bad:?}");
        }
    }

    /// A wireless run can also take the phone over USB; `--usb-device` means
    /// nothing among the options of another run.
    ///
    /// Test case: TC-344
    /// Verifies: F-07, F-13
    #[test]
    fn a_wireless_run_takes_a_usb_phone_too() {
        let base = "run --cert c.pem --key k.pem --wifi-listen 10.42.0.1:5288";
        let wifi = "--wifi-ssid net --wifi-password-file p --wifi-bssid AA:BB:CC:DD:EE:FF";
        let parsed = parse(&format!("{base} {wifi} --usb-device 04e8:6860"));
        let Ok(Request::Run(settings)) = &parsed else {
            panic!("{parsed:?}");
        };
        assert!(matches!(settings.link, Link::Wireless(_)));
        assert_eq!(settings.usb, "04e8:6860".parse().ok());
        for bad in [
            format!("{base} {wifi} --usb-device 04e8:6860 --usb-device 04e8:6860"),
            format!("{base} {wifi} --usb-device phone"),
            "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:1 --usb-device 04e8:6860"
                .to_owned(),
            "run --cert c.pem --key k.pem --usb-device 04e8:6860 --usb-device 04e8:6860".to_owned(),
        ] {
            assert!(parse(&bad).unwrap_err().contains(USAGE), "{bad:?}");
        }
    }

    /// Test case: TC-360
    /// Verifies: F-08
    #[test]
    fn the_resolution_is_taken_from_the_command_line() {
        let run = "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:1";
        for (text, expected) in [
            ("800x480", Resolution::R800x480),
            ("1280x720", Resolution::R1280x720),
            ("1920x1080", Resolution::R1920x1080),
        ] {
            let parsed = parse(&format!("{run} --video-size {text}"));
            assert!(
                matches!(&parsed, Ok(Request::Run(s)) if s.pipelines.resolution == Some(expected)),
                "{parsed:?}"
            );
        }
        for bad in [
            format!("{run} --video-size 640x480"),
            format!("{run} --video-size 800x480 --video-size 800x480"),
        ] {
            assert!(parse(&bad).unwrap_err().contains(USAGE), "{bad:?}");
        }
    }

    /// The screen's size is taken from the command line.
    ///
    /// Test case: TC-383
    /// Verifies: F-08
    #[test]
    fn the_screen_is_taken_from_the_command_line() {
        let run = "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:1";
        let parsed = parse(&format!("{run} --screen 480x800 --video-size 1080x1920"));
        assert!(
            matches!(&parsed, Ok(Request::Run(s)) if s.pipelines.screen == Some((480, 800))
                && s.pipelines.resolution == Some(Resolution::R1080x1920)),
            "{parsed:?}"
        );
        for bad in [
            "0x800",
            "480x",
            "480",
            "70000x1",
            "480x800 --screen 480x800",
        ] {
            assert!(parse(&format!("{run} --screen {bad}")).is_err(), "{bad:?}");
        }
    }

    /// The UI service takes a port and a token file, both or neither, and
    /// stands in for the window.
    ///
    /// Test case: TC-406
    /// Verifies: F-19
    #[test]
    fn the_ui_service_is_taken_from_the_command_line() {
        let run = "run --cert c.pem --key k.pem --tcp-connect 127.0.0.1:1";
        let parsed = parse(&format!("{run} --ws-port 8765 --ws-token-file t"));
        assert!(
            matches!(&parsed, Ok(Request::Run(s)) if s.pipelines.web == Some(8765)
                && s.pipelines.web_token_file.as_deref() == Some("t")),
            "{parsed:?}"
        );
        for bad in [
            "--ws-port 8765",
            "--ws-token-file t",
            "--ws-port 0 --ws-token-file t",
            "--ws-port 70000 --ws-token-file t",
            "--ws-port 1 --ws-token-file t --gs-video fakesink",
            "--ws-port 1 --ws-port 2 --ws-token-file t",
        ] {
            assert!(parse(&format!("{run} {bad}")).is_err(), "{bad:?}");
        }
    }
}
