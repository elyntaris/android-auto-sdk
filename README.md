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
- [Service application](#service-application)
- [Build and test](#build-and-test)
- [License](#license)
- [Related documents](#related-documents)

## Prerequisites

A host that is set up with the [setup guide](docs/setup.md): either a Docker image or a direct installation on Ubuntu 26.04.

## Assumptions

The commands in this document run on Linux x86_64. See the [setup guide](docs/setup.md#assumptions) for the supported versions.

## Service application

`aa-service` is the application that comes with the SDK. It turns a Linux computer or board into a head unit, and shows how to use the SDK.

It has these features:

- It connects to the phone over USB, Wi-Fi or TCP.
- It shows the phone's screen in a window, or gives it to another application through the [UI service](docs/ui-service.md).
- It takes touch and the keyboard as the input of a head unit.
- It plays the phone's audio and records the microphone when the phone asks.
- It lets you lower, pause, stop and return the phone's audio.
- It connects again after a failure.
- It can switch a phone to USB accessory mode as a separate check, with the `probe` command.

[Running the service application](docs/running.md) explains how to build and use it.

## Build and test

Run these commands in the repository root, on the host or in the [development container](docs/setup.md#use-the-docker-image). None of them needs a phone.

1. Build the workspace:

   It needs the GStreamer and SDL2 development packages of the [setup guide](docs/setup.md#install-on-the-host). To leave them out, add `--no-default-features` here and in step 2.

   ```bash
   cargo build --workspace
   ```

2. Run the tests:

   ```bash
   cargo test --workspace
   ```

3. Run all quality gates (automated checks that must all pass), which include the tests, lints and the ARM64 cross build:

   ```bash
   sh scripts/ci.sh
   ```

Each command ends with exit status 0 on success. On failure, fix the first reported error and run the command again.

For the slower checks of a milestone or release, see [Release checks](docs/process.md#release-checks).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

Based on LIVI by Lasse Heitgres (https://github.com/f-io/LIVI)

Protocol details are also taken from open-android-auto by its contributors (https://github.com/mrmees/open-android-auto), GPL-3.0.

## Related documents

- [Setup guide](docs/setup.md): development image and host installation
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
