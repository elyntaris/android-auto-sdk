# Running the service application

This guide explains how to do these tasks with the service application in its Docker image:

- build the image;
- hold an Android Auto projection session against the fake phone or a real phone;
- show the video;
- read what the application prints;
- build and test the SDK.

The application takes the role of the head unit: the car device that shows what the phone projects. The fake phone is a test program that acts as the phone. The guide is for developers and testers.

The phone and the application connect over USB (Universal Serial Bus), TCP (Transmission Control Protocol) or Wi-Fi. They secure the link with TLS (Transport Layer Security), using certificates and keys in PEM (Privacy-Enhanced Mail) text format.

Without a window or the [UI service](ui-service.md), the session authenticates the head unit, offers the phone no service and stays alive. With either, the application offers video, touch, driving status, night mode, three audio outputs and a microphone. It plays the audio on the default sound device, and lowers media while the phone speaks. If no sound device can be opened, it prints `no sound: ...` and drops the audio.

The application records from the default microphone only while the phone has it open, for example during a voice request. No echo cancellation is applied, so the microphone also hears the speakers.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Build the image](#build-the-image)
- [Start a container](#start-a-container)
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
- [Build and test the SDK](#build-and-test-the-sdk)
- [Related documents](#related-documents)

## Prerequisites

- [Docker](https://docs.docker.com/engine/install/), an account that may run `docker`, and Git.
- [BuildKit](https://docs.docker.com/build/buildkit/), to build either image. Some distributions package it separately, as `docker-buildx`.
- Network access, to build the images.
- For a real phone: a head unit certificate and private key in PEM format that you are allowed to use. The project provides none and no tool to obtain one.
- For a real phone over USB: access to the phone, as in [USB setup](usb-setup.md).
- For a real phone over Wi-Fi: an access point, a firewall rule and a paired phone, as in [Wireless setup](wireless-setup.md).
- For sound and voice requests: a PulseAudio or PipeWire sound server, and a microphone.
- For the window: an X11 desktop.
- For the fake phone: the `openssl` command, to make a throwaway certificate.

## Assumptions

- The computer runs Linux.
- The images are based on Debian 13.
- A real phone starts a session only with a certificate that it trusts. With another certificate, accessory mode and the USB transport work, but authentication fails.

## Build the image

The `service` target of [`setup/Dockerfile`](../setup/Dockerfile) holds `aa-service` with its `gstreamer`, `ffmpeg` and `wireless` features. To build without Docker, see [Native build](native-build.md).

1. Clone the repository and enter it. Run every command in this guide from there.

   ```bash
   git clone https://github.com/honghai25985/android-auto-sdk.git
   cd android-auto-sdk
   ```

2. Build the image. The first build compiles the application and its tools, so it takes several minutes. Later builds reuse the compiled dependencies.

   Docker keeps them on disk. `docker builder prune` removes the unused build cache of every project, including this one.

   ```bash
   docker build \
       -f setup/Dockerfile \
       --target service \
       -t aa-service \
       .
   ```

## Start a container

Put the certificate as `cert.pem` and the key as `key.pem` in a directory of your own, outside the repository. The image holds neither. In the commands, replace `<directory>` with the full path of that directory. Replace `vvvv:pppp` with the [USB ID](usb-setup.md#find-the-usb-id-of-the-phone) of the phone.

A command has three parts: the Docker options, the image name `aa-service`, and the [arguments of the application](#arguments-of-the-application).

This command runs the [UI service](ui-service.md), which gives the screen to another application, with a phone over USB:

```bash
docker run \
    --rm -it \
    --user "$(id -u):$(id -g)" \
    --network host \
    -v <directory>:/data \
    -v /dev/bus/usb:/dev/bus/usb \
    --device-cgroup-rule 'c 189:* rmw' \
    -v "$XDG_RUNTIME_DIR/pulse/native":/run/pulse \
    -e PULSE_SERVER=unix:/run/pulse \
    aa-service run \
        --cert /data/cert.pem \
        --key /data/key.pem \
        --usb-device vvvv:pppp \
        --ws-port 8765 \
        --ws-token-file /data/token
```

It prints `serving the UI on 127.0.0.1:8765`, and `ServicesAdvertised` once the phone session is up. Press Enter to stop.

| Docker option | Gives access to |
|---|---|
| `--network host` | The UI service port, which listens on `127.0.0.1` only |
| `-v <directory>:/data` | Your certificate and key, and the token file that the service writes |
| `-v /dev/bus/usb...` and `--device-cgroup-rule` | USB devices, including the phone after it switches to accessory mode |
| `-v .../pulse/native` and `PULSE_SERVER` | The sound server of your session |

The host still needs the [USB access rule](usb-setup.md#allow-access-to-the-phone). The USB options let the container reach every USB device that your user can open.

To show a window instead, remove the two `--ws-` arguments. Then add these Docker options before the image name:

```bash
--device /dev/dri \
--group-add "$(stat -c %g /dev/dri/renderD128)" \
--group-add "$(getent group video | cut -d: -f3)" \
-e DISPLAY="$DISPLAY" \
-v /tmp/.X11-unix:/tmp/.X11-unix \
-v "$XAUTHORITY":/tmp/xauthority \
-e XAUTHORITY=/tmp/xauthority \
```

Without the `/dev/dri` options, the video output falls behind and the application starts new sessions.

Not verified: the USB, sound, microphone and wireless options with a phone. See [issue #121](https://github.com/honghai25985/android-auto-sdk/issues/121).

## Arguments of the application

The arguments follow the image name `aa-service`. A file path is a path in the container, such as `/data/cert.pem`.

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
| `--media ffmpeg` and a `--gs-` option | Not together: those options describe GStreamer |
| Any option | At most once |

The image has every argument. A [native build](native-build.md#cargo-features) without a feature refuses some of them.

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
| `--media <name>` | Media framework: `gstreamer` or `ffmpeg`, see [Choose the media framework](#choose-the-media-framework) | `gstreamer` |
| `--gs-video <pipeline>` | Video decoder | Software decoder |
| `--gs-audio-out <pipeline>` | Where sound is played | `autoaudiosink` |
| `--gs-audio-in <pipeline>` | What records the microphone | `autoaudiosrc` |

[Show the video](#show-the-video) says more about the video and sound options. [Wireless setup](wireless-setup.md) explains the Wi-Fi options.

## Run against the fake phone

This shows a whole session without a phone. It does not show that a real phone behaves the same way. The fake phone runs in the development image.

1. Make a throwaway certificate and key outside the repository:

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

2. Build the development image:

   ```bash
   docker build \
       -f setup/Dockerfile \
       -t aa-sdk-dev \
       .
   ```

3. Start the fake phone. It accepts only this certificate:

   ```bash
   docker run \
       --rm -it \
       --init \
       --user "$(id -u):$(id -g)" \
       --network host \
       -v "$PWD":/work \
       -v /tmp/aa-try:/data \
       aa-sdk-dev \
       cargo run -p aa-fake-phone -- \
           --accept /data/cert.pem \
           --listen 127.0.0.1:5277 \
           --video crates/aa-fake-phone/data/checkers.h264
   ```

   It prints `listening on 127.0.0.1:5277` and serves one connection after another until you press Ctrl-C.

4. In a second terminal, run the application with a UI service:

   ```bash
   docker run \
       --rm -it \
       --user "$(id -u):$(id -g)" \
       --network host \
       -v /tmp/aa-try:/data \
       aa-service run \
           --cert /data/cert.pem \
           --key /data/key.pem \
           --tcp-connect 127.0.0.1:5277 \
           --ws-port 8765 \
           --ws-token-file /data/token
   ```

5. Check that it prints these lines, among others:

   ```text
   serving the UI on 127.0.0.1:8765
   VersionAgreed { major: 6, minor: 1 }
   Authenticated
   ServicesAdvertised
   ```

   It also prints `no sound: ...`, because this command gives the container no sound server.

   To see the video, follow [UI service](ui-service.md). For a window instead, remove the two `--ws-` arguments and add the window options of [Start a container](#start-a-container) before `aa-service`. The window shows a checkerboard.

6. Press Enter. It prints `Closed(LocalShutdown)` and ends with exit status `0`.
7. Remove the files: `rm -r /tmp/aa-try`.

To see how the application recovers, add `--script` to the fake phone command in step 3:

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
2. Run the command of [Start a container](#start-a-container) with the ID.
3. Keep the phone unlocked. A working session prints `ServicesAdvertised`, as in step 5 of [Run against the fake phone](#run-against-the-fake-phone).

To connect to the developer head unit server of a phone instead, use `--tcp-connect` with the address that reaches it.

The application does not check the certificate of the phone. See [Architecture: Credentials](architecture.md#ds-07-credentials).

## Run with any phone

Leave out the link to let the application find the phone:

> [!WARNING]
> In this mode the application sends the accessory version request to USB devices that you did not name. A device that answers it also gets the identification strings and the request to start accessory mode. Name the phone with `--usb-device` if a connected device must not receive these.

Run the command of [Start a container](#start-a-container) without the line `--usb-device vvvv:pppp`.

- The application skips hubs, and devices with an audio, keyboard or mouse, printer, storage, smart card, video or Bluetooth interface.
- A device that does not support accessory mode is not asked again until you plug it in again.
- A device that fails in another way is given up after 3 tries.
- A new phone is found within about 5 seconds.
- A phone that offers one of the skipped interfaces is skipped too. Change its USB mode to charging or file transfer.

Not verified: detection with real phones. See [issue #135](https://github.com/honghai25985/android-auto-sdk/issues/135).

Your user needs access to the phone. The [udev rule](usb-setup.md#allow-access-to-the-phone) covers one vendor, so add a line for each phone brand. `cannot connect: no phone found; ... could not be opened` counts the devices that the application asked and your user cannot open. They need not be phones.

## Run over Wi-Fi

Wi-Fi and Bluetooth **must** be configured first. Follow [Wireless setup](wireless-setup.md), which has the arguments, the lines that the application prints and the errors.

Put the Wi-Fi password file in `<directory>` and give it as `/data/<file>`. Add these Docker options before the image name:

```bash
-v /run/dbus/system_bus_socket:/run/dbus/system_bus_socket \
--security-opt apparmor=unconfined \
```

> [!WARNING]
> `apparmor=unconfined` removes the AppArmor protection of this container. Docker's default profile blocks D-Bus, which the application needs to reach Bluetooth. The container can then talk to every service that your user can reach on the system D-Bus.

In the application arguments, replace `--usb-device vvvv:pppp` with the [wireless options](wireless-setup.md#run-the-application).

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

The window is part of the `gstreamer` and `ffmpeg` features. `gstreamer` is on by default. The window shows the phone's screen at **800 by 480 pixels**, or as `--video-size` and `--screen` say. It takes the mouse or a touchscreen as touch, and the keyboard as the buttons of a head unit. [Issue #118](https://github.com/honghai25985/android-auto-sdk/issues/118) lists what is not verified.

For the window, start the container with the [window options](#start-a-container).

The window opens with the first picture, or with its own screen if the phone asks for that first. Close the window, or press Enter in the terminal, to stop. It needs a desktop: without a display the application ends at once and says so.

The "Exit" icon among the phone's applications leaves the phone's picture. The window then shows one button with a car on a small screen. Click or touch it, or press `Enter` in the window, to go back. The session goes on, so music and calls continue.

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

### Choose the media framework

The application uses GStreamer unless you add `--media ffmpeg`. FFmpeg then replaces GStreamer for video, sound and microphone.

| With `--media ffmpeg` | Video decoder | Speakers and microphone |
|---|---|---|
| Window | FFmpeg, in software | SDL2 |
| UI service (`--ws-port`) | None | FFmpeg, through a PulseAudio server |

- The container needs the same [options](#start-a-container) as with GStreamer. The UI service needs the PulseAudio socket, because it cannot use ALSA.
- FFmpeg has no hardware decoding here, and the `--gs-` options do not apply.
- The application gives up if the PulseAudio server of the UI service does not answer within 2 seconds. It then says `audio is off until the program restarts` and goes on without sound and microphone.
  - Check the server, then start the application again.
- With a phone, these are not verified ([issue #141](https://github.com/honghai25985/android-auto-sdk/issues/141)):
    - the window and the microphone on aarch64;
    - the UI service on x86_64;
    - the UI service's microphone, voice requests, navigation prompts and system sounds.

### Replace the decoder, the speakers or the microphone

Three options take a [GStreamer pipeline description](https://gstreamer.freedesktop.org/documentation/tools/gst-launch.html), the syntax of `gst-launch-1.0`. Quote each description. It may name any element, so only the person who runs the application must write it.

| Option | Replaces | Default | The description must |
|---|---|---|---|
| `--gs-video` | Video decoder | `avdec_h264` | Take H.264 and give raw video, without a sink |
| `--gs-audio-out` | Speakers | `autoaudiosink` | Take raw audio and end in a sink |
| `--gs-audio-in` | Microphone | `autoaudiosrc` | Start with a source and give raw audio |

For example, add these application arguments:

```bash
--gs-audio-out "audioconvert ! pulsesink" \
--gs-audio-in "pulsesrc"
```

[Decode in hardware](#decode-in-hardware) shows the settings for a hardware decoder.

- The window cuts off the margins of `--screen`, so a description needs no cropping.
- The `--gs-audio-out` description is opened three times, once each for media, speech and system sounds. Choose a device that several streams can share.
  - An Advanced Linux Sound Architecture (ALSA) `hw:` device accepts one stream only, so there is no sound.
- A hardware video decoder can hold each picture until the next one arrives. The screen then stays one picture behind when it stops changing.

### Decode in hardware

The image decodes in software by default. A hardware decoder needs its device in the container and the `--gs-video` argument. Both apply to the window only, because the UI service does not decode video.

| Hardware | Docker options, besides the window options | Application argument | Extra driver |
|---|---|---|---|
| Raspberry Pi 4B | `--device /dev/video10`, `--device /dev/video11`, `--device /dev/video12` | `--gs-video v4l2h264dec` | None |
| Intel graphics | None | `--gs-video vah264dec` | `intel-media-va-driver` |

The window options already pass `/dev/dri` and add the groups that may open the devices.

For Intel graphics, the image has no driver for VA-API (Video Acceleration API). Make an image that adds it, and start containers from `aa-service-intel`:

```bash
docker build -t aa-service-intel - <<'END'
FROM aa-service
RUN apt-get update \
 && apt-get install -y --no-install-recommends intel-media-va-driver
END
```

Not verified: hardware decoding through the application in a container. See [issue #139](https://github.com/honghai25985/android-auto-sdk/issues/139).

## Fit the screen

The video has one of a few fixed sizes. `--screen` names the size of your screen, so that the phone draws in the screen's shape. The phone leaves black margins in the video, and the window cuts them off. The window then has the shape of the screen, not its size.

For example, add the application argument `--screen 480x800`.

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
| `this build has no ...; build with the ... feature` | `--media` names a framework that the build does not have | See [Cargo features](native-build.md#cargo-features) |
| `no window: ...` | SDL found no display it can use. Nothing was connected. | Start the container with the [window options](#start-a-container) |
| `the video output ended: ...` | The window could not open, or was closed | Check the desktop |
| `..., in 3 sessions in a row; ...` | The window could not keep up with, or could not decode, the video | Run on a faster machine, or check the video stream |
| `the UI service needs sound; ...` | `--ws-port` was given to a build without the `gstreamer` and `ffmpeg` features | See [Cargo features](native-build.md#cargo-features) |
| `the --gs- options need GStreamer` | A `--gs-` option was given to a build without the `gstreamer` feature | See [Cargo features](native-build.md#cargo-features) |
| `this build has no window or sound; ...` | A window option was given to a build without the `gstreamer` and `ffmpeg` features | See [Cargo features](native-build.md#cargo-features) |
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

## Build and test the SDK

The image, based on Debian 13, holds the tools. The source code stays on your computer and is mounted into the container.

1. Build the development image, as in step 2 of [Run against the fake phone](#run-against-the-fake-phone).
2. Run all quality gates (automated checks that must all pass):

   ```bash
   docker run \
       --rm \
       --user "$(id -u):$(id -g)" \
       -v "$PWD":/work \
       aa-sdk-dev
   ```

   The command ends with exit status `0`. It writes build output to `target/docker/`. Keep `--user`: Git in the container refuses a directory that another user owns. Each run needs network access, because it downloads the dependencies again.

Build the image again after `rust-toolchain.toml` changes.

To run another command, add it at the end, for example `aa-sdk-dev cargo test --workspace`. For a shell, add `-it` before the image name and end with `aa-sdk-dev bash`.

Run the container from a clone, not from a Git worktree: the credential check needs the repository data, which a worktree keeps elsewhere.

The image does not hold the tools of the [release checks](process.md#release-checks).

## Related documents

- [Native build](native-build.md)
- [USB setup](usb-setup.md)
- [Wireless setup](wireless-setup.md)
- [UI service](ui-service.md)
- [Architecture](architecture.md)
- [Verification](verification.md)
