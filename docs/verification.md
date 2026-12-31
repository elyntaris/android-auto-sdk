# Verification

This document describes how the software requirements are checked and records the results. It is for developers, testers and reviewers.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Strategy](#strategy)
- [Verification methods](#verification-methods)
- [Evidence](#evidence)
- [Manual test cases](#manual-test-cases)
- [Milestone status](#milestone-status)
- [Related documents](#related-documents)

## Prerequisites

- For real-phone checks: an Android phone with Android Auto, a USB data cable, and a certificate and private key. The developer supplies the certificate and key for internal testing.
- From M5: a Raspberry Pi 4B.

## Assumptions

The recorded results come from this environment:

- Host: a Debian-based distribution on x86_64, kernel 7.0.0-44-generic.
- Rust **1.94.1**; for the sanitizer and fuzz runs, Rust **1.103.0**-nightly (2026-12-23).
- cargo-deny 0.22.3, cargo-fuzz 0.13.2, cargo-semver-checks 0.52.0.
- ARM64 linker: `aarch64-linux-gnu-gcc` 13.3.0.

## Strategy

- Protocol logic must be unit-tested with mocks and fuzzed. No phone is needed.
- Transport and session tests must use the fake phone peer in automated runs and a real phone by hand.
- The developer runs the real-phone and Raspberry Pi checks. Results state the phone model, Android version and Android Auto version when these were recorded.
- Automated gates are local scripts. In this document, "CI" means these scripts, which [Process](process.md#automated-gates) describes.

## Verification methods

This table states how each software requirement must be checked. It is a plan, not a result.

| Method | Requirements |
|---|---|
| Unit test | F-02, F-03, F-04, F-06, F-09, F-10, F-14, F-15, F-19, Q-01, Q-02, Q-04 |
| Integration test | F-01, F-02, F-05, F-07 to F-16, F-19; I-05 (used by tests) |
| Real phone | F-01, F-07, F-18, F-19 |
| Fuzz test | F-03, Q-01 |
| Review | I-02 (with rustdoc), Q-04 |
| CI job | I-01 (`cargo-semver-checks`), I-03, I-04 (dependency check) |
| Developer build | I-07 (Yocto builds on both releases) |
| Developer run | I-08 (x86_64 and Raspberry Pi 4B) |
| Measurement | T-01 to T-07 |
| To be defined | F-17, apart from media status, navigation and phone status |
| Unit test and real phone | F-17: media status, navigation and phone status |

The Q-01 status covers these items:

- the buffered input length
- the frame header
- the order and flags of fragments
- the presence of a message ID
- the session states up to the channels
- ping with the settings the phone sends
- goodbye

The F-03 status covers framing, fragmentation and reassembly against hand-written bytes. It also covers opening a channel and messages in both directions against a stand-in for TLS. It does not cover closing a channel. A real phone has opened channels and sent video ([TC-905](#tc-905)).

The Q-02 status covers the input and reassembly buffers and the engine queues.

The `run` command of `aa-service` holds a session with the fake phone over TCP and stops on a line of input. With the `gstreamer` feature, it was also run by hand against the fake phone program with `--video`. A window of **800 by 480 pixels** opened on an X11 desktop and the video started. No script checks this, and no touch was made.

The F-04 and F-05 status covers the order of the session start against hand-written bytes and a stand-in for TLS. F-05 also covers the `aa-tls` handshake, decryption and encryption against an in-memory `rustls` server.

A whole session, from the version request to the goodbye, also runs end to end between the core and `aa-fake-phone`. This shows that both sides of this project agree. The fake phone also serves over TCP. There the runner starts a new session with real TLS after a disconnect, a broken frame, silence and a goodbye.

I-05 covers only that fake phone, not session replay. With a real phone, authentication succeeds with a certificate it trusts ([TC-904](#tc-904)).

The F-06 status covers that the discovery response lists only registered services. It also covers the descriptors of these services: video, touch, sensor, audio, microphone, media status, navigation and phone status.

The F-17 status covers these messages:

- the media status and navigation messages against hand-written bytes, and with a phone ([TC-949](#tc-949))
- the phone status messages against hand-written bytes, and with a phone ([TC-950](#tc-950))

The other additional services are not built.

The F-12 status covers the microphone messages against hand-written bytes. It also covers the application against a stand-in microphone and the fake phone, and recording from a `GStreamer` test source. A real phone has answered voice requests ([TC-910](#tc-910)).

The `aa-adapter-ffmpeg` and SDL sound tests use these:

- a test clip
- SDL's dummy driver
- a sound server that does not exist
- a sound server that never answers

Playing and recording through PulseAudio was checked by hand on a silent sink. With a phone, `--media ffmpeg` is checked in a window on x86_64 ([TC-954](#tc-954)). On aarch64, the UI service played music with it ([TC-956](#tc-956)). Not checked are its window and microphone there, and the UI service on x86_64 ([issue #141](https://github.com/honghai25985/android-auto-sdk/issues/141)).

The F-11 status covers these items:

- the audio and focus messages against hand-written bytes
- the lowering of media against stand-ins
- samples reaching a `GStreamer` sink without a sound device

With a real phone, the F-11 results are:

- The phone's music has been heard ([TC-908](#tc-908)).
- Music has been lowered under navigation prompts ([TC-909](#tc-909)).
- System sounds have not been checked.

Taking and returning the audio focus is checked against hand-written bytes, and with a phone ([TC-947](#tc-947)).

The F-08 status covers the video channel messages against hand-written bytes and a stand-in for TLS. Its automated tests do not cover a hardware decoder. A real phone's screen was shown on a desktop ([TC-905](#tc-905)) and on a Raspberry Pi 4B ([TC-907](#tc-907)). On the Raspberry Pi 4B, it was also shown once by hand with `v4l2h264dec` ([TC-911](#tc-911)).

The F-09 and F-10 status covers the input and sensor messages the same way. A real phone has taken touch ([TC-906](#tc-906) and [TC-907](#tc-907)). A phone has asked for night mode and driving status ([TC-921](#tc-921)). Whether it acts on the values is not recorded.

In automated tests, the audio and focus messages use hand-written bytes only. Video data and a touch also cross a whole session with real TLS against `aa-fake-phone` (TC-191). The `GStreamer` adapter decodes a test clip without a window. The SDL adapter returns injected presses on SDL's dummy display.

Touch on a real window has been tried by hand:

- with an unrecorded input device ([TC-906](#tc-906))
- with a touchscreen ([TC-907](#tc-907))

The F-14 status covers these items:

- the key descriptor and reports against hand-written bytes
- the window keys through the SDL adapter
- the application against a stand-in window
- the fake phone

For F-14 with a real phone, see [TC-927](#tc-927) and [TC-932](#tc-932).

The F-15 status covers the sensor descriptor, subscriptions and values against hand-written bytes. See [TC-930](#tc-930) for a real phone. The sensor error is checked against hand-written bytes only and was not tried with a phone. The service application offers no vehicle sensor.

The F-07 status covers the setup timeout, ping and goodbye against passed-in times. The runner of `aa-runtime` covers disconnection, recovery and reconnection against a scripted link and, over TCP, against the fake phone. With a real phone, reconnection works without a restart of the host application. This applies both after a lost link ([TC-902](#tc-902)) and after a physical USB unplug and replug ([TC-901](#tc-901)).

The F-13 status covers the start-up exchange against hand-written bytes, and one run of a throwaway program with a phone ([TC-934](#tc-934)). Tests also cover the service application's command line, call and hold policy and session reports, against a stand-in radio and a local TCP connection.

With a real phone, the F-13 results are:

- Projection over Wi-Fi showed picture and took touch ([TC-935](#tc-935)).
- It reconnected ([TC-936](#tc-936), [TC-937](#tc-937), [TC-938](#tc-938)).
- The sound sometimes broke up with the access point on 2.4 GHz ([TC-939](#tc-939)).
- The sound did not break up on 5 GHz with another phone ([TC-940](#tc-940)).

The F-16 status covers native phone calls with one phone on one desktop, through the computer's own Bluetooth hands-free ([TC-941](#tc-941) and [TC-942](#tc-942)). Calls of other applications and echo were not checked.

The F-18 status covers a real phone whose Android Auto app refuses the session. The SDK does not authenticate that session, and still ends it cleanly ([TC-902](#tc-902) and [TC-903](#tc-903)).

The Q-04 status covers only two points. Credential errors of `aa-tls` hold no key text, and a printed event of the core holds no message bytes. It does not cover any logging of audio, video or personal data beyond that.

The F-02 status covers TCP over loopback, and the byte stream logic for received USB bulk data against a mock. It does not cover writing over USB or real USB transfers. These have run by hand with one phone ([TC-905](#tc-905)).

The F-01 status covers the AOA setup requests and the discovery and reconnection logic against mocks, and one real-phone run ([TC-900](#manual-test-cases)). It does not cover other phones or hosts.

## Evidence

Records name the application as it was called at the time of the run, which may be `aa-example`. They also name its options as they were then.

Record here the evidence for requirements checked by review, CI job, developer build or measurement. `Result` is `pass`, `fail` or `not run`. The rows below were checked on 2026-12-25 in the environment in [Assumptions](#assumptions), unless a row states its own date and machine. "Review" means reading the files, not a tool result.

| ID | Evidence | Result |
|---|---|---|
| I-01 | Review: the SDK is a Rust API only, with no C or C++ API, and its crates have version 0.2.0. `scripts/release-check.sh` compares the API with the latest release tag. | pass |
| I-02 | Review of the public items of `aa-core`, `aa-platform`, `aa-adapter-tcp`, `aa-adapter-usb`, `aa-adapter-gstreamer`, `aa-adapter-bluez` and `aa-runtime`: ownership, thread safety, blocking and cancellation are stated or follow from the type. `aa-core` reports owned events that the caller polls. The callbacks are the methods of the `Host` trait of `aa-runtime`, which `run` calls on its own thread. | pass |
| I-03 | `scripts/release-check.sh` built the workspace for x86_64 and cross-compiled it for `aarch64-unknown-linux-gnu`. A manual `file target/aarch64-unknown-linux-gnu/debug/aa-example` reported an ARM aarch64 executable; no script checks this. No script runs anything on ARM64 hardware; the example application was built and run by hand on a Raspberry Pi 4B ([TC-907](#tc-907)). | pass |
| I-04 | `scripts/check-core-deps.sh`: the normal dependencies of `aa-core`, for all targets and features, are `prost` and the crates it needs. None is an OS, board, multimedia or GUI crate. | pass |
| T-07 | Measured on 2026-12-26: the same `aa-core` source builds and runs on x86_64 and on a Raspberry Pi 4B (aarch64). It has no code for a particular target. Revision `d3d0865` was built on both. | pass |

## Manual test cases

The window is made with SDL2. The results below for the window, touch and keys were recorded with the window that `GStreamer` made before, and name its video sinks.

Only what the record of 2026-12-29 below names has been repeated with the SDL2 window. [TC-911](#tc-911) names the description of that window; with this one it is `--gs-video v4l2h264dec`. See [issue #118](https://github.com/honghai25985/android-auto-sdk/issues/118).

| ID | Test case | Verifies | Result |
|---|---|---|---|
| <a id="tc-900"></a>TC-900 | Connect a real phone over USB and run Android Open Accessory (AOA) setup. The phone enters accessory mode. | F-01 | pass |
| <a id="tc-901"></a>TC-901 | With a real phone in a running session, unplug the USB cable and plug it in again. The session ends and a new one starts. | F-07 | pass |
| <a id="tc-902"></a>TC-902 | Run `aa-service run` against a real phone over USB, with a certificate the phone's Android Auto app does not trust, until it is stopped. | F-01, F-02, F-07, F-18 | pass |
| <a id="tc-903"></a>TC-903 | In the same run, confirm that the session does not authenticate, because the phone's Android Auto app does not trust the certificate used. Confirm that it still ends cleanly. | F-18 | pass |
| <a id="tc-904"></a>TC-904 | Run `aa-service run` against a real phone over USB, with a certificate the phone's Android Auto app trusts, until it is stopped. | F-05, F-07 | pass |
| <a id="tc-905"></a>TC-905 | Run `aa-service run`, built with the `gstreamer` feature, against a real phone over USB with a certificate it trusts. The Android Auto screen of the phone appears in the window. | F-08 | pass |
| <a id="tc-906"></a>TC-906 | In a run as in TC-905, drag the map and touch buttons in the window. The phone reacts. | F-09 | pass |
| <a id="tc-907"></a>TC-907 | Run `aa-service run`, built on a Raspberry Pi 4B with the `gstreamer` feature, against a real phone, with a touchscreen. The Android Auto screen appears, and touch and two-finger zoom react. | F-08, F-09 | pass |
| <a id="tc-908"></a>TC-908 | Run `aa-service run`, built with the `gstreamer` feature, against a real phone, and play music on the phone. The music is heard. | F-11 | pass |
| <a id="tc-909"></a>TC-909 | In such a run, play music and start navigation in Google Maps. The music gets quieter during the spoken prompts. | F-11 | pass |
| <a id="tc-910"></a>TC-910 | In such a run, ask the phone's assistant a question by voice. The answer fits the question. | F-12 | pass |
| <a id="tc-911"></a>TC-911 | On a Raspberry Pi 4B, run the application with a phone and `--gs-video "v4l2h264dec ! videoconvert ! xvimagesink"`. The picture is right, touch works and music is heard. | F-08, F-09, F-11 | pass |
| <a id="tc-912"></a>TC-912 | On a Raspberry Pi 4B, run `cargo test -p aa-adapter-gstreamer --features gstreamer --test decoder -- --ignored`. The hardware decoder gives out one picture without waiting for the next. | F-08, Q-02 | pass |
| <a id="tc-913"></a>TC-913 | In the run of [TC-911](#tc-911), play music and start navigation in Google Maps. The music gets quieter during the spoken directions. | F-11 | pass |
| <a id="tc-914"></a>TC-914 | With a real phone in a running session, send pings padded so that their frame is **512 bytes**, one USB packet. Each is answered before the next message is written. | F-02 | pass |
| <a id="tc-915"></a>TC-915 | With a real phone in a running session, the phone answers each ping, and answers the goodbye that pressing Enter sends. | F-07 | pass |
| <a id="tc-916"></a>TC-916 | With a real phone, a message that needs several frames states its plaintext length in the first frame. | F-03 | pass |
| <a id="tc-917"></a>TC-917 | With a real phone, offer video, touch and sensors without the audio outputs and microphone. Record whether the phone opens channels. | F-06 | pass |
| <a id="tc-918"></a>TC-918 | With a real phone, send the video entry without margins. Video arrives. | F-08 | pass |
| <a id="tc-919"></a>TC-919 | With a real phone, do not send video focus after the setup. Record whether video arrives. | F-08 | pass |
| <a id="tc-920"></a>TC-920 | With a real phone in a running session, kill the application and start it again. It reaches a new session without unplugging. | F-07 | pass |
| <a id="tc-921"></a>TC-921 | With a real phone, the phone asks for night mode and driving status. | F-10 | pass |
| <a id="tc-922"></a>TC-922 | With a real phone, each video message holds one picture. | F-08 | pass |
| <a id="tc-923"></a>TC-923 | Against the fake phone, click in the window of `xvimagesink`, `ximagesink` and `glimagesink`. The fake phone reports the touch. | F-09 | pass |
| <a id="tc-924"></a>TC-924 | Against the fake phone, close the default window while no video arrives. The application ends and says why. | F-08 | pass |
| <a id="tc-925"></a>TC-925 | With a real phone left in accessory mode by an earlier run, start the application. It reaches `Authenticated` without unplugging; record the time. | F-07 | pass |
| <a id="tc-926"></a>TC-926 | Against the fake phone, press the mapped keys in the window of `xvimagesink`, `ximagesink` and `glimagesink`. The fake phone reports each key and turn. | F-14 | pass |
| <a id="tc-927"></a>TC-927 | With a real phone, press `Home`, an arrow key, `]` and `Enter` in the window. The phone's screen changes. | F-14 | pass |
| <a id="tc-928"></a>TC-928 | Against the fake phone, hold a mapped key in the window for **1.5 s**. The fake phone reports one press and one release. | F-14 | pass |
| <a id="tc-929"></a>TC-929 | With a real phone, take the screen for the head unit while the video runs, then give it back. The phone stops and restarts its video. | F-08 | pass |
| <a id="tc-930"></a>TC-930 | With a real phone, offer speed, odometer, fuel, parking brake and gear, with the values of a parked vehicle. The session goes on; record which sensors the phone asks for. | F-15 | pass |
| <a id="tc-931"></a>TC-931 | With a real phone, let the application end a running session by itself. The phone projects again. | F-07 | pass |
| <a id="tc-932"></a>TC-932 | With a real phone playing music, press `Space`, `n`, `p` and `Esc` in the window. The music pauses and resumes, and `n`, `p` and `Esc` each have an effect. | F-14 | pass |
| <a id="tc-933"></a>TC-933 | With a real phone in a running session, close the window. The application ends and the phone leaves Android Auto. | F-07 | pass |
| <a id="tc-934"></a>TC-934 | With a paired phone and a Wi-Fi access point, a throwaway program offers the start-up exchange of DS-12 over Bluetooth and listens over TCP. The phone takes the network and connects. | F-13 | pass |
| <a id="tc-935"></a>TC-935 | With a paired phone and a Wi-Fi access point, start a wireless run of the application. The phone projects, and takes touch. | F-13 | pass |
| <a id="tc-936"></a>TC-936 | With a wireless session running, end the application and start it again, once with the phone locked and once unlocked. The phone projects again without pairing. | F-13 | pass |
| <a id="tc-937"></a>TC-937 | With a wireless session running, turn Bluetooth and Wi-Fi of the phone off, wait **20 s** and turn them on. The phone projects again. | F-13 | pass |
| <a id="tc-938"></a>TC-938 | With a wireless session running, end Android Auto on the phone. It stays disconnected. | F-13 | pass |
| <a id="tc-939"></a>TC-939 | With music playing over a wireless session, listen. The music plays without breaks. | F-13 | fail |
| <a id="tc-940"></a>TC-940 | With a phone that uses 5 GHz and the access point on 5 GHz, play music over a wireless session and listen. The music plays without breaks. | F-13 | pass |
| <a id="tc-941"></a>TC-941 | With a paired phone in a USB session, receive a phone call. The call screen comes up, both sides hear each other through the computer, and music comes back after the call. | F-16 | pass |
| <a id="tc-942"></a>TC-942 | With a paired phone in a wireless session on 5 GHz, place and end a call from the contacts in the window. Both sides hear each other through the computer, and music comes back after the call. | F-16 | pass |
| <a id="tc-943"></a>TC-943 | During a wireless session of a run that also names the phone's USB ID, plug the phone in. A USB session follows without a step on the phone, and shows video. | F-07, F-13 | pass |
| <a id="tc-944"></a>TC-944 | Then unplug it, with `--bt-phone` naming the phone. A wireless session follows without a step on the phone, and shows video. | F-07, F-13 | pass |
| <a id="tc-945"></a>TC-945 | Run the application with `--video-size 1280x720` against a phone over USB. A session starts, and the window shows the phone's screen at that size. | F-08 | pass |
| <a id="tc-946"></a>TC-946 | With a session over USB, press `m` in the window and speak a request. The assistant answers, and the application prints the start and the end of the voice session. | F-14, F-12 | pass |
| <a id="tc-947"></a>TC-947 | With music playing in a session over USB, type `lower`, `pause` and `stop`, each followed by `back`. The music gets quieter, pauses or stops. It goes on after `back`, except after `stop`. | F-11 | pass |
| <a id="tc-948"></a>TC-948 | With a phone over USB, the video focus after the setup is marked as not asked for. Record whether video arrives. | F-08 | pass |
| <a id="tc-949"></a>TC-949 | With music playing and a route started on a phone over USB, run the application. It prints the player, the track, that navigation started, the turn and the distances. | F-17 | pass |
| <a id="tc-950"></a>TC-950 | With a session over USB, let the phone ring. The application prints the incoming call, and that none is left when it ends. | F-17 | pass |
| <a id="tc-951"></a>TC-951 | With a phone over USB, run the application with `--screen 480x800`, then with `--screen 1280x480 --video-size 1280x720`. The phone's picture has each shape without black bars of its own. A click near the right and bottom edges acts where it is made. | F-08, F-09 | pass |
| <a id="tc-952"></a>TC-952 | With a phone over USB on x86_64, run the service and open its demo page. Video and touch work, music goes on after the page closes, and a reload shows the video again. `systemctl --user stop` ends the service. | F-19 | not run |
| <a id="tc-953"></a>TC-953 | The same on a Raspberry Pi 4B, with a moving map and two fingers. | F-19 | pass |
| <a id="tc-954"></a>TC-954 | With a phone over USB on x86_64, run the service image with `--media ffmpeg` and a window. Taps act where they are made, music plays cleanly, a voice request is answered, and music gets quieter during navigation prompts. | F-08, F-09, F-11, F-12 | pass |
| <a id="tc-955"></a>TC-955 | With a phone over USB and a window, tap the "Exit" icon among the phone's applications. The window shows its own screen and music goes on. The button shows the phone's picture again, and taps act. A second round does the same. | F-08, F-09 | pass |
| <a id="tc-956"></a>TC-956 | With a phone over USB, run the service and open its demo page. Tap the "Exit" icon among the phone's applications. The page shows its own screen and music goes on. Its button shows the phone's picture again. A second round does the same. | F-08, F-19 | pass |

TC-900 record. The developer ran the check on 2026-12-25 with the procedure in [USB setup](usb-setup.md):

| Item | Value |
|---|---|
| Phone | Samsung Galaxy A20 (SM-A205F/FS) |
| Android | 11 |
| Android Auto | 18.2.664664-release |
| Host | A Debian-based distribution, x86_64 |
| Developer report | The steps, including the udev rule and `probe`, gave the expected results (`probe` success is the line `accessory open:` with the new ID) |
| Result | `lsusb` after the command showed `18d1:2d00` (Android Open Accessory device, accessory); the phone showed the Android Auto icon |

TC-901 record. The developer ran `aa-example run --cert <file> --key <file> --device 04e8:6860` against the same phone as [TC-900](#tc-900). The certificate and key were obtained separately from the project and used with the developer's stated authorization. While the session was running, the developer unplugged the USB cable and plugged it back in:

| Item | Value |
|---|---|
| Observed | The link failed (`transport closed`). The automatic reset could not run because the device was already gone (`cannot reset the phone: ... transport closed`). Reconnection attempts reported `no USB device found` while the pause between them grew (**1 s**, **2 s**, **4 s**, **5 s**). Once the cable was back in, the application reconnected on its own and reached `VersionAgreed`, `Authenticated` and `ServicesAdvertised` again, without a restart. |
| Conclusion | F-07's reconnect-without-a-restart holds for a real, physical disconnection and reattachment, not only for the protocol-level failures covered elsewhere. |

TC-902 and TC-903 record. The developer ran `aa-example run --cert <file> --key <file> --device vvvv:pppp` against the same phone as [TC-900](#tc-900). The self-signed certificate and key were made for this run only:

| Item | Value |
|---|---|
| Observed | The phone entered accessory mode and stayed there. The application sent the version request over the USB bulk transport and the phone answered `VersionAgreed { major: 6, minor: 2 }`. No TLS handshake bytes came back from the phone. The session ended with `Closed(Timeout)`. The application reconnected three times on its own, with the pause between attempts growing (**0.5 s**, **1 s**, **2 s**, **4 s**). It stopped cleanly on `Closed(LocalShutdown)` when told to. |
| Phone screen | "Android Auto encountered an error (Communication error -7)" |
| Conclusion | Accessory mode, the USB bulk transport, version negotiation and the runner's reconnection (F-01, F-02, F-07) work with this phone. Authentication correctly does not complete, and the session still ends cleanly, when the phone's Android Auto app does not trust the certificate used (F-18). No certificate the phone trusts was available to also check F-05 in this run; see [issue #122](https://github.com/honghai25985/android-auto-sdk/issues/122). |

TC-904 record. The developer ran the same command as [TC-901](#tc-901), against the same phone, with no disconnection:

| Item | Value |
|---|---|
| Observed | `VersionAgreed { major: 6, minor: 2 }`, `Authenticated`, `ServicesAdvertised`. The link later failed on its own (`transport timed out`); the application reconnected after **500 ms** and reached `Authenticated` and `ServicesAdvertised` again, without a restart. |
| Phone screen | "Android Auto encountered an error (Communication error 2 - The phone and the car are running incompatible software)" |
| Conclusion | Authentication (F-05) succeeds with a real phone, given a certificate it trusts; the refusal in [TC-902](#tc-902) and [TC-903](#tc-903) (F-18) was specific to that other certificate, not to the TLS or authentication code. Service discovery completes, but the SDK offered no service at the time of this run: no video, audio or touch. This is why the phone's own screen still reports an error after this point. See [Run with a phone](running.md#run-with-a-phone). |

TC-905 record. The developer ran `aa-example run`, built with the `gstreamer` feature, against a real phone over USB. This was after the audio and microphone services and the video margins were added:

| Item | Value |
|---|---|
| Observed | `VersionAgreed { major: 6, minor: 2 }`, `Authenticated`, `ServicesAdvertised`, `ChannelOpened` for channels 1 to 7, `VideoStarted`, `VideoFocusRequested { native: false }`. The Android Auto screen appeared in the window |
| Sound | None was heard, as expected: the audio is dropped |
| Touch | In a later report of the developer, dragging Google Maps and touching buttons worked ([TC-906](#tc-906)). The input device was not recorded |
| Conclusion | The phone accepts the services and projects (F-08) and takes touch (F-09). Both changes were made together, so this run does not show which of them the phone needed. A later run showed that it needs the audio services and not the margins ([TC-917](#tc-917), [TC-918](#tc-918)) |

TC-907 record. The developer built and ran the application on a Raspberry Pi 4B running Debian 13 with the labwc compositor:

| Item | Value |
|---|---|
| Observed | The application showed the phone's screen, and the touchscreen worked. Pinching zoomed the map, but not around the point between the two fingers ([#43](https://github.com/honghai25985/android-auto-sdk/issues/43)) |
| Touch positions | The positions that `xvimagesink` received looked correct to the developer, but not smooth. In GStreamer 1.26.2, the event loop of `sys/xvimage/xvimagesink.c` reads input every **50 ms** ([#44](https://github.com/honghai25985/android-auto-sdk/issues/44)) |
| Video | Looked fairly smooth; not measured. It is decoded in software |
| Phone model, Android and Android Auto versions | Not recorded |

TC-908 record. The developer reported that music could be played. The tested build gave the audio no play time, so a sound that follows a pause could be lost.

That run did not use the present playback timing; see TC-909 and TC-910 for a later build. The computer, phone and sound device were not recorded.

TC-909 and TC-910 record. The developer reported these results from a later build:

| Item | Value |
|---|---|
| Navigation over music | The music dropped during the Maps prompts |
| Voice request | Questions to Gemini got the right answers |
| Not recorded | Whether the whole prompt was heard and the music came back afterwards, system sounds, and the computer, phone, sound device and microphone |

TC-911 record:

| Item | Value |
|---|---|
| Computer | Raspberry Pi 4B, Debian, labwc, GStreamer 1.26.2, a Samsung phone over USB |
| Developer report | Picture good, touch good, music good, smoothness possibly a little better than with software decoding |
| Navigation over music | The music got quieter during the spoken directions, as expected |
| Voice request | Not tried: the board has no microphone. The developer chose to finish M5 without it |
| Pinch zoom and taps | Pinch zoom was good. A menu that was touched and released at once opened right away |
| Printed at start | `v4l2h264dec0: 1 initial frames were not dequeued: bug in decoder`; the session went on |
| Decoder alone | In a separate measurement without a phone, `v4l2h264dec` gave out each of three pictures before the next was pushed |
| Processor use | Measured without a phone, against the fake phone at 800 by 480 with a still picture. Use was 30 percent of one core with the default pipeline, 17 percent with `v4l2h264dec` |

SDL2 window record, 2026-12-29, one phone over USB:

- On x86_64, the picture appeared and touch worked (as in [TC-905](#tc-905) and [TC-906](#tc-906)).
- On a Raspberry Pi 4B with `--gs-video v4l2h264dec`, the video was shown and touch worked.

Two fingers, keys, music, resizing and closing the window were then reported to work too. The report does not say on which of the two computers.

TC-912 record: the test passed on a Raspberry Pi 4B with GStreamer 1.26.2, and again on 2026-12-29 after it moved to `tests/decoder.rs`.

TC-914 record. The developer's phone on protocol `6.2`, on a Debian-based x86_64 distribution. A temporary change padded every second ping:

| Item | Value |
|---|---|
| Without a zero-length packet | No answer to a padded ping arrived until the next ping was written, about **1.5 s** later |
| With a zero-length packet | Padded pings were answered in a median of **3 ms**, small ones in **2 ms** |

TC-915 to TC-922 record. The developer's Samsung phone (USB ID `04e8:6860`, protocol `6.2`) on a Debian-based x86_64 distribution, on 2026-12-26. The phone model and the Android and Android Auto versions were not recorded. Temporary changes traced message IDs and lengths, never contents, and made the variations:

| Test case | Observed |
|---|---|
| TC-915 | In **90 s**, 56 pings were sent and 56 answered. The goodbye was answered |
| TC-916 | In each multi-frame video message, the stated total length equalled the plaintext length, not the encrypted length |
| TC-917 | The phone took the service list, opened no channel, and the session timed out. Twice, with normal runs in between that worked |
| TC-918 | Video arrived as with margins |
| TC-919 | The phone opened all channels and sent no video. Twice, with normal runs in between that worked |
| TC-920 | The new run met leftover encrypted frames, reset the phone and reached `VideoStarted` |
| TC-921 | The phone asked for sensor types `10` (night mode) and `13` (driving status) |
| TC-922 | Each of 72 video messages held one coded slice |

No acknowledgement was sent for video, and video kept arriving for **90 s**. The phone stayed in accessory mode for at least **5 minutes** after the application ended.

Video also started with these options, and no sound was checked:

- `--video "avdec_h264 ! videoconvert ! glimagesink"`
- `--audio-out "audioconvert ! pulsesink"`
- `--audio-in "pulsesrc"`

TC-923 and TC-924 record. A Debian-based x86_64 distribution on X11 with GStreamer 1.24.2, the fake phone with its checkerboard picture, and synthetic mouse events:

| Item | Value |
|---|---|
| Mouse | All three sinks reported the click at the clicked position |
| Closed window, no video | `xvimagesink` and `ximagesink` ended the application with `Output window was closed`. `glimagesink` did not notice |
| Video again | The default sink kept the same window when the video started again |

TC-925 record. The same phone and computer as [TC-915](#tc-915), starting the application repeatedly, the phone staying in accessory mode in between:

| Item | Value |
|---|---|
| Without a reset at the start | **9 s** to `Authenticated` in two starts: **5 s** of silence, then a reset that was reported as failed. A third start met leftover frames and took **3.4 s** |
| With a reset at the start and input dropped | **2.3 to 4.2 s** in six of six starts, with no error printed |
| Phone leaving the bus after a reset | In earlier tries, a link opened at once after the reset was lost **0.3 to 0.45 s** after the start |

TC-934 record. The developer's Samsung phone (Bluetooth name ends in `A20`) on an x86_64 Linux computer, on 2026-12-28. A USB adapter served as access point and Bluetooth.

The program was a throwaway script, not the SDK. The Bluetooth link required authentication.

| Item | Value |
|---|---|
| Exchange | The phone opened the channel after pairing, answered the version request, asked for the network after the start request and answered with status `0` |
| Access point on 5 GHz, channel 36 | The phone did not join, with access point type `0` or `1`, and closed the Bluetooth link about **36 s** after each exchange |
| Access point on 2.4 GHz, channel 6 | With type `1`, the phone joined and connected over TCP **17 s** after the exchange. No session ran |
| Not seen | A connection status message |

TC-935 to TC-939 record. The developer ran `aa-example run` with `--phone`, on 2026-12-28. It was built with the `gstreamer` and `wireless` features from commit `639071a`. The results are the developer's report; the application's output was not kept.

The setup was:

- the computer, adapter and phone of the [TC-934](#tc-934) record
- the access point on 2.4 GHz, channel 6, set up as in [Wireless setup](wireless-setup.md)
- NetworkManager 1.46.0 and BlueZ 5.72
- a desktop with PipeWire
- the computer's own Wi-Fi for the internet

| Item | Value |
|---|---|
| Start | Android Auto started when the phone was paired. An earlier try, in which the phone said it was connecting, showed nothing; why is not known |
| Sound | Sometimes broke up. **150** pings to the phone, none lost: average **236 ms**, maximum **1314 ms**, **39** over 300 ms. Later, without a session, **100** pings averaged **8 ms** with Bluetooth connected and **7 ms** without, maximum **88 ms** |
| Internet | The phone reported that the network had no internet, and used mobile data |
| Bluetooth during a session | **100** pings with Bluetooth connected: average **157 ms**, maximum **800 ms**, **49** over 100 ms. Next, the phone's Bluetooth was disconnected from the computer, with the session running and the same data rate: average **8 ms**, maximum **94 ms**, none over 100 ms. Connecting Bluetooth again ended the session and a new one followed. During that measurement the average was **256 ms**, maximum **2314 ms**, **60** over 100 ms. One trial |

TC-941 and TC-942 record. A Samsung S26 Ultra and the computer of the [TC-934](#tc-934) record, a desktop with PipeWire, on 2026-12-28. `aa-example run` was built from commit `6341234`.

No code of the SDK carries the call. The Android and Android Auto versions were not recorded. The results are the developer's report and the computer's audio connections during the calls.

| Item | Value |
|---|---|
| Routing | Over USB and Wi-Fi, the caller was played on the computer's speakers and the computer's microphone went to the phone |
| Sound | Both sides clear. Quiet on the computer; during the USB call its speaker volume was at **39%** |
| Call screen | Came up by itself for an incoming call. For a call dialled on the phone, only after a click on its icon (seen once) |
| Call on 2.4 GHz | In one run the session ended with `Closed(Timeout)` when a call was made, then started again. Not seen on 5 GHz (one call) |

TC-943 and TC-944 record. A Samsung S26 Ultra and the computer and adapter of the [TC-934](#tc-934) record, on 2026-12-28. The developer used `aa-example run` with `--wireless`, `--phone` and `--device`.

The Android and Android Auto versions were not recorded. The results are the developer's report and the printed lines.

| Item | Value |
|---|---|
| Plug in | `taking the phone over USB`, `Closed(LocalShutdown)`, then a session with `VideoStarted`. Passed with commit `8f88202` |
| Unplug, first try | With commit `8f88202`: `taking the phone over Wi-Fi`, then no Bluetooth link from the phone for about 5 minutes. A session started within **7 s** of disconnecting the phone's Bluetooth by hand |
| Unplug, with the workaround | `a phone opened the Bluetooth link`, one `cannot connect: the phone has not connected`, then a session with `VideoStarted`. Built from `8f88202` with the workaround before it was committed |

TC-945 record, with a second run at `1920x1080`. A Samsung S26 Ultra over USB and an x86_64 Linux computer, on 2026-12-28. `aa-example run` was built from commit `79298b6`, with the software decoder and the default sink.

The Android and Android Auto versions were not recorded. The picture was judged by the developer.

| Item | 1280x720 | 1920x1080 |
|---|---|---|
| Window measured | 1280x720 | 1920x1048; the size of the video itself was not measured, so this run passes no test case |
| Picture | Good | A bit blurred, with slight artifacts. The developer suspects the scaling into the smaller window; not checked. The interface looked fine |
| Session | Video and media audio started | Video and media audio started; the session ran until the run was ended |
| Processor | Not measured | About **17%** of one core, one reading after 30 s |

TC-940 record. A Samsung S26 Ultra and the computer and adapter of the [TC-934](#tc-934) record, on 2026-12-28. The access point was on 5 GHz, channel 36, and Bluetooth was on the same USB adapter. `aa-example run` ran without `--phone`, built with the `gstreamer` and `wireless` features from commit `79eec61`.

| Item | Value |
|---|---|
| Session | Protocol `6.2`. The phone opened the Bluetooth link, took the network, authenticated and started video and music. No link was lost |
| Sound | The developer reported no breaks |
| Delay | **100** pings during the session: average **2 ms**, maximum **5 ms** |

TC-939 record with the second phone. The same run setup as [TC-940](#tc-940), then the access point moved to 2.4 GHz, channel 6, with the application left running:

| Item | Value |
|---|---|
| Reconnection | The session ended with `Closed(Timeout)` and a new one started by itself, with music |
| Sound | The developer reported a few breaks, fewer than with the first phone |
| Delay | **150** pings during the session: average **39 ms**, maximum **232 ms**, **14** over 100 ms, none over 300 ms |

TC-932 and TC-933 record. The developer ran `aa-example run`, built with the `gstreamer` feature from commit `cda3eb5` with the default video and audio pipelines. The run was on 2026-12-28 on an x86_64 Linux computer with GStreamer 1.24.2, against a Samsung phone (USB ID `04e8:6860`, protocol `6.2`).

The phone model and the Android and Android Auto versions were not recorded. The results are the developer's report and the application's output.

| Item | Value |
|---|---|
| Keys | `Space` paused and resumed the music. The developer reported that `n` (next), `p` (previous) and `Esc` (back) each had an effect |
| Window | The application ended and the phone left Android Auto. It printed `Closed(LocalShutdown)` and `error: the video output ended: Output window was closed` |
| Repeated in the same run | Video and touch ([TC-905](#tc-905), [TC-906](#tc-906)). Music and navigation prompts, after which the music came back ([TC-908](#tc-908), [TC-909](#tc-909)). A voice request ([TC-910](#tc-910)). Unplugging and plugging in the cable ([TC-901](#tc-901)) |
| Lost links | The developer unplugged the cable twice. The application printed `link lost: transport closed` once and `link lost: transport I/O error: hardware fault or protocol violation` once. It reached a new session after each |
| Unhandled | Message ID `17` on channel `0`, 2 bytes, twice, near the voice request. The session went on |

TC-931 record. The same phone and computer as [TC-915](#tc-915), with the application changed to end the session **12 s** after it started:

| Item | Value |
|---|---|
| Next session | Started without an error in two runs; video again **5.0 s** and **8.2 s** after the session ended |
| After the last run | `lsusb` still listed the phone in accessory mode **17 minutes** later |

TC-930 record. The same phone and computer as [TC-915](#tc-915), with the application changed to offer the five sensors and to print each request:

| Item | Value |
|---|---|
| Asked for | Driving status, night mode, speed, gear and parking brake |
| Not asked for | Odometer and fuel |
| Session | Went on for **25 s** with video, until it was stopped |

TC-929 record. The same phone and computer as [TC-915](#tc-915). The application was changed to take the screen **12 s** into a session and give it back **10 s** later:

| Item | Value |
|---|---|
| Screen taken | The phone stopped the video **1.6 s** later and sent none while the head unit had the screen |
| Screen given back | The phone started the video again within **0.1 s** |
| Screen taken before the video setup | The phone started no video until the screen was given to it **15 s** into the session, and then at once |

TC-928 record. On an X11 desktop with a repeat delay of **500 ms** and **33** repeats a second, a key was held for **1.5 s**. It reached the fake phone as **38** presses before releases were held back.

TC-927 record. The same phone and computer as [TC-915](#tc-915). The keys were pressed **4 s** apart, and the video messages of the phone were counted in the **2 s** after each:

| Key | Video messages |
|---|---|
| `Home`, first | 6 |
| Right, first | 13 |
| Right, second | 0 |
| `]`, twice | 2 and 1 |
| `Enter` | **19** |
| `Esc` | 1 |
| `Home`, last | **16** |

In the second before each key from the second right on, no video message arrived. Play or pause was pressed twice in another run; the phone started no audio.

### First run with services

The developer ran `aa-example run` with the `gstreamer` feature against the same phone as [TC-900](#tc-900), with a certificate the phone trusts. The application offered video, touch and sensors, but no audio and no video margins.

| Item | Value |
|---|---|
| Observed | `VersionAgreed { major: 6, minor: 2 }`, `Authenticated`, `ServicesAdvertised`, then `Closed(Timeout)`. No channel was opened and no video arrived |
| Phone screen | Not recorded |
| Conclusion | The phone went silent after service discovery. Why is not known. The missing audio services and video margins are the suspected causes. [TC-905](#tc-905) followed once they were added. A later run showed that one phone needs the audio services and not the margins ([TC-917](#tc-917), [TC-918](#tc-918)) |

TC-946 record. A Samsung phone with USB ID `04e8:6860` and an x86_64 Linux computer, on 2026-12-28, `aa-example run` built from commit `a08e273`:

| Item | Value |
|---|---|
| Developer report | All worked |
| Printed | Two voice sessions, each with `VoiceSession { active: true }`, the microphone opened and speech played. Each ended with `VoiceSession { active: false }` twice |
| Media | Stopped for each voice session and started again after it |

TC-947 record. A Samsung phone with USB ID `04e8:6860` and an x86_64 Linux computer, on 2026-12-28, `aa-example run` built from commit `4de4e07`:

| Word | Developer report |
|---|---|
| `lower`, then `back` | Worked, and `back` resumed |
| `pause`, then `back` | Worked, and `back` resumed |
| `stop`, then `back` | The music stayed stopped |

TC-948 record. A Samsung phone with USB ID `04e8:6860` and an x86_64 Linux computer, on 2026-12-28. `aa-example run` ran with the focus after the setup marked as not asked for. It printed `VideoStarted { channel: 2 }`, then the media audio started.

TC-949 record. A Samsung phone with USB ID `04e8:6860` and an x86_64 Linux computer, on 2026-12-29. The run used an uncommitted earlier build of this change, before the later limit and text-trimming edits. The application printed the player's state, tracks with the sizes of their covers, `navigation: started`, turns and distances.

Before that, on the same day, a trial build offered a navigation descriptor of kind `1` without picture sizes. With it, the phone dropped the session repeatedly and showed its error 2. With kind `2` it did not.

TC-950 record. A Samsung phone with USB ID `04e8:6860` and an x86_64 Linux computer, on 2026-12-29. The runs used uncommitted and committed builds of the phone status service. The application printed the incoming call with a name and a number, then that none was left.

The developer also tried trial words that sent button messages `5` (enter) and `6` (back) to the phone. They were tried with and without the number and name of the call. The developer reported that neither worked.

TC-951 trial of the video. A Samsung phone with USB ID `04e8:6860` and an x86_64 Linux computer, on 2026-12-29. The build was an uncommitted build of this change. Its `--video` description saved the decoded pictures without cropping them.

The brightness of the last saved picture was measured; no window was watched and nothing was touched.

| `--screen` | Video received | Lit columns | Lit rows | Content that the margins leave |
|---|---|---|---|---|
| `480x800` | 720x1280 | 9 to 710 | 49 to 1229 | rows 40 to 1239 |
| `1280x480` | 800x480 | 10 to 790 | 98 to 381 | rows 90 to 389 |

TC-951 record. The same phone and computer, on 2026-12-29. The developer watched `aa-example run`, built from the uncommitted change, and clicked with a mouse.

With `--screen 480x800` the picture looked right and clicks near the edges worked. The window also showed a black bar on the left and on the right, which did not react. The monitor is 1080 pixels high, and the window of 720x1200 did not fit.

With `--screen 1280x480` at the default size, icons on the phone's task bar overlapped. With `--resolution 1280x720` added, they did not, and clicks near the edges worked.

TC-953 record. A Samsung phone with USB ID `04e8:6860` over USB and a Raspberry Pi 4B with Debian 13 and Chromium 156, on 2026-12-29. `aa-example` was built with `gstreamer` from commit `8246b2e`.

The developer used the demo page, and all of these passed:

- picture, taps, scrolling and two-finger zoom
- a moving map
- hiding and showing the video
- reloading
- music after closing the browser
- leaving and returning to Android Auto on the phone

The service was then run from the unit [`android-auto.service`](../setup/android-auto.service) with the paths of the checkout. A session with music was up. `systemctl --user stop` closed it with a goodbye, and the program ended with exit status `0`.

Firefox trial. The same phone and Raspberry Pi 4B, on 2026-12-29. `aa-example` was built from commit `c5e616c`, with the demo page in Firefox ESR 153.

The developer reported that it works; the video showed in the page. No list of steps was checked.

TC-954 record. A Samsung phone with USB ID `04e8:6860` over USB and an x86_64 Linux computer with PipeWire, on 2026-12-31. The service image was built from commit `bee4d13`.

The developer confirmed all steps of the test. The log showed music and speech streams, and the microphone opening and closing with each voice session.

The same run lost the link several times. Once the phone did not answer for about **36 minutes** while the application retried, and then a session started again. The cause is not known ([issue #143](https://github.com/honghai25985/android-auto-sdk/issues/143)).

TC-955 record. A Samsung phone with USB ID `04e8:6860` over USB and a Raspberry Pi 4B, on 2026-12-31. The service image was an uncommitted build of this change, with trial head unit names.

The developer reported that all steps work.

TC-956 record. The same phone and computer, on 2026-12-31. The same image ran with `--media ffmpeg` and `--ws-port`, and Chromium showed the demo page. The developer reported that it works.

## Milestone status

A milestone is listed here after each of its requirements meets all of these conditions:

- It has a design.
- It has either code with a test or recorded evidence.
- No manual test case is open or failed.
- No evidence has failed.

Finished milestones: M1, M2, M3, M4, M5

Partly verified: I-05, P-01, Q-04, F-13

## Related documents

- [Process](process.md): automated gates, release checks and process evidence.
- [Requirements](requirements.md)
- [Architecture](architecture.md)
- [USB setup](usb-setup.md)
