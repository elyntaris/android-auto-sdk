# Development setup

This guide prepares a computer to build and test the Android Auto Receiver SDK. It is for developers. Use the Docker image, or install the tools on the host. It also lists what a computer or embedded board needs to run the service application.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Use the Docker image](#use-the-docker-image)
- [Run the service in a container](#run-the-service-in-a-container)
- [Install on the host](#install-on-the-host)
- [What a computer or board needs](#what-a-computer-or-board-needs)
- [Software to run over Wi-Fi](#software-to-run-over-wi-fi)
- [Related documents](#related-documents)

## Prerequisites

- To build and test as this guide does: an x86_64 computer with network access. To build and run the application on another computer or board, see [What a computer or board needs](#what-a-computer-or-board-needs).
- For the image: [Docker](https://docs.docker.com/engine/install/), an account that may run `docker`, and Git.
- For a host installation: **Ubuntu 26.04** and an account that can use `sudo`.

## Assumptions

- The host installation is for Ubuntu 26.04.
- The development image is based on Debian 13. It needs Docker on a Linux computer.
- To show a window from the service image, the host needs an X11 desktop.
- Not verified: installing the [wireless software](#software-to-run-over-wi-fi) on Ubuntu 26.04, and opening the video window there. See [issue #130](https://github.com/honghai25985/android-auto-sdk/issues/130).

## Use the Docker image

The image, based on Debian 13, holds the tools. The source code stays on your computer and is mounted into the container.

1. Clone the repository and enter it. Run the next commands in this directory.

   ```bash
   git clone https://github.com/honghai25985/android-auto-sdk.git
   cd android-auto-sdk
   ```

2. Build the image. The first build downloads the toolchain and compiles `cargo-deny`, so it takes several minutes.

   ```bash
   docker build \
       -f setup/Dockerfile \
       -t aa-sdk-dev \
       .
   ```

3. Run all quality gates (automated checks that must all pass):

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

## Run the service in a container

The same `Dockerfile` has a second image that runs `aa-service`. It needs a certificate and private key, which the image does not hold. Run these commands in the repository root on a Linux host.

1. Build the image:

   ```bash
   docker build \
       -f setup/Dockerfile \
       --target service \
       -t aa-service \
       .
   ```

2. Put the certificate as `cert.pem` and the key as `key.pem` in a directory of your own, outside the repository.
3. Run the [UI service](ui-service.md) with a phone over USB. Replace `<directory>` with that directory and `vvvv:pppp` with the [USB ID](usb-setup.md#find-the-usb-id-of-the-phone) of the phone:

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

4. Check that it prints `serving the UI on 127.0.0.1:8765`.

   It prints `ServicesAdvertised` once the phone session is up. Press Enter to stop.

The options give the container what it needs:

| Option | Gives access to |
|---|---|
| `--network host` | The UI service port, which listens on `127.0.0.1` only |
| `-v /dev/bus/usb...` and `--device-cgroup-rule` | USB devices, including the phone after it switches to accessory mode |
| `-v .../pulse/native` and `PULSE_SERVER` | The sound server of your session (PulseAudio or PipeWire) |

The host still needs the [USB access rule](usb-setup.md#allow-access-to-the-phone). The USB options let the container reach every USB device that your user can open.

To show a window instead, remove the two `--ws-` options. Then add these options before the image name `aa-service`:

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

> [!WARNING]
> `apparmor=unconfined` removes the AppArmor protection of this container. Docker's default profile blocks D-Bus, which the application needs to reach Bluetooth. The container can then talk to every service that your user can reach on the system D-Bus.

For a [wireless run](wireless-setup.md), set up the access point and Bluetooth on the host first. Put the Wi-Fi password file in `<directory>` too. Then add these options before the image name:

```bash
-v /run/dbus/system_bus_socket:/run/dbus/system_bus_socket \
--security-opt apparmor=unconfined \
```

In the application options, replace `--usb-device vvvv:pppp` with the [wireless options](wireless-setup.md#run-the-application). Give the password file as `/data/<file>`.

Not verified: the USB, sound, microphone and wireless options with a phone. See [issue #121](https://github.com/honghai25985/android-auto-sdk/issues/121).

## Install on the host

1. Install the system packages:
   - Git;
   - the host compiler;
   - the ARM64 cross compiler, which builds ARM64 programs on the x86_64 host;
   - GStreamer, the media framework that decodes video and plays sound;
   - SDL2, the library of the video window;
   - [rustup](https://rustup.rs), the Rust toolchain manager.

   ```bash
   sudo apt update
   sudo apt install git build-essential gcc-aarch64-linux-gnu libc6-dev-arm64-cross rustup
   sudo apt install pkg-config libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
     gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-alsa libsdl2-dev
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

## What a computer or board needs

The SDK is for PCs and embedded boards that run Linux. The Raspberry Pi 4B is the reference board, not a limit. A part that you do not use adds no dependency. The package names in this guide are those of Ubuntu; other systems can name them differently.

Every build needs Rust **1.94** and a C compiler, which the TLS (Transport Layer Security) library `ring` uses.

BlueZ is the Linux Bluetooth service. D-Bus is the message system that programs use to talk to it. X11 and Wayland are the two common display systems of Linux.

| Part | Cargo feature | Needed to build | Needed to run |
|---|---|---|---|
| Session over TCP (Transmission Control Protocol) | None | Nothing more | Linux and its C library |
| USB | None | Nothing more; no `libusb` | The right to open the phone's USB device, see [USB setup](usb-setup.md) |
| Window, video, sound, microphone, touch and keys | `gstreamer` | `pkg-config`, and the development files of GStreamer **1.22** or later and of SDL2 | See the list below the table |
| Wi-Fi | `wireless` | Nothing more | BlueZ on the system D-Bus, a Bluetooth adapter and a Wi-Fi network for the phone |
| Hands-free calls | None | Nothing | BlueZ, a Bluetooth adapter, a hands-free service, a paired phone, speakers and a microphone |

The window, video, sound, microphone, touch and keys need these to run:

- GStreamer **1.22** or later with the plugins in [Install on the host](#install-on-the-host);
- SDL2;
- a graphical session;
- a sound device for sound;
- a microphone for voice requests.

The `gstreamer` feature of `aa-service` is on by default. `cargo build --no-default-features` leaves it out. The phone is then offered nothing to show or play.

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

## Related documents

- [Project overview](../README.md)
- [Verification](verification.md)
- [USB setup](usb-setup.md): USB access rights for a phone
- [Wireless setup](wireless-setup.md): the access point and pairing
