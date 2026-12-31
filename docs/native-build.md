# Native build

This guide builds the SDK and its service application on the host, without Docker. It is for developers who work on the code or prepare a board.

> [!TIP]
> To run the application from its Docker image, see [Running the service application with Docker](docker.md).

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Install on the host](#install-on-the-host)
- [Build the programs](#build-the-programs)
- [Run the application](#run-the-application)
- [Cargo features](#cargo-features)
- [Use the Raspberry Pi hardware decoder](#use-the-raspberry-pi-hardware-decoder)
- [What a computer or board needs](#what-a-computer-or-board-needs)
- [Software to run over Wi-Fi](#software-to-run-over-wi-fi)
- [Known issues](#known-issues)
- [Related documents](#related-documents)

## Prerequisites

- An account that can use `sudo`, and network access.
- To run all quality gates: an x86_64 computer.
- To run the application:
  - for a real phone, a certificate and private key, and [access to it over USB](usb-setup.md) or [the Wi-Fi setup](wireless-setup.md);
  - a graphical session, X11 or Wayland;
  - for sound and voice requests, a sound device and a microphone.
- For the fake phone: the `openssl` command.

## Assumptions

- The computer runs a Linux system that has the Debian 13 package names and `apt`.
- No prior knowledge of the Rust language is needed.

## Install on the host

1. Install the system packages:
   - Git;
   - the host compiler;
   - the ARM64 cross compiler, which builds ARM64 programs on the x86_64 host;
   - GStreamer, the media framework that decodes video and plays sound;
   - SDL2, the library of the video window;
   - FFmpeg and libclang, for the `ffmpeg` feature;
   - [rustup](https://rustup.rs), the Rust toolchain manager.

   On a board, or any host that is not x86_64, leave out `gcc-aarch64-linux-gnu` and `libc6-dev-arm64-cross`.

   ```bash
   sudo apt update
   sudo apt install git build-essential gcc-aarch64-linux-gnu libc6-dev-arm64-cross rustup
   sudo apt install pkg-config libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
     gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-alsa libsdl2-dev
   sudo apt install libclang-dev libavcodec-dev libavformat-dev libavutil-dev libavdevice-dev
   ```

   The first `apt install` line is for the source code and the Rust build:

   | Package | Used for |
   |---|---|
   | `git` | Gets the source code |
   | `build-essential` | The C compiler, linker and `make` of the host |
   | `gcc-aarch64-linux-gnu` | The ARM64 cross compiler |
   | `libc6-dev-arm64-cross` | The ARM64 C library files that the cross compiler builds against |
   | `rustup` | Installs and selects the Rust toolchain |

   The second `apt install` line is for GStreamer and SDL2:

   | Package | Used for |
   |---|---|
   | `pkg-config` | Finds the C libraries during the build |
   | `libgstreamer1.0-dev` | GStreamer core development files, for the build |
   | `libgstreamer-plugins-base1.0-dev` | Development files of the base libraries, such as video and audio, for the build |
   | `gstreamer1.0-plugins-base` | Takes data from the application and back (`appsrc`, `appsink`), and converts video and sound |
   | `gstreamer1.0-plugins-good` | Default speaker and microphone (`autoaudiosink`, `autoaudiosrc`), and PulseAudio |
   | `gstreamer1.0-plugins-bad` | Reads the H.264 video stream (`h264parse`) |
   | `gstreamer1.0-libav` | Decodes the video in software (`avdec_h264`) |
   | `gstreamer1.0-alsa` | Sound devices through ALSA (Advanced Linux Sound Architecture) |
   | `libsdl2-dev` | SDL2 and its development files: the video window, touch and keys |

   The third `apt install` line is for the `ffmpeg` feature, which the quality gates build. It needs FFmpeg **7**:

   | Package | Used for |
   |---|---|
   | `libclang-dev` | Makes the Rust bindings of FFmpeg during the build |
   | `libavcodec-dev`, `libavformat-dev`, `libavutil-dev`, `libavdevice-dev` | FFmpeg development files: decoding and sound devices |

2. Clone the repository and enter it. Run the next commands in this directory.

   ```bash
   git clone https://github.com/honghai25985/android-auto-sdk.git
   cd android-auto-sdk
   ```

3. Install the pinned toolchain. `rust-toolchain.toml` selects Rust **1.94** with `clippy`, `rustfmt` and the ARM64 target, and the first `cargo` command downloads them.

   ```bash
   cargo --version
   ```

   The command prints a **1.94** version.

4. Install [cargo-deny](https://github.com/EmbarkStudios/cargo-deny), which checks dependency licenses. It needs a newer Rust than **1.94**, so it is built with a nightly toolchain.

   ```bash
   rustup toolchain install nightly --profile minimal
   cargo +nightly install --locked cargo-deny@0.22.3
   export PATH="$HOME/.cargo/bin:$PATH"
   cargo deny --version
   ```

   The last command prints the `cargo-deny` version. The `export` line lasts for one terminal: add it to `~/.profile` to keep it.

5. Check the setup with all quality gates:

   ```bash
   sh scripts/ci.sh
   ```

   The command ends with exit status `0`. On failure, fix the first reported error and run it again.

## Build the programs

In the repository root, build every program and library:

```bash
cargo build --workspace
```

The last line names the duration, such as ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 42.17s``. The programs are at `target/debug/aa-service` and `target/debug/aa-fake-phone`.

## Run the application

The application takes the same [arguments](arguments.md) as in the container. Start it with `cargo run -p aa-service --`, and give paths on the host:

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --usb-device vvvv:pppp
```

For a run without a phone, make the certificate as in [Run against the fake phone](docker.md#run-against-the-fake-phone). Start the fake phone in one terminal:

```bash
cargo run -p aa-fake-phone \
    -- \
        --accept /tmp/aa-try/cert.pem \
        --listen 127.0.0.1:5277 \
        --video crates/aa-fake-phone/data/checkers.h264
```

Then run the application in a second terminal of your graphical session, with `--tcp-connect 127.0.0.1:5277` as the link. A window shows a checkerboard.

For a wireless run, add `--features wireless` before `--`. [`android-auto.service`](../setup/android-auto.service) is a template of a systemd user unit for a native build.

## Cargo features

| Feature | Default | Without it, the application refuses |
|---|---|---|
| `gstreamer` | On | `--media gstreamer` and the `--gs-` options |
| `ffmpeg` | Off | `--media ffmpeg` |
| `wireless` | Off | `--wifi-listen` |

Without both `gstreamer` and `ffmpeg`, the application also refuses `--ws-port` and `--ws-token-file`.

The `ffmpeg` feature needs FFmpeg **7**, libclang and SDL2, see [Install on the host](#install-on-the-host). Add the feature to the build:

```bash
cargo build -p aa-service --features ffmpeg
```

Without the GStreamer and SDL2 development packages, add `--no-default-features` to every `cargo` command. The application then has no window or sound, and the phone is offered nothing to show or play. Leave out `--video` for the fake phone.

## Use the Raspberry Pi hardware decoder

On a Raspberry Pi 4B, add this argument to decode in hardware:

```bash
--gs-video "v4l2h264dec"
```

The decoder needs its GStreamer plugin. See [Replace the decoder, the speakers or the microphone](docker.md#replace-the-decoder-the-speakers-or-the-microphone).

## What a computer or board needs

The SDK is for PCs and embedded boards that run Linux. The Raspberry Pi 4B is the reference board, not a limit. A part that you do not use adds no dependency. The package names in this guide are those of Debian 13; other systems can name them differently.

Every build needs Rust **1.94** and a C compiler, which the TLS (Transport Layer Security) library `ring` uses.

BlueZ is the Linux Bluetooth service. D-Bus is the message system that programs use to talk to it. X11 and Wayland are the two common display systems of Linux.

| Part | Cargo feature | Needed to build | Needed to run |
|---|---|---|---|
| Session over TCP (Transmission Control Protocol) | None | Nothing more | Linux and its C library |
| USB | None | Nothing more; no `libusb` | The right to open the phone's USB device, see [USB setup](usb-setup.md) |
| Window, video, sound, microphone, touch and keys | `gstreamer` | `pkg-config`, and the development files of GStreamer **1.22** or later and of SDL2 | See the list below the table |
| The same with `--media ffmpeg` | `ffmpeg` | `pkg-config`, libclang, and the development files of FFmpeg **7** and of SDL2 | FFmpeg **7** and SDL2; a PulseAudio server for the UI service |
| Wi-Fi | `wireless` | Nothing more | BlueZ on the system D-Bus, a Bluetooth adapter and a Wi-Fi network for the phone |
| Hands-free calls | None | Nothing | BlueZ, a Bluetooth adapter, a hands-free service, a paired phone, speakers and a microphone |

The window, video, sound, microphone, touch and keys need these to run:

- GStreamer **1.22** or later with the plugins in [Install on the host](#install-on-the-host);
- SDL2;
- a graphical session;
- a sound device for sound;
- a microphone for voice requests.

- **Window.** SDL2 opens it on X11 or Wayland.
- **Wi-Fi network.** The SDK creates none. [Wireless setup](wireless-setup.md) uses NetworkManager, which is one way to make it.
- **Calls.** PipeWire is one program that provides the hands-free service.

## Software to run over Wi-Fi

Install these on the computer that runs the service application, beside the packages of [Install on the host](#install-on-the-host). A run over USB needs only `usbutils`, to find the phone's ID, and, for hands-free calls, `bluez` and the PipeWire packages.

```bash
sudo apt install network-manager dnsmasq-base wpasupplicant bluez \
  pipewire pipewire-pulse wireplumber libspa-0.2-bluetooth usbutils iproute2
```

| Package | Used for |
|---|---|
| `network-manager` | The access point (`nmcli`) |
| `dnsmasq-base` | Gives the phone its address on the access point |
| `wpasupplicant` | Protects the access point with a password |
| `bluez` | Bluetooth (`bluetoothctl`) |
| `pipewire`, `pipewire-pulse`, `wireplumber` | Sound, and the service that carries Bluetooth audio |
| `libspa-0.2-bluetooth` | The Bluetooth part of PipeWire, including hands-free calls |
| `usbutils` | Lists USB devices and their IDs (`lsusb`) |
| `iproute2` | Shows which ports are in use (`ss`) |

Then follow [Wireless setup](wireless-setup.md).

## Known issues

- On Raspberry Pi OS, a build with the `ffmpeg` feature fails to compile, because of the FFmpeg of that system. Use the [Docker image](docker.md) there. See [issue #140](https://github.com/honghai25985/android-auto-sdk/issues/140).
- Not verified: running without X11, Wi-Fi and calls on an embedded board, and installing the [wireless software](#software-to-run-over-wi-fi) on a fresh system. See [issue #130](https://github.com/honghai25985/android-auto-sdk/issues/130).

## Related documents

- [Running the service application with Docker](docker.md)
- [Arguments of the service application](arguments.md)
- [USB setup](usb-setup.md)
- [Wireless setup](wireless-setup.md)
- [Verification](verification.md)
