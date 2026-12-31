# Arguments of the service application

This reference lists the command line of `aa-service`, the service application. The arguments are the same for the [Docker image](docker.md) and for a [native build](native-build.md). It is for developers and testers who run the application.

The application acts as the head unit, the car device that shows what the phone projects. It connects to the phone over USB (Universal Serial Bus), TCP (Transmission Control Protocol) or Wi-Fi.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Pass the arguments](#pass-the-arguments)
- [Commands](#commands)
- [Choose the link](#choose-the-link)
- [Options](#options)
- [Combine arguments](#combine-arguments)
- [Related documents](#related-documents)

## Prerequisites

None.

## Assumptions

None.

## Pass the arguments

The arguments follow the program. What comes before them depends on how you run it.

| How you run it | Command starts with | File paths are |
|---|---|---|
| [Docker image](docker.md#start-a-container) | `docker run <Docker options> aa-service` | Paths in the container, such as `/data/cert.pem` |
| [Native build](native-build.md#run-the-application) | `cargo run -p aa-service --` | Paths on the host |

## Commands

`aa-service` has two commands:

| Command | What it does |
|---|---|
| `probe --usb-device vvvv:pppp` | Switches the phone to accessory mode and opens it |
| `run` | Holds projection sessions until you press Enter or stop it with a signal |

Accessory mode is the USB mode for devices such as head units. [USB setup](usb-setup.md#switch-the-phone-to-accessory-mode) shows how to run `probe`.

`vvvv:pppp` is the [USB ID](usb-setup.md#find-the-usb-id-of-the-phone) of the phone.

`run` takes these arguments in this order:

1. `--cert <file>`: the certificate chain of the head unit, in PEM (Privacy-Enhanced Mail) text format.
2. `--key <file>`: its private key, in PEM format.
3. At most one [link](#choose-the-link). It can be left out.
4. [Options](#options), in any order.

## Choose the link

The link decides where the application finds the phone.

| Link arguments | The application takes |
|---|---|
| None | [Whichever phone is on USB](docker.md#run-with-any-phone) (auto-detection) |
| `--usb-device vvvv:pppp` | The named phone on USB |
| `--tcp-connect <ip>:<port>` | The phone or the fake phone that listens on that address |
| `--wifi-listen <ip>:<port>` | A phone over Wi-Fi, and none on USB |
| `--wifi-listen <ip>:<port>` with the option `--usb-device vvvv:pppp` | A phone over Wi-Fi, or the named phone on USB |

The application tells the phone the `--wifi-listen` address. It must therefore be a real address, not `0.0.0.0`, and the port must not be `0`. A wireless run takes a USB phone only if you name it.

## Options

| Option | Meaning | Without it |
|---|---|---|
| `--wifi-ssid <name>` | Name of the network, 1 to 32 bytes | Required with `--wifi-listen` |
| `--wifi-password-file <file>` | File with the password, 8 to 63 bytes | Required with `--wifi-listen` |
| `--wifi-bssid <address>` | Hardware address of the access point | Required with `--wifi-listen` |
| `--bt-phone <address>` | Paired phone to call over Bluetooth | The application waits for the phone |
| `--usb-device vvvv:pppp` | Phone that a wireless run also takes over USB | No phone on USB |
| `--ws-port <port>` | Port on `127.0.0.1` of the [UI service](ui-service.md), which replaces the window | A window |
| `--ws-token-file <file>` | Where the service writes its token, readable by your user only | Required with `--ws-port` |
| `--video-size <size>` | Size of the video: `800x480`, `1280x720`, `1920x1080`, or the portrait sizes `720x1280` and `1080x1920` | `800x480`; `720x1280` for a portrait `--screen` |
| `--screen <width>x<height>` | Size of your screen, whose shape the phone draws in, see [Fit the screen](docker.md#fit-the-screen) | The shape of the video |
| `--media <name>` | Media framework: `gstreamer` or `ffmpeg`, see [Choose the media framework](docker.md#choose-the-media-framework) | `gstreamer`, or `ffmpeg` in a build without `gstreamer` |
| `--gs-video <pipeline>` | [Video decoder](docker.md#replace-the-decoder-the-speakers-or-the-microphone) | Software decoder |
| `--gs-audio-out <pipeline>` | Where sound is played | `autoaudiosink` |
| `--gs-audio-in <pipeline>` | What records the microphone | `autoaudiosrc` |

[Wireless setup](wireless-setup.md) shows where the Wi-Fi values come from.

## Combine arguments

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

The Docker image has every argument. A [native build](native-build.md#cargo-features) without a feature refuses some of them.

## Related documents

- [Running the service application with Docker](docker.md)
- [Native build](native-build.md)
- [USB setup](usb-setup.md)
- [Wireless setup](wireless-setup.md)
- [UI service](ui-service.md)
