# Android Auto Receiver SDK

A portable software development kit (SDK), written in Rust, for the head-unit side of Android Auto projection. A head unit is the in-car device that shows the phone's projected screen. It is for developers who want to add a projection session to their platform through adapters.

The SDK targets PCs and embedded boards that run Linux. The Raspberry Pi 4B is the reference board. [What a computer or board needs](docs/native-build.md#what-a-computer-or-board-needs) lists the dependencies.

> [!IMPORTANT]
> - This project is **unofficial and uncertified**. It is not affiliated with or endorsed by Google.
> - **No credentials are provided.** You must supply your own certificate and private key.
> - It is for **internal testing only**.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Quick start with Docker](#quick-start-with-docker)
- [Architecture overview](#architecture-overview)
- [Service application](#service-application)
- [License](#license)
- [Related documents](#related-documents)

## Prerequisites

- [Docker](https://docs.docker.com/engine/install/) with [BuildKit](https://docs.docker.com/build/buildkit/), and Git.
- Your own certificate and private key, for a real phone.

[Prerequisites of the Docker guide](docs/docker.md#prerequisites) lists what each way of running needs.

## Assumptions

- The computer runs Linux.

## Quick start with Docker

The quickest way to run the service application is its Docker image. Build it from a clone of this repository:

```bash
git clone https://github.com/honghai25985/android-auto-sdk.git
cd android-auto-sdk
docker build \
    -f setup/Dockerfile \
    --target service \
    -t aa-service \
    .
```

Then [start a container](docs/docker.md#start-a-container) with your certificate and a phone, or [try it against the fake phone](docs/docker.md#run-against-the-fake-phone). [Arguments of the service application](docs/arguments.md) lists what both ways of running accept.

> [!TIP]
> To build on the host instead, see [Native build](docs/native-build.md).

## Architecture overview

The diagram shows the three layers and the hardware that each adapter uses. A solid arrow points from a layer to what it depends on. A dotted arrow points from an adapter to what it uses.

```mermaid
flowchart TD
    subgraph app["Application"]
        Service[aa-service]
    end
    subgraph adapters["Adapters: depend on the operating system and board"]
        Usb[aa-adapter-usb]
        Tcp[aa-adapter-tcp]
        Bluez[aa-adapter-bluez]
        Gst[aa-adapter-gstreamer]
        Ffmpeg[aa-adapter-ffmpeg]
        Sdl[aa-adapter-sdl]
        Web[aa-adapter-websocket]
    end
    subgraph devices["Hardware and other programs"]
        UsbPort([USB port])
        Network([Network and Wi-Fi])
        Bluetooth([Bluetooth])
        Decoder([Video decoder])
        Speaker([Speaker])
        Mic([Microphone])
        Display([Display])
        Touch([Touchscreen and mouse])
        Keys([Keyboard])
        OtherUi([Web page or other application])
    end
    subgraph sdk["Portable SDK: platform independent"]
        Runtime[aa-runtime]
        Tls[aa-tls]
        Platform[aa-platform]
        Core((aa-core))
    end

    app --> adapters
    app --> sdk
    adapters --> sdk

    Usb -.-> UsbPort
    Tcp -.-> Network
    Bluez -.-> Bluetooth
    Gst -.-> Decoder
    Gst -.-> Speaker
    Gst -.-> Mic
    Ffmpeg -.-> Decoder
    Ffmpeg -.-> Speaker
    Ffmpeg -.-> Mic
    Sdl -.-> Display
    Sdl -.-> Touch
    Sdl -.-> Keys
    Sdl -.-> Speaker
    Sdl -.-> Mic
    Web -.-> OtherUi
```

- `aa-service` chooses the adapters and connects them to the SDK.
- The adapters do the USB, network, Bluetooth, media and window work.
- GStreamer is the default for media. [`--media ffmpeg`](docs/docker.md#choose-the-media-framework) uses FFmpeg instead.
- `aa-core` holds the protocol and does no input or output. `aa-platform` defines the interfaces that the adapters implement.
- To support another platform, you write adapters. The core does not change.

[Crates and dependency rule](docs/architecture.md#ds-01-crates-and-dependency-rule) shows each dependency.

## Service application

`aa-service` is the application that comes with the SDK. It turns a Linux computer or board into a head unit, and shows how to use the SDK.

Its features:

- projection over [USB](docs/docker.md#run-with-any-phone), [Wi-Fi](docs/wireless-setup.md) or TCP;
- video, touch, keyboard, audio and microphone, see [Running the service application with Docker](docs/docker.md);
- a [UI service](docs/ui-service.md) that gives the screen to another application.

To start, follow [Running the service application with Docker](docs/docker.md). [Arguments of the service application](docs/arguments.md) lists its command line.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

This project refers to [LIVI](https://github.com/f-io/LIVI) by Lasse Heitgres, GPL-3.0. Parts of the protocol code and message definitions are based on it.

Protocol details are also taken from [open-android-auto](https://github.com/mrmees/open-android-auto) by its contributors, GPL-3.0.

## Related documents

- [Running the service application with Docker](docs/docker.md): the Docker image, build and tests
- [Arguments of the service application](docs/arguments.md): the command line for Docker and native runs
- [Native build](docs/native-build.md): build and run on the host
- [Requirements](docs/requirements.md)
- [Architecture](docs/architecture.md)
- [Design](docs/design.md): modules, types, call sequences and the protocol.
- [Process](docs/process.md): quality gates and traceability.
- [Verification](docs/verification.md)
- [UI service](docs/ui-service.md): show Android Auto in a web page or another application
- [USB setup](docs/usb-setup.md): USB access rights and the accessory mode check on Linux
- [Wireless setup](docs/wireless-setup.md): Wi-Fi access point, firewall and Bluetooth pairing for a wireless run
- [Traceability](docs/traceability.md): generated matrix of requirements, design, code and tests
