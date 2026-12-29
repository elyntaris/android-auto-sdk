# Running the service application

This guide explains how to do these tasks with the service application:

- hold an Android Auto projection session against the fake phone or a real phone;
- show the video;
- read what the application prints.

The application takes the role of the head unit: the car device that shows what the phone projects. The fake phone is a test program that acts as the phone. The guide is for developers and testers.

The phone and the application connect over USB (Universal Serial Bus), TCP (Transmission Control Protocol) or Wi-Fi. They secure the link with TLS (Transport Layer Security), using certificates and keys in PEM (Privacy-Enhanced Mail) text format.

Without a window or the [UI service](ui-service.md), the session authenticates the head unit, offers the phone no service and stays alive. With either, the application offers video, touch, driving status, night mode, three audio outputs and a microphone. It plays the audio on the default sound device, and lowers media while the phone speaks. If no sound device can be opened, it prints `no sound: ...` and drops the audio.

The application records from the default microphone only while the phone has it open, for example during a voice request. No echo cancellation is applied, so the microphone also hears the speakers.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Get and build the code](#get-and-build-the-code)
- [Arguments of the application](#arguments-of-the-application)
- [Run against the fake phone](#run-against-the-fake-phone)
- [Run with a phone](#run-with-a-phone)
- [Run with any phone](#run-with-any-phone)
- [Run over Wi-Fi](#run-over-wi-fi)
- [Move the audio focus](#move-the-audio-focus)
- [Hands-free calls](#hands-free-calls)
- [Show the video](#show-the-video)
- [Fit the screen](#fit-the-screen)
- [What the application prints](#what-the-application-prints)
- [Errors](#errors)
- [Troubleshooting](#troubleshooting)
- [Related documents](#related-documents)

## Prerequisites

- A host or development container with the tools that build the repository: Git and the Rust toolchain. Either follow the [setup guide](setup.md), which also offers a ready-made container, or install Git, [Rust](https://www.rust-lang.org/tools/install) and the GStreamer and SDL2 packages listed below yourself.
  - No prior knowledge of the Rust language is needed to follow this guide.
- For the fake phone: the `openssl` command, to make a throwaway certificate.
- For a real phone: a head unit certificate and private key in PEM format that you are allowed to use. The project provides none and no tool to obtain one.
- For a real phone over USB: access to the phone, as in [USB setup](usb-setup.md).
- For a real phone over Wi-Fi: an access point, a firewall rule and a paired phone, as in [Wireless setup](wireless-setup.md).
- To build the programs, and for the video window:
  - GStreamer 1.22 or later with its base, good, bad and libav plugins and its development packages;
  - SDL2 and its development files (`libsdl2-dev`), see [Install on the host](setup.md#install-on-the-host);
  - a graphical session.
- For voice requests, also a microphone.
- For sound, also a sound device and the plugin that reaches it, such as `gstreamer1.0-alsa`.

## Assumptions

- The computer runs Linux.
- A real phone starts a session only with a certificate that it trusts. With another certificate, accessory mode and the USB transport work, but authentication fails.

## Get and build the code

This downloads the source code and compiles the two programs used in this guide: the service application (`aa-service`) and the fake phone (`aa-fake-phone`). Building downloads the project's dependencies on the first run, so it needs network access and can take a few minutes.

1. Clone the repository and prepare the tools. Use [Install on the host](setup.md#install-on-the-host) or [Use the Docker image](setup.md#use-the-docker-image) in the setup guide.

   Both end with the repository as your current directory. Run every other command in this guide from there.

2. Build both programs:

   ```bash
   cargo build --workspace
   ```

   `cargo` is Rust's build tool; `--workspace` builds every program and library in the repository, not only these two. The `gstreamer` feature of `aa-service` is on by default. Without the GStreamer and SDL2 development packages, add `--no-default-features` to this and to every later `cargo` command. The application then has no window or sound.

3. Check that it finished without an error. The last line names the duration, such as:

   ```text
   Finished `dev` profile [unoptimized + debuginfo] target(s) in 42.17s
   ```

   The compiled programs are at `target/debug/aa-service` and `target/debug/aa-fake-phone`. The commands in this guide run them with `cargo run`. It rebuilds only what changed since the last build, so you do not need a separate build step again.

## Arguments of the application

`aa-service` has two commands:

| Command | What it does |
|---|---|
| `probe --usb-device vvvv:pppp` | Switches the phone to accessory mode and opens it |
| `run` | Holds projection sessions until you press Enter or stop it with a signal |

`run` takes these arguments in this order:

1. `--cert <file>`: the certificate chain of the head unit, PEM.
2. `--key <file>`: its private key, PEM.
3. At most one [link](#choose-the-link). It can be left out.
4. [Options](#options), in any order.

### Choose the link

The link decides where the application finds the phone.

| Link arguments | The application takes |
|---|---|
| None | [Whichever phone is on USB](#run-with-any-phone) |
| `--usb-device vvvv:pppp` | The named phone on USB |
| `--tcp-connect <ip>:<port>` | The phone or stand-in that listens on that address |
| `--wifi-listen <ip>:<port>` | A phone over Wi-Fi, and none on USB |
| `--wifi-listen <ip>:<port>` with the option `--usb-device vvvv:pppp` | A phone over Wi-Fi, or the named phone on USB |

A wireless run takes a USB phone only if you name it.

### Combine arguments

The application refuses a command line that breaks one of these rules. It prints its usage and ends with exit status `2`.

| Arguments | Rule |
|---|---|
| `--usb-device`, `--tcp-connect`, `--wifi-listen` as the link | Choose at most one |
| `--usb-device` among the options | Only with `--wifi-listen` |
| `--wifi-ssid`, `--wifi-password-file`, `--wifi-bssid` | All three with `--wifi-listen`, none without it |
| `--bt-phone` | Only with `--wifi-listen` |
| `--ws-port`, `--ws-token-file` | Both or neither |
| `--ws-port` and `--gs-video` | Not together: the UI service replaces the window |
| Any option | At most once |

Some arguments also need a Cargo feature:

- `gstreamer`, on by default: `--ws-port`, `--ws-token-file`, `--video-size`, `--screen` and the `--gs-` options;
- `wireless`: `--wifi-listen`, for a [wireless run](wireless-setup.md).

### Options

| Option | Meaning | Without it |
|---|---|---|
| `--wifi-ssid <name>` | Name of the network | |
| `--wifi-password-file <file>` | File with the password | |
| `--wifi-bssid <address>` | Hardware address of the access point | |
| `--bt-phone <address>` | Paired phone to call | The application waits for the phone |
| `--usb-device vvvv:pppp` | Phone that a wireless run also takes over USB | No phone on USB |
| `--ws-port <port>` | Show the head unit in another application, see [UI service](ui-service.md) | A window |
| `--ws-token-file <file>` | Where the service writes its token | |
| `--video-size <size>` | Size of the video: `800x480`, `1280x720`, `1920x1080`, or the portrait sizes `720x1280` and `1080x1920` | `800x480`; `720x1280` for a portrait `--screen` |
| `--screen <width>x<height>` | Size of your screen, whose shape the phone draws in, see [Fit the screen](#fit-the-screen) | The shape of the video |
| `--gs-video <pipeline>` | Video decoder | Software decoder |
| `--gs-audio-out <pipeline>` | Where sound is played | `autoaudiosink` |
| `--gs-audio-in <pipeline>` | What records the microphone | `autoaudiosrc` |

[Show the video](#show-the-video) says more about the video and sound options. [Wireless setup](wireless-setup.md) explains the Wi-Fi options.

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
           --listen 127.0.0.1:5277 \
           --video crates/aa-fake-phone/data/checkers.h264
   ```

   It prints `listening on 127.0.0.1:5277` and serves one connection after another until you stop it with Ctrl-C.

3. In a second terminal of your graphical session, run the application:

   ```bash
   cargo run -p aa-service \
       -- run \
           --cert /tmp/aa-try/cert.pem \
           --key /tmp/aa-try/key.pem \
           --tcp-connect 127.0.0.1:5277
   ```

4. Check that it prints:

   ```text
   press Enter to stop
   type lower, pause, stop or back and press Enter to move the audio focus
   VersionAgreed { major: 6, minor: 1 }
   Authenticated
   ServicesAdvertised
   ChannelOpened { channel: 2 }
   ChannelOpened { channel: 3 }
   VideoStarted { channel: 2 }
   ```

   A window shows a checkerboard.

   For a build without the `gstreamer` feature, leave out `--video` in step 2. No window opens, and the output ends at `ServicesAdvertised`.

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
> Over USB, the command sends vendor-specific requests to the device that you name. It also resets a phone that is in accessory mode:
>
> - when the command starts;
> - after a session that failed or that the application ended.
>
> Check the ID first, and connect one phone only.

1. [Find the USB ID](usb-setup.md#find-the-usb-id-of-the-phone) and [allow access](usb-setup.md#allow-access-to-the-phone).
2. Run the application with your files and the ID:

   ```bash
   cargo run -p aa-service \
       -- run \
           --cert <certificate file> \
           --key <key file> \
           --usb-device vvvv:pppp
   ```

3. Keep the phone unlocked. A working session prints the lines of step 4 of [Run against the fake phone](#run-against-the-fake-phone).

To connect to the developer head unit server of a phone instead, use `--tcp-connect` with the address that reaches it.

The application does not check the certificate of the phone. See [Architecture: Credentials](architecture.md#ds-07-credentials).

## Run with any phone

Leave out the link to let the application find the phone:

> [!WARNING]
> In this mode the application sends the accessory version request to USB devices that you did not name. A device that answers it also gets the identification strings and the request to start accessory mode. Name the phone with `--usb-device` if a connected device must not receive these.

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file>
```

- The application skips hubs, and devices with an audio, keyboard or mouse, printer, storage, smart card, video or Bluetooth interface.
- A device that does not support accessory mode is not asked again until you plug it in again.
- A device that fails in another way is given up after 3 tries.
- A new phone is found within about 5 seconds.
- A phone that offers one of the skipped interfaces is skipped too. Change its USB mode to charging or file transfer.

Not verified: detection with real phones. See [issue #135](https://github.com/honghai25985/android-auto-sdk/issues/135).

Your user needs access to the phone. The [udev rule](usb-setup.md#allow-access-to-the-phone) covers one vendor, so add a line for each phone brand. `cannot connect: no phone found; ... could not be opened` counts the devices that the application asked and your user cannot open. They need not be phones.

## Run over Wi-Fi

Wi-Fi and Bluetooth **must** be configured first. Follow [Wireless setup](wireless-setup.md), which has the command, the lines that the application prints and the errors.

To take the phone over USB as well, add `--usb-device vvvv:pppp` to that command, with the phone's ID as in [Run with a phone](#run-with-a-phone). USB setup must be done too, see [USB setup](usb-setup.md).

- While the phone is on USB, the session runs over USB and wireless Android Auto is refused. Bluetooth stays connected for calls.
- Plugging the phone in ends a wireless session, and a USB session follows.
- After the cable is out, wireless is offered again within about 10 s. A USB attempt that is running has to end first.
- Workaround: on leaving USB, the application disconnects the Bluetooth of the `--bt-phone` phone once and connects it again.
  - The reason is that calling a phone that is already connected may not start Android Auto.
  - A phone call at that moment loses the computer's speakers and microphone.
  - Without `--bt-phone`, turn Bluetooth of the phone off and on.
- Wireless is offered again after 3 attempts over USB with no session started, or 60 s after the first of them. USB is then tried again only after the cable is out for 5 s or more.
- An error that ends the program, such as a rejected certificate or a Bluetooth failure, ends a USB session too.

## Move the audio focus

A head unit with a sound of its own, such as a parking beep, can ask the phone to step back. During a session, type one of these words in the terminal and press `Enter`:

| Word | The phone is asked to |
|---|---|
| `lower` | Play on, quieter |
| `pause` | Stop for a while |
| `stop` | Stop, and not go on by itself |
| `back` | Go on after `lower` or `pause`. After `stop`, the music stays stopped |

The application plays no sound of its own for this. If the phone asks for the focus for good meanwhile, it gets it, and `back` then does nothing.

## Hands-free calls

Phone calls work while a session runs, over USB or Wi-Fi. The computer's Bluetooth hands-free service carries the call, not the application.

You need:

- A computer that offers Bluetooth hands-free. A desktop with PipeWire is one example.
- The phone paired with the computer, as in [Pair the phone](wireless-setup.md#pair-the-phone), also for a USB session.

The caller is heard on the computer's default speakers, and the computer's default microphone is sent to the caller. If the caller is quiet, raise the volume of the computer. An incoming call brings up the call screen. After a call dialled on the phone, you may have to open the call screen with its icon in the window.

Over Wi-Fi, use an access point on 5 GHz: on 2.4 GHz the session can end during a call. See [issue #128](https://github.com/honghai25985/android-auto-sdk/issues/128).

## Show the video

The window is part of the `gstreamer` feature, which is on by default. It shows the phone's screen at **800 by 480 pixels**, or as `--video-size` and `--screen` say. It takes the mouse or a touchscreen as touch, and the keyboard as the buttons of a head unit. [Issue #118](https://github.com/honghai25985/android-auto-sdk/issues/118) lists what is not verified.

Run the application with your files and the ID of the phone:

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --usb-device vvvv:pppp
```

The window opens with the first picture. Close the window or press Enter to stop. It needs a graphical session: without a display the application ends at once and says so.

To try the window without a phone, follow [Run against the fake phone](#run-against-the-fake-phone).

Each click or touch on the window prints a line in the terminal of the fake phone, such as:

```text
input: down 0 at 412,230
input: up 0 at 412,230
```

With `--video`, the fake phone uses the channels of the service application. It sends the pictures of the file in turn, **30 a second**, and then starts again. Of the other things that it receives, it prints only keys and knob turns, such as `input: key 3 down` and `input: turn 1`. A file of your own must be H.264 with start codes, **800 by 480 pixels**, with an access unit delimiter before each picture.

The keys of the window act as these buttons:

| Keyboard | Button |
|---|---|
| `Home` | Home |
| `Esc` | Back |
| Arrow keys | Up, down, left, right |
| `Enter` | Select |
| `Space` | Play or pause |
| `n`, `p` | Next, previous track |
| `m` | Voice button: asks the assistant to listen |
| `[`, `]` | Turn the knob one step back, on |

The window must have the focus, or `Enter` goes to the terminal and stops the application.

A held key is one long press. Release a key before you switch to another window. The window does not see a release that happens elsewhere, and the key stays held until it is pressed and released again.

The window is made with SDL2 (Simple DirectMedia Layer), a library for windows and input, which picks X11 or Wayland from the desktop. `GStreamer` only decodes. The window scales with the video's shape kept when you resize it. [Issue #118](https://github.com/honghai25985/android-auto-sdk/issues/118) lists what is not verified.

The pictures that the window cannot decode in time are not skipped. If more than **4 MiB** wait, or the stream cannot be decoded, the application ends the session, and the next session starts a new stream. After **three such sessions** in a row it stops: the window could not keep up with, or could not decode, the video. A minute of video without such a failure starts the count again.

### Replace the decoder, the speakers or the microphone

Three options take a [GStreamer pipeline description](https://gstreamer.freedesktop.org/documentation/tools/gst-launch.html), the syntax of `gst-launch-1.0`. Quote each description. It may name any element, so only the person who runs the application must write it.

| Option | Replaces | Default | The description must |
|---|---|---|---|
| `--gs-video` | Video decoder | `avdec_h264` | Take H.264 and give raw video, without a sink |
| `--gs-audio-out` | Speakers | `autoaudiosink` | Take raw audio and end in a sink |
| `--gs-audio-in` | Microphone | `autoaudiosrc` | Start with a source and give raw audio |

For example:

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --usb-device vvvv:pppp \
        --gs-video "v4l2h264dec" \
        --gs-audio-out "audioconvert ! pulsesink" \
        --gs-audio-in "pulsesrc"
```

`v4l2h264dec` is the hardware decoder of a Raspberry Pi 4B. The parts need their GStreamer plugins. `pulsesink` and `pulsesrc` are in the good plugins.

- The window cuts off the margins of `--screen`, so a description needs no cropping.
- The `--gs-audio-out` description is opened three times, once each for media, speech and system sounds. Choose a device that several streams can share.
  - An Advanced Linux Sound Architecture (ALSA) `hw:` device accepts one stream only, so there is no sound.
- A hardware video decoder can hold each picture until the next one arrives. The screen then stays one picture behind when it stops changing.

## Fit the screen

The video has one of a few fixed sizes. `--screen` names the size of your screen, so that the phone draws in the screen's shape. The phone leaves black margins in the video, and the window cuts them off. The window then has the shape of the screen, not its size.

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --usb-device vvvv:pppp \
        --screen 480x800
```

- The margins take pixels away from the phone. With too few left, its icons can overlap: name a larger `--video-size`.
  - For example, `--screen 1280x480` may need `--video-size 1280x720` instead of `800x480`.
- A window larger than the monitor is shrunk, and shows black bars that do not react to touch.

A screen higher than wide gets `720x1280` unless `--video-size` names a size. See [issue #108](https://github.com/honghai25985/android-auto-sdk/issues/108).

## What the application prints

Events go to standard output, failures to standard error. No key or phone name is printed. With a window or the UI service, the track of the phone's player, the turns of its route and its callers are printed. These can show where you are and who calls.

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

The application ends when you do one of these, and says goodbye to the phone first:

- press Enter;
- close the window;
- send it a signal to stop: `SIGINT`, which Ctrl-C sends, or `SIGTERM`.

While it is connecting over USB, it ends only after that attempt. The attempt can take more than **20 seconds** at the start, and after a session that failed or that the application ended. A second signal ends it at once, without the goodbye.

A closed standard input does not end it, so it can run as a service. [`android-auto.service`](../setup/android-auto.service) is a template of a systemd user unit.

## Errors

The exit status is `0` after Enter or a signal to stop, `1` for a failure and `2` for a wrong command line.

| Message | Meaning | Action |
|---|---|---|
| `cannot read <file>: ...` | A certificate or key file cannot be read. Nothing was connected. | Check the path and the access rights. |
| A message about the certificate or private key | A file holds no usable PEM data. | Check the format of both files. |
| `the phone rejects the protocol version (...)` | The phone does not accept version `6.1`. | Report the phone model and the version. |
| `no window: ...` | SDL found no display it can use. Nothing was connected. | Run in a graphical session |
| `the video output ended: ...` | The window could not open, or was closed | Check the graphical session |
| `..., in 3 sessions in a row; ...` | The window could not keep up with, or could not decode, the video | Run on a faster machine, or check the video stream |
| `the UI service needs sound; ...` | `--ws-port` was given to a build without the `gstreamer` feature | Build without `--no-default-features` |
| `this build has no window or sound; ...` | `--gs-video`, `--gs-audio-out` or `--gs-audio-in` was given to a build without the `gstreamer` feature | Build without `--no-default-features` |
| `TLS failed before the phone accepted: ...` | TLS failed **twice in a row** and no session had started. The phone may refuse the certificate. | Check that the certificate and key belong together and are accepted by phones. |

The application gives up after `the phone rejects the protocol version` and `TLS failed before the phone accepted`, because connecting again would not help.

## Troubleshooting

- **It repeats `cannot connect: no USB device found`.**
  - Without `--usb-device`, unplug the phone and plug it in again, so that it is asked again.
  - The ID changes with the USB mode of the phone. [Find it](usb-setup.md#find-the-usb-id-of-the-phone) again.
- **It repeats `cannot connect: ... Connection refused`.**
  - Nothing listens on the address. Start the fake phone or the head unit server first.
- **It repeats `Closed(Timeout)`.**
  - The phone stopped answering or did not start the session in time. Unlock the phone, then reconnect the cable.

## Related documents

- [USB setup](usb-setup.md)
- [Wireless setup](wireless-setup.md)
- [Architecture](architecture.md)
- [Verification](verification.md)
