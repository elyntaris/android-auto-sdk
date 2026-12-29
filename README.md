# Android Auto Receiver SDK

A portable software development kit (SDK), written in Rust, for the head-unit side of Android Auto projection. A head unit is the in-car device that shows the phone's projected screen. It is for developers who want to add a projection session to their platform through adapters.

The SDK targets PCs and embedded boards that run Linux. The Raspberry Pi 4B is the reference board. [What a computer or board needs](docs/setup.md#what-a-computer-or-board-needs) lists the dependencies.

> [!IMPORTANT]
> - This project is **unofficial and uncertified**. It is not affiliated with or endorsed by Google.
> - **No credentials are provided.** You must supply your own certificate and private key.
> - It is for **internal testing only**.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Architecture overview](#architecture-overview)
- [Service application](#service-application)
- [License](#license)
- [Related documents](#related-documents)

## Prerequisites

See the [setup guide](docs/setup.md#prerequisites).

## Assumptions

See the [setup guide](docs/setup.md#assumptions).

## Architecture overview

The diagram shows the three layers. An arrow points from a layer to what it depends on.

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
        Sdl[aa-adapter-sdl]
        Web[aa-adapter-websocket]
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
```

- `aa-service` chooses the adapters and connects them to the SDK.
- The adapters do the USB, network, Bluetooth, media and window work.
- `aa-core` holds the protocol and does no input or output. `aa-platform` defines the interfaces that the adapters implement.
- To support another platform, you write adapters. The core does not change.

[Crates and dependency rule](docs/architecture.md#ds-01-crates-and-dependency-rule) shows each dependency.

## Service application

`aa-service` is the application that comes with the SDK. It turns a Linux computer or board into a head unit, and shows how to use the SDK.

Its features:

- projection over [USB](docs/running.md#run-with-any-phone), [Wi-Fi](docs/wireless-setup.md) or TCP;
- video, touch, keyboard, audio and microphone, see [Running the service application](docs/running.md);
- a [UI service](docs/ui-service.md) that gives the screen to another application.

To start, follow the [setup guide](docs/setup.md), then [run the application](docs/running.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

This project refers to LIVI by Lasse Heitgres (https://github.com/f-io/LIVI), GPL-3.0. Parts of the protocol code and message definitions are based on it.

Protocol details are also taken from open-android-auto by its contributors (https://github.com/mrmees/open-android-auto), GPL-3.0.

## Related documents

- [Setup guide](docs/setup.md): development image, host installation, build and tests
- [Requirements](docs/requirements.md)
- [Architecture](docs/architecture.md)
- [Design](docs/design.md): modules, types, call sequences and the protocol.
- [Process](docs/process.md): quality gates and traceability.
- [Verification](docs/verification.md)
- [Running the service application](docs/running.md): the `run` command and the fake phone
- [UI service](docs/ui-service.md): show Android Auto in a web page or another application
- [USB setup](docs/usb-setup.md): USB access rights and the accessory mode check on Linux
- [Wireless setup](docs/wireless-setup.md): Wi-Fi access point, firewall and Bluetooth pairing for a wireless run
- [Traceability](docs/traceability.md): generated matrix of requirements, design, code and tests
