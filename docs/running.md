# Running the service application

This guide explains how to hold an Android Auto projection session with the service application, against the fake phone or a real phone, how to show the video, and how to read what it prints. The application takes the role of the head unit: the car device that shows what the phone projects. The fake phone is a test program that acts as the phone. The guide is for developers and testers.

The phone and the application connect over USB (Universal Serial Bus), TCP (Transmission Control Protocol) or Wi-Fi. They secure the link with TLS (Transport Layer Security), using certificates and keys in PEM (Privacy-Enhanced Mail) text format.

Without a window or the [UI service](ui-service.md), the session authenticates the head unit, offers the phone no service and stays alive. With either, the application offers video, touch, driving status, night mode, three audio outputs and a microphone. It plays the audio on the default sound device, and lowers media while the phone speaks. If no sound device can be opened, it prints `no sound: ...` and drops the audio. It records from the default microphone only while the phone has it open, for example during a voice request. No echo cancellation is applied, so the microphone also hears the speakers.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Get and build the code](#get-and-build-the-code)
- [Arguments of the application](#arguments-of-the-application)
- [Run against the fake phone](#run-against-the-fake-phone)
- [Run with a phone](#run-with-a-phone)
- [Run over Wi-Fi](#run-over-wi-fi)
- [Move the audio focus](#move-the-audio-focus)
- [Hands-free calls](#hands-free-calls)
- [Show the video](#show-the-video)
- [Fit the screen](#fit-the-screen)
- [What the application prints](#what-the-application-prints)
- [Errors](#errors)
- [Troubleshooting](#troubleshooting)
- [Need to Confirm](#need-to-confirm)
- [Related documents](#related-documents)

## Prerequisites

- A host or development container with the tools that build the repository: Git and the Rust toolchain. Either follow the [setup guide](setup.md), which also offers a ready-made container, or install Git, [Rust](https://www.rust-lang.org/tools/install) and the GStreamer packages listed below yourself. No prior knowledge of the Rust language is needed to follow this guide.
- For the fake phone: the `openssl` command, to make a throwaway certificate.
- For a real phone: a head unit certificate and private key in PEM format that you are allowed to use. The project provides none and no tool to obtain one.
- For a real phone over USB: access to the phone, as in [USB setup](usb-setup.md).
- For a real phone over Wi-Fi: an access point, a firewall rule and a paired phone, as in [Wireless setup](wireless-setup.md).
- To build the programs, and for the video window: GStreamer 1.22 or later with its base, good, bad, libav and X11 (`gstreamer1.0-x`, which holds the default sink) plugins and its development packages (see [Install on the host](setup.md#install-on-the-host)), and a graphical session. For voice requests, also a microphone. For sound, also a sound device and the plugin that reaches it, such as `gstreamer1.0-alsa`.

## Assumptions

- The computer runs Linux.
- The fake phone procedure was run with OpenSSL 3.0.13 on a Debian-based distribution.
- The application has run against one real phone over USB. With a certificate it does not trust, accessory mode, the USB transport and reconnection work, but authentication does not ([TC-902 and TC-903](verification.md#manual-test-cases)). With a certificate it trusts, authentication and service discovery also succeed, including reconnection after a lost link and after a physical USB unplug and replug ([TC-901 and TC-904](verification.md#manual-test-cases)); see [Need to Confirm](#need-to-confirm) for where that certificate came from. The phone's screen has also been shown in the window, without sound ([TC-905](verification.md#tc-905)).

## Get and build the code

This downloads the source code and compiles the two programs used in this guide: the service application (`aa-service`) and the fake phone (`aa-fake-phone`). Building downloads the project's dependencies on the first run, so it needs network access and can take a few minutes.

1. Clone the repository and prepare the tools, with [Install on the host](setup.md#install-on-the-host) or [Use the Docker image](setup.md#use-the-docker-image) in the setup guide. Both end with the repository as your current directory; run every other command in this guide from there.

2. Build both programs:

   ```bash
   cargo build --workspace
   ```

   `cargo` is Rust's build tool; `--workspace` builds every program and library in the repository, not only these two. The `gstreamer` feature of `aa-service` is on by default. Without the GStreamer development packages, add `--no-default-features` to this and to every later `cargo` command; the application then has no window or sound.

3. Check that it finished without an error. The last line names the duration, such as:

   ```text
   Finished `dev` profile [unoptimized + debuginfo] target(s) in 42.17s
   ```

   The compiled programs are at `target/debug/aa-service` and `target/debug/aa-fake-phone`. The commands in this guide run them with `cargo run`, which rebuilds only what changed since the last build, so a separate build step is not needed again.

## Arguments of the application

`aa-service` has two commands:

| Command | What it does |
|---|---|
| `probe --device vvvv:pppp` | Switches the phone to accessory mode and opens it |
| `run` | Holds projection sessions until you press Enter or stop it with a signal |

`run` takes the certificate, the key and one link first, in this order:

| Argument | Meaning |
|---|---|
| `--cert <file>` | Certificate chain of the head unit, PEM |
| `--key <file>` | Its private key, PEM |
| `--device vvvv:pppp` | Link over USB: the ID of the phone |
| `--tcp <ip>:<port>` | Link over TCP: the address to connect to |
| `--wireless <ip>:<port>` | Link over Wi-Fi: the address to listen on. Needs the `wireless` feature |

Use one of the last three. The options below follow it, in any order, each at most once:

A prefix names what an option needs: `--gs-` GStreamer (the `gstreamer` feature), `--ws-` the WebSocket [UI service](ui-service.md), `--wifi-` and `--bt-` a [wireless run](wireless-setup.md) (the `wireless` feature).

| Option | Meaning | Without it |
|---|---|---|
| `--wifi-ssid <name>` | Name of the network. Required with `--wireless` | |
| `--wifi-password-file <file>` | File with the password. Required with `--wireless` | |
| `--wifi-bssid <address>` | Hardware address of the access point. Required with `--wireless` | |
| `--bt-phone <address>` | With `--wireless`: paired phone to call | The application waits for the phone |
| `--device vvvv:pppp` | With `--wireless`: also take the phone over USB | Wi-Fi only |
| `--ws-port <port>` | Show the head unit in another application instead of a window, see [UI service](ui-service.md). Needs `gstreamer`; not with `--gs-video-sink` or `--gs-video` | A window |
| `--ws-token-file <file>` | Where the service writes its token. Required with `--ws-port` | |
| `--resolution <size>` | Size of the video: `800x480`, `1280x720`, `1920x1080`, or the portrait sizes `720x1280` and `1080x1920` | `800x480`; `720x1280` for a portrait `--screen` |
| `--screen <width>x<height>` | Size of your screen, whose shape the phone draws in, see [Fit the screen](#fit-the-screen) | The shape of the video |
| `--gs-video-sink <element>` | Video sink behind the software decoder | `xvimagesink` |
| `--gs-video <pipeline>` | Video decoder and sink; not with `--gs-video-sink` | Software decoder and the sink |
| `--gs-audio-out <pipeline>` | Where sound is played | `autoaudiosink` |
| `--gs-audio-in <pipeline>` | What records the microphone | `autoaudiosrc` |

The last five options need the `gstreamer` feature. [Show the video](#show-the-video) says more about the last five; [Wireless setup](wireless-setup.md) explains the Wi-Fi options.

## Run against the fake phone

This shows a whole session without a phone. It does not show that a real phone behaves the same way.

1. In the repository root, make a throwaway certificate and key outside the repository:

   ```bash
   mkdir -p /tmp/aa-try
   openssl req \
       -x509 \
       -newkey rsa:2048 \
       -nodes \
       -days 1 \
       -subj "/CN=test head unit" \
       -keyout /tmp/aa-try/key.pem \
       -out /tmp/aa-try/cert.pem
   ```

2. Start the fake phone. It accepts only this certificate:

   ```bash
   cargo run -p aa-fake-phone \
       -- \
           --accept /tmp/aa-try/cert.pem \
           --listen 127.0.0.1:5277
   ```

   It prints `listening on 127.0.0.1:5277` and serves one connection after another until you stop it with Ctrl-C.

3. In a second terminal, run the application. `--no-default-features` leaves out the window and sound, so that this needs no graphical session:

   ```bash
   cargo run -p aa-service \
       --no-default-features \
       -- run \
           --cert /tmp/aa-try/cert.pem \
           --key /tmp/aa-try/key.pem \
           --tcp 127.0.0.1:5277
   ```

4. Check that it prints:

   ```text
   press Enter to stop
   type lower, pause, stop or back and press Enter to move the audio focus
   VersionAgreed { major: 6, minor: 1 }
   Authenticated
   ServicesAdvertised
   ```

5. Press Enter. It prints `Closed(LocalShutdown)` and ends with exit status `0`.
6. Remove the files: `rm -r /tmp/aa-try`.

To see how the application recovers, add `--script` to the command of step 2:

| Script | What the phone does | What the application does |
|---|---|---|
| `normal` | Behaves as expected (default) | Keeps the session |
| `goodbye` | Says goodbye once it knows the services | Connects again |
| `disconnect` | Closes the connection | Connects again |
| `bad-frame` | Sends a frame that breaks the protocol | Ends the session and connects again |
| `silent` | Stops answering | Ends the session after **5 seconds** and connects again |
| `incompatible-version` | Refuses the protocol version | Ends with exit status `1` |

## Run with a phone

> [!WARNING]
> Over USB, the command sends vendor-specific requests to the device that you name, and resets a phone that is in accessory mode, at its start, and after a session that failed or that the application ended. Check the ID first, and connect one phone only.

1. [Find the USB ID](usb-setup.md#find-the-usb-id-of-the-phone) and [allow access](usb-setup.md#allow-access-to-the-phone).
2. Run the application with your files and the ID:

   ```bash
   cargo run -p aa-service \
       -- run \
           --cert <certificate file> \
           --key <key file> \
           --device vvvv:pppp
   ```

3. Keep the phone unlocked. A working session prints the lines of step 4 of [Run against the fake phone](#run-against-the-fake-phone).

To connect to the developer head unit server of a phone instead, use `--tcp` with the address that reaches it.

The application does not check the certificate of the phone. See [Architecture: Credentials](architecture.md#ds-07-credentials).

## Run over Wi-Fi

Wi-Fi and Bluetooth **must** be configured first. Follow [Wireless setup](wireless-setup.md), which has the command, the lines that the application prints and the errors.

To take the phone over USB as well, add `--device vvvv:pppp` to that command, with the phone's ID as in [Run with a phone](#run-with-a-phone). USB setup must be done too, see [USB setup](usb-setup.md).

- While the phone is on USB, the session runs over USB and wireless Android Auto is refused. Bluetooth stays connected for calls.
- Plugging the phone in ends a wireless session, and a USB session follows.
- After the cable is out, wireless is offered again within about 10 s. A USB attempt that is running has to end first.
- Workaround: on leaving USB, the application disconnects the Bluetooth of the `--bt-phone` phone once and connects it again, because calling a connected phone did not start Android Auto. A phone call at that moment loses the computer's speakers and microphone. Without `--bt-phone`, turn Bluetooth of the phone off and on.
- After 3 attempts over USB with no session started, or 60 s after the first of them, wireless is offered again, and USB is tried again only after the cable is out for 5 s or more.
- An error that ends the program, such as a rejected certificate or a Bluetooth failure, ends a USB session too.

## Move the audio focus

A head unit with a sound of its own, such as a parking beep, can ask the phone to step back. During a session, type one of these words in the terminal and press `Enter`:

| Word | The phone is asked to |
|---|---|
| `lower` | Play on, quieter |
| `pause` | Stop for a while |
| `stop` | Stop, and not go on by itself |
| `back` | Go on after `lower` or `pause`. After `stop`, the music stays stopped |

A phone did this ([TC-947](verification.md#tc-947)). The application plays no sound of its own for this. If the phone asks for the focus for good meanwhile, it gets it, and `back` then does nothing.

## Hands-free calls

Phone calls work while a session runs, over USB or Wi-Fi. The computer's Bluetooth hands-free service carries the call, not the application.

You need:

- A computer that offers Bluetooth hands-free. A desktop with PipeWire did in the tested setup.
- The phone paired with the computer, as in [Pair the phone](wireless-setup.md#pair-the-phone), also for a USB session.

The caller is heard on the computer's default speakers, and the computer's default microphone is sent to the caller. If the caller is quiet, raise the volume of the computer. An incoming call brings up the call screen. After a call dialled on the phone, you may have to open the call screen with its icon in the window.

Over Wi-Fi, use an access point on 5 GHz: on 2.4 GHz the session ended during a call in one run.

## Show the video

The window is part of the `gstreamer` feature, which is on by default. It shows the phone's screen at **800 by 480 pixels**, or as `--resolution` and `--screen` say, and takes the mouse or a touchscreen as touch, and the keyboard as the buttons of a head unit. One real phone has been shown in the window and has taken touch ([TC-905 and TC-906](verification.md#manual-test-cases)).

Run the application with your files and the ID of the phone:

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --device vvvv:pppp
```

The window opens with the first picture. Close the window or press Enter to stop. With `glimagesink`, a window closed while no video arrives is not noticed; press Enter.

To try the window without a phone, follow [Run against the fake phone](#run-against-the-fake-phone), add `--video crates/aa-fake-phone/data/checkers.h264` to the command of step 2, and remove `--no-default-features` from the command of step 3. The window shows a checkerboard. Each click or touch on it prints a line in the terminal of the fake phone, such as:

```text
input: down 0 at 412,230
input: up 0 at 412,230
```

The fake phone uses the channels of the service application, sends the one picture **30 times a second** and prints nothing else that it receives but keys and knob turns, such as `input: key 3 down` and `input: turn 1`. A file of your own must be H.264 with start codes, **800 by 480 pixels**, with an access unit delimiter before each picture.

The keys of the window act as these buttons:

| Keyboard | Button |
|---|---|
| `Home` | Home |
| `Esc` | Back |
| Arrow keys | Up, down, left, right |
| `Enter` | Select |
| `Space` | Play or pause |
| `n`, `p` | Next, previous track |
| `m` | Voice button: asks the assistant to listen ([TC-946](verification.md#tc-946)) |
| `[`, `]` | Turn the knob one step back, on |

The window must have the focus, or `Enter` goes to the terminal and stops the application. A held key is one long press. Release a key before you switch to another window: the window does not see a release that happens elsewhere, and the key stays held until it is pressed and released again. Keys reach the window with `xvimagesink`, `ximagesink` and `glimagesink` on an X11 desktop ([TC-926](verification.md#tc-926)). Other sinks and Wayland were not tried. A phone acted on buttons and the knob ([TC-927](verification.md#tc-927), [TC-932](verification.md#tc-932)).

`--gs-video-sink <element>` at the end of the command names another GStreamer video sink; the default is `xvimagesink`. Which input a sink reports differs. This table comes from the functions that the plugins of GStreamer 1.24.2 use; see [Need to Confirm](#need-to-confirm), item 5:

| Sink | Mouse | Touchscreen |
|---|---|---|
| `xvimagesink`, `ximagesink` | yes | yes |
| `glimagesink` | yes | no |
| `waylandsink` | no | no |

`xvimagesink` and `ximagesink` are in the `gstreamer1.0-x` package, and `glimagesink` is in `gstreamer1.0-gl`. A sink that needs a user interface loop of its own, such as `gtksink`, does not work: the application runs none.

The pictures that the window cannot decode in time are not skipped. If more than **4 MiB** wait, or the stream cannot be decoded, the application ends the session, and the next session starts a new stream. After **three such sessions** in a row it stops: the window could not keep up with, or could not decode, the video. A minute of video without such a failure starts the count again.

### Replace the decoder, the sinks or the microphone

Three options take a [GStreamer pipeline description](https://gstreamer.freedesktop.org/documentation/tools/gst-launch.html), the syntax of `gst-launch-1.0`. Quote each description. It may name any element, so only the person who runs the application must write it.

| Option | Replaces | Default | The description must |
|---|---|---|---|
| `--gs-video` | Decoder and video sink | `avdec_h264 ! videocrop name=crop ! videoconvert ! xvimagesink` | Take H.264 and end in a sink |
| `--gs-audio-out` | Speakers | `autoaudiosink` | Take raw audio and end in a sink |
| `--gs-audio-in` | Microphone | `autoaudiosrc` | Start with a source and give raw audio |

`--gs-video` cannot be used with `--gs-video-sink`. For example:

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --device vvvv:pppp \
        --gs-video "avdec_h264 ! videoconvert ! glimagesink" \
        --gs-audio-out "audioconvert ! pulsesink" \
        --gs-audio-in "pulsesrc"
```

On a Raspberry Pi 4B this description decodes in hardware, and has run with a phone ([TC-911](verification.md#tc-911)):

```bash
--gs-video "v4l2h264dec ! videoconvert ! xvimagesink"
```

The parts need their GStreamer plugins. `pulsesink` and `pulsesrc` are in the good plugins.

- With `--screen`, a `--gs-video` description must hold `videocrop name=crop` after the decoder. Without it the margins show as black bars. Touches still arrive at the right place.

- The `--gs-audio-out` description is opened three times, once each for media, speech and system sounds. Choose a device that several streams can share. An Advanced Linux Sound Architecture (ALSA) `hw:` device accepts one stream only, so there is no sound.
- A hardware video decoder can hold each picture until the next one arrives. The screen then stays one picture behind when it stops changing.
- Touch works only if the video sink reports it (see the table above).

## Fit the screen

The video has one of a few fixed sizes. `--screen` names the size of your screen, so that the phone draws in the screen's shape: it leaves black margins in the video, and the window cuts them off. The window then has the shape of the screen, not its size.

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --device vvvv:pppp \
        --screen 480x800
```

- The margins take pixels away from the phone. With too few left, its icons can overlap: name a larger `--resolution`. One phone overlapped them with `--screen 1280x480` at `800x480`, and not at `1280x720`.
- A window larger than the monitor is shrunk, and shows black bars that do not react to touch.

A screen higher than wide gets `720x1280` unless `--resolution` names a size. See [Need to Confirm](#need-to-confirm), item 13.

## What the application prints

Events go to standard output, failures to standard error. No key or phone name is printed. With a window or the UI service, the track of the phone's player, the turns of its route and its callers are printed, which can show where you are and who calls.

| Line | Meaning |
|---|---|
| `VersionAgreed`, `Authenticated`, `ServicesAdvertised` | The session started |
| `Closed(...)` | The session ended, with the reason |
| `ChannelOpened ...` | With a window or the UI service: the phone opened a channel |
| `VideoStarted ...`, `VideoStopped ...` | The phone started or stopped its video |
| `VideoFocusRequested ...` | The phone asked who has the screen |
| `AudioStarted ...`, `AudioStopped ...` | The phone started or stopped an audio stream |
| `AudioFocusChanged ...` | The phone took or gave back the audio focus |
| `MicrophoneOpened ...`, `MicrophoneClosed ...` | The phone started or stopped listening |
| `no microphone: ...` | Recording is not possible (standard error), or the `--gs-audio-in` pipeline cannot be used |
| `no sound: ...` | No sound device could be opened, or the `--gs-audio-out` pipeline cannot be used (standard error) |
| `...; no sound until the next session` | Playing failed. The sound devices are opened again when each new session starts (standard error) |
| `player: ...`, `track: ...` | The phone's player, printed when it changes |
| `navigation: ...`, `turn: ...`, `distance: ...` | The route that the phone follows, printed when it changes |
| `call: ...` | A call of the phone, with state, name and number; `call: none` when none is left |
| `VoiceSession { active: true }` | The phone started a voice session; `false` means that it ended |
| `Unhandled ...` | The phone sent a message that the application does not handle |
| `...; starting a new session` | The window fell behind or could not decode the stream (standard error) |
| `link lost: ...` | The connection failed |
| `cannot reset the phone: ...` | The USB reset did not work. The application still tries to connect |
| `cannot connect: ...` | No connection; the reason follows |
| `connecting again in ...` | The pause before the next attempt. It grows from **0.5 to 5 seconds** until a session starts |

The application ends when you press Enter, close the window or send it a signal to stop (`SIGINT`, which Ctrl-C sends, or `SIGTERM`), and says goodbye to the phone first. While it is connecting over USB, it ends only after that attempt, which can take more than **20 seconds** at the start, and after a session that failed or that the application ended. A second signal ends it at once, without the goodbye. A closed standard input does not end it, so it can run as a service; [`android-auto.service`](android-auto.service) is a template of a systemd user unit.

## Errors

The exit status is `0` after Enter or a signal to stop, `1` for a failure and `2` for a wrong command line.

| Message | Meaning | Action |
|---|---|---|
| `cannot read <file>: ...` | A certificate or key file cannot be read. Nothing was connected. | Check the path and the access rights. |
| A message about the certificate or private key | A file holds no usable PEM data. | Check the format of both files. |
| `the phone rejects the protocol version (...)` | The phone does not accept version `6.1`. | Report the phone model and the version. |
| `the video output ended: ...` | The window could not open, or was closed | Check the sink name or `--gs-video` description and the graphical session |
| `..., in 3 sessions in a row; ...` | The window could not keep up with, or could not decode, the video | Run on a faster machine, or check the video stream |
| `the UI service needs sound; ...` | `--ws-port` was given to a build without the `gstreamer` feature | Build without `--no-default-features` |
| `this build has no window or sound; ...` | `--gs-video-sink`, `--gs-video`, `--gs-audio-out` or `--gs-audio-in` was given to a build without the `gstreamer` feature | Build without `--no-default-features` |
| `TLS failed before the phone accepted: ...` | TLS failed **twice in a row** and no session had started. The phone may refuse the certificate. | Check that the certificate and key belong together and are accepted by phones. |

The application gives up after `the phone rejects the protocol version` and `TLS failed before the phone accepted`, because connecting again would not help.

## Troubleshooting

- **It repeats `cannot connect: no USB device found`.** The ID changes with the USB mode of the phone. [Find it](usb-setup.md#find-the-usb-id-of-the-phone) again.
- **It repeats `cannot connect: ... Connection refused`.** Nothing listens on the address. Start the fake phone or the head unit server first.
- **It repeats `Closed(Timeout)`.** The phone stopped answering or did not start the session in time. Unlock the phone, then reconnect the cable.

## Need to Confirm

1. Whether resetting the phone over USB clears every failed session while the phone stays connected. It cleared a killed session with one phone ([TC-920](verification.md#tc-920)). The application also recovered from a link that timed out ([TC-904](verification.md#tc-904)); that record does not say whether it reset the phone. Try other failures and phones.
2. Whether the `--tcp` procedure works with the developer head unit server of a phone. It was not tried.
3. Whether the phone must be unlocked for a session, and whether unlocking it and reconnecting the cable ends a repeating `Closed(Timeout)`. Both are suggestions that no run with a phone supports. Try them with a phone.
4. Whether a certificate the phone's Android Auto app trusts can be obtained for this project on an ongoing basis, and from where. The developer obtained the certificate that a phone accepted separately from the project; no certificate is shipped with the SDK or committed to the repository, and none should be. See [Need to Confirm](verification.md#need-to-confirm) in Verification.
5. Whether each video sink reports a touchscreen as the table in [Show the video](#show-the-video) says. The mouse was checked with three sinks ([TC-923](verification.md#tc-923)). A touchscreen worked with `xvimagesink` on a Raspberry Pi 4B ([TC-907](verification.md#tc-907)). Check each sink with a touchscreen.
6. Whether a sink other than the default reports a closed window while no video arrives. The default and `ximagesink` do ([TC-924](verification.md#tc-924)); `glimagesink` does not. Close the window of the sink you use.
7. Whether other phones send exactly one picture in each video message, as the window assumes. One phone did ([TC-922](verification.md#tc-922)). If not, the picture would be damaged. Check with other phones.
8. Whether spoken guidance and system sounds are heard in full. Music was lowered under navigation prompts with a phone ([TC-909](verification.md#tc-909), [TC-913](verification.md#tc-913)). No confirmed source gives the byte order of the samples; music was heard with little-endian ([TC-908](verification.md#tc-908)). Listen with a phone.
9. Whether the pipelines of `--gs-video`, `--gs-audio-out` and `--gs-audio-in` work with other devices. A hardware `--gs-video` pipeline has run on a Raspberry Pi 4B ([TC-911](verification.md#tc-911), [TC-912](verification.md#tc-912)). Video started with a phone on x86_64 when `--gs-video` used `glimagesink` and the audio options named `pulsesink` and `pulsesrc`; no sound or recording was checked. Try each with its device.
10. Hands-free calls were tried with one phone on one computer. Not known: why the session ended during a call on 2.4 GHz (try again on both bands); why the call screen did not come up after a call dialled on the phone (dial again, over USB and Wi-Fi); whether the volume of the call on the phone changes how loud the caller is (try the volume keys during a call); whether the caller hears an echo (ask them with the speakers loud); and whether other phones, computers and calling applications work (try them).
11. Switching between USB and Wi-Fi in one run was tried with one phone ([TC-943](verification.md#tc-943), [TC-944](verification.md#tc-944)). Not known: what happens to a call across a switch, whether a run that starts with the cable in returns to wireless after an unplug, what happens when USB keeps failing, and whether other phones behave alike. Try each with a phone.
12. One phone sent video at `1280x720` ([TC-945](verification.md#tc-945)). A run at `1920x1080` showed the phone's screen, but the size of its video was not measured. Not known: whether it was `1920x1080` (run with a window of that size), why the picture was a bit blurred with slight artifacts at `1920x1080` (compare in a window of exactly that size, and with another decoder), whether touches land correctly at the larger sizes (tap the buttons), which pixel density suits each size (it is the same for all), and how other phones behave.
13. Whether a phone sends `1080x1920`, and whether a touchscreen acts in the right place with `--screen`. The mouse did with one phone ([TC-951](verification.md#tc-951)). Run the application with `--screen 480x800 --resolution 1080x1920` and with a touchscreen.

## Related documents

- [USB setup](usb-setup.md)
- [Wireless setup](wireless-setup.md)
- [Architecture](architecture.md)
- [Verification](verification.md)
