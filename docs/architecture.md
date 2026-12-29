# Architecture

The design of the Android Auto receiver SDK, for developers and integrators. Each `DS-nn` section names the requirements it covers. **Must** marks required design, not implemented behavior.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Overview](#overview)
- [DS-01 Crates and dependency rule](#ds-01-crates-and-dependency-rule)
- [DS-02 No-I/O core](#ds-02-no-io-core)
- [DS-03 Transport](#ds-03-transport)
- [DS-04 AOA setup](#ds-04-aoa-setup)
- [DS-07 Credentials](#ds-07-credentials)
- [DS-08 Framing and reassembly](#ds-08-framing-and-reassembly)
- [DS-09 Session](#ds-09-session)
- [DS-10 Services](#ds-10-services)
- [DS-11 Video window](#ds-11-video-window)
- [DS-12 Wireless start-up](#ds-12-wireless-start-up)
- [DS-13 Hands-free calls](#ds-13-hands-free-calls)
- [DS-14 A UI in another process](#ds-14-a-ui-in-another-process)
- [Need to Confirm](#need-to-confirm)
- [Related documents](#related-documents)

## Prerequisites

Read the [requirements](requirements.md) for the meaning of the IDs.

## Assumptions

No official receiver specification or Google-issued credentials are available.

## Overview

The SDK is a library for the head-unit side of Android Auto projection. A head unit is the in-car device that shows the phone's screen. An integrator must be able to supply platform adapters and get a projection session without changing the core. For success, a phone must be able to project to the service application on a Linux PC and on an embedded board that runs Linux, with no core source change between them. Ubuntu x86_64 and the Raspberry Pi 4B are the reference targets.

The phone sends video and audio. The head unit sends touch, sensor values and microphone sound.

```mermaid
flowchart LR
    Phone[Android phone] <-->|"USB or TCP, TLS"| HU[Head unit application]
    HU --> Screen[Screen]
    Screen -->|touch| HU
    HU --> Speakers[Speakers]
    Mic[Microphone] --> HU
```

It is a hobby project, not a certified product. Out of scope:

- A complete in-vehicle infotainment (IVI) application.
- Shipping, downloading or extracting certificates or keys.
- Decoding, rendering or vehicle policy in the core, and custom cryptography.
- QNX and Android ports in version 1. The core must stay portable.
- A C or C++ API.
- Automotive SPICE, ISO 26262, ISO/SAE 21434 and certification work.

Work is split into milestones. [Verification](verification.md#milestone-status) lists the finished ones.

| Milestone | Name | Content | Exit criteria |
|---|---|---|---|
| M0 | Credential check | No SDK code: run an existing open head unit with the phone | The phone projects, or the scope is reconsidered |
| M1 | Foundation | Workspace, quality gates, transports, Android Open Accessory (AOA) setup, traceability | A phone enters accessory mode; I-01 to I-04, P-01, P-02, P-06 to P-09 and P-12 pass |
| M2 | Session | Framing, Transport Layer Security (TLS), discovery, lifecycle, fake phone, runner | Authenticated session with a real phone; recovers after unplug |
| M3 | First demo | Video, touch, GStreamer adapter, service application | Projection usable by touch on x86_64 |
| M4 | Audio | Playback, microphone, focus | Navigation prompt lowers media volume; voice command works |
| M5 | Raspberry Pi 4B | Hardware video decode, replaceable pipelines | M3 and M4 scenarios pass on the board, except the voice command, which needs a microphone; T-07 |
| M6 | Extended | Wireless, keys, sensors, Bluetooth, Yocto layer | F-13 to F-16; I-07 |
| M7 | Hardening | Performance, soak, security review | T-01 to T-06 measured and reported; I-08 |
| M8 | UI service | Adapter that shows the head unit in another application | F-19 on x86_64 and Raspberry Pi 4B |

Credentials are the main risk, so M0 tests them first. If a phone later rejects them, only the transport and AOA parts stay usable with a real phone.

## DS-01 Crates and dependency rule

Covers: I-01, I-03, I-04, I-07, I-08, F-14, F-15, F-16, T-07

The crates sit in rings around the protocol core. Arrows point from a crate to what it depends on. A dependency that another path already implies is not drawn.

```mermaid
flowchart TD
    subgraph apps["Application"]
        App[aa-service]
    end
    subgraph adapters["Adapters: OS and board code"]
        Usb[aa-adapter-usb]
        Tcp[aa-adapter-tcp]
        Bluez[aa-adapter-bluez]
        Gst[aa-adapter-gstreamer]
        Sdl[aa-adapter-sdl]
        Web[aa-adapter-websocket]
    end
    subgraph sdk["Portable SDK"]
        Runtime[aa-runtime]
        Tls[aa-tls]
        Platform[aa-platform]
        Core((aa-core))
    end
    subgraph test["Test only"]
        Fake[aa-fake-phone]
    end

    App --> Usb
    App --> Tcp
    App --> Bluez
    App --> Gst
    App --> Web
    App --> Runtime
    App --> Tls
    Usb --> Platform
    Tcp --> Platform
    Bluez --> Platform
    Gst --> Sdl
    Sdl --> Platform
    Web --> Platform
    Runtime --> Platform
    Tls --> Core
    Platform --> Core
    Fake --> Core
    App -.->|tests| Fake
```

An integrator connects the SDK to a platform by implementing its interfaces. [Design](design.md#platform-interfaces) lists them, with the sample implementation of each.

| Crate | Responsibility |
|---|---|
| `aa-core` | Protocol core |
| `aa-platform` | Interfaces |
| `aa-runtime` | Default runner: one session after another |
| `aa-tls` | Transport Layer Security (TLS) client |
| `aa-adapter-*` | OS and board adapters |
| `aa-fake-phone` | Phone side of a session, for tests |
| `aa-service` | [Service application](running.md) |

Rules:

- The core must depend on no OS, transport, multimedia or GUI crate.
- OS and board code must live only in adapter crates and applications. PC and board builds differ only there and in configuration.
- Adapters implement the interfaces: transport, video, audio, input, storage and logging. An interface is added in the milestone that first needs it. A Bluetooth link is a transport like any other.
- The reference targets are Ubuntu x86_64, and 64-bit Raspberry Pi OS with desktop (Wayland) on a Raspberry Pi 4B with an HDMI display and USB touch. Another computer or board that runs Linux **must** need no change outside adapters, applications and configuration.

## DS-02 No-I/O core

Covers: F-03, F-04, F-05, F-06, F-07, F-08, F-09, F-10, F-11, F-12, I-02, Q-01, Q-02

The core must be a single-threaded state machine that performs no input or output (I/O) and never calls the operating system.

- All external data is untrusted. Buffers and queues must be bounded.
- Time must enter the core as an argument, so that timeouts can be tested.
- TLS must run through a byte-in, byte-out interface of the core, so that the core needs no socket and no cryptography.
- The runner must own the event loop: it moves bytes between the transport and the core, supplies time and passes events to the receiving adapters.

| Approach | Trade-off |
|---|---|
| No-I/O core (chosen) | Deterministic, easy to fuzz and port. Needs a runner as glue. |
| Core owns an event loop | Easier to integrate. Harder to test; threads leak into the core. |
| One thread per channel | Parallel processing. Most complex; ordering bugs are likely. |

Protocol sources are the public AOA documentation, then GPL-3.0 projects. Each protocol fact must record its source in the code that uses it. Those projects are a reference, not a base to fork: they run their own asynchronous I/O. Code and message definitions may be adapted from the project that the [README](../README.md) credits, with the copyright notices and attribution that its license requires.

## DS-03 Transport

Covers: F-02, F-07, F-13, I-05

USB bulk and TCP must use one transport interface that handles partial transfers. The fake phone stands in for a phone in tests.

```mermaid
flowchart LR
    Runner[aa-runtime] --> Transport["Transport interface"]
    Transport --> Usb["USB bulk"]
    Transport --> Tcp["TCP"]
    Usb --> Phone[Phone]
    Tcp --> Dev["Head unit server on the phone"]
    Tcp --> Fake[aa-fake-phone]
```

- Over TCP, the SDK must be the client, except in a wireless session, where it must be the server (see [DS-12](#ds-12-wireless-start-up)).
- The fake phone and session replay must allow tests without a phone.

## DS-04 AOA setup

Covers: F-01

The USB adapter must discover USB devices, switch the phone to accessory mode, and then hand a connected transport to the runner.

- A phone that is already in accessory mode must be reset before it is used after a failed session or one that the application ended, and at the start of the application, because it can stay silent and accessory protocol requests have no effect on it. The wait for the phone to return must be limited.

## DS-07 Credentials

Covers: F-05, F-18

The integrator must supply the certificate and private key of the head unit at run time, as data in memory.

```mermaid
flowchart LR
    Files["Files of the integrator"] --> App[Application]
    App -->|"PEM data in memory"| Tls[aa-tls]
    Tls -->|"TLS client"| Core[aa-core]
```

- Without credentials, session start must fail with a clear error. There is no fallback.
- Authentication must stay enabled. The head unit does not verify the certificate of the phone, because no trust anchor for phones exists.
- The SDK must never log or write the key.
- The repository, binaries and releases must contain no certificate or private key.

A phone may reject a certificate at any time, for example after an update. The project cannot prevent this.

## DS-08 Framing and reassembly

Covers: F-03, Q-01, Q-02

The session shares one link between several channels. A channel is a numbered stream of messages. Each message travels in one or more frames.

```mermaid
flowchart LR
    Channels["Messages of the channels"] <--> Frames["Frames, encrypted after authentication"] <--> Link["USB or TCP link"]
```

- Every frame from the phone must be checked before use. A bad frame must end the session.
- Memory for frames and messages must be bounded.

[Frame protocol](design.md#frame-protocol) has the layout and the rules.

## DS-09 Session

Covers: F-03, F-04, F-05, F-06, F-07, F-18, Q-02, Q-04

The head unit is the TLS client. A session passes through these phases, in this order.

```mermaid
flowchart LR
    Version[Version] --> Auth[TLS authentication] --> Discovery[Service discovery] --> Running[Channels and media] --> End[Goodbye]
```

- A message out of place, or any other error, must end the session. Some unexpected messages, such as unknown control messages or media outside a stream, are only reported. The runner then starts a new session, unless the failure would repeat or the caller stops it.
- Every wait for the phone must have a time limit.
- Buffers and queues must be bounded. Passing a limit ends the session.
- The discovery request must not be read: it names the phone, which is personal data.
- The reason for the end must be reported without received data.

[Session protocol](design.md#session-protocol) has the messages, states and time limits.

## DS-10 Services

Covers: F-06, F-08, F-09, F-10, F-11, F-12, Q-01, Q-02, Q-04, F-14, F-15, F-17

For each service that it knows, the core describes the service in the discovery response, answers its requests and reports typed events. It must not decode media. A service without a descriptor is run by the caller.

```mermaid
flowchart LR
    Core((aa-core)) --- Video["Video output"]
    Core --- Input["Touch input"]
    Core --- Sensor["Sensors"]
    Core --- Audio["Audio outputs: media, speech, system"]
    Core --- Mic["Microphone"]
    Core --- Status["Media status"]
    Core --- Nav["Navigation"]
    Core --- Calls["Phone status"]
```

- The core must offer only the services that the caller registered.
- Media must stay encoded in the core. Decoding and playing belong to the adapters.
- The caller must decide who has the screen: the phone, or the head unit for its own use.
- The caller must list the vehicle sensors it can supply and give their values. The core must not read a vehicle.
- Nothing may be recorded unless the phone has the microphone open.

[Service protocol](design.md#service-protocol) has the messages and rules of each service.

## DS-11 Video window

Covers: F-08, F-09, F-11, F-12, Q-01, Q-02, F-14

`aa-platform` must define a video output, which takes the encoded stream, a touch source, which gives touches in pixels of what the phone draws (the video without its margins), and a key source, which gives keys and knob turns. `aa-adapter-sdl` implements them: it shows the window and reads touches and keys, and takes decoded pictures from a decoder. `aa-adapter-gstreamer` is that decoder, and plays and records. The project has no user interface code beyond the window.

| Approach | Trade-off |
|---|---|
| Own window through SDL2, media adapters only decode (chosen) | Every media adapter shares one window, touch and keys. Pictures are copied from the decoder to the window. Two native dependencies. |
| The video sink of `GStreamer` as the window | Window, decoder and input in one place, but only for `GStreamer`, and what input a sink reports differs. |
| `gst-launch-1.0` as a subprocess | No dependency, but input events do not come back. |

- An error of the video must never be ignored: it must end the session or the program.
- The video decoder, the audio sink and the microphone source must be replaceable.
- A replaceable part may run any element of the multimedia framework, so its description must come from whoever runs the program, never from the phone.

[SDL adapter](design.md#sdl-adapter) and [GStreamer adapter](design.md#gstreamer-adapter) have the pipelines and limits, and [Service application](design.md#service-application) the error handling.

## DS-12 Wireless start-up

Covers: F-13

For a wireless session, the phone learns over Bluetooth which Wi-Fi network to join and which address and port to connect to. The session then runs over TCP (Transmission Control Protocol) as over USB (Universal Serial Bus). The head unit must be the TCP server.

| Approach | Trade-off |
|---|---|
| The integrator provides the network (chosen) | Network policy stays out of the SDK. One setup step before a run. |
| The SDK creates the access point | One step less. Tied to one network manager and needs more permissions. |
| An external program does the Bluetooth part | No Bluetooth code. Does not meet F-13. |

- The exchange over Bluetooth must do no I/O and must be part of `aa-core`.
- The Bluetooth link must require authentication, so that only a paired phone gets the password.
- The password must never be printed.

[Wireless start-up](design.md#wireless-start-up) has the messages and limits.

## DS-13 Hands-free calls

Covers: F-16

Call audio does not travel over the session. It goes between the phone and the head unit over the Bluetooth hands-free profile, over USB and Wi-Fi alike.

| Approach | Trade-off |
|---|---|
| The platform's Bluetooth hands-free carries the call (chosen) | No call code in the SDK. A platform without that service has no calls. |
| A separate telephony service that the SDK controls | More control over calls; one more service, and the audio still needs routing. |
| Hands-free inside the SDK | Needs no platform service; by far the most work, and the platform's own must be off. |

- The integrator must provide a Bluetooth hands-free service and pair the phone.
- The SDK must not handle call audio.

[Hands-free calls](running.md#hands-free-calls) has the setup.

## DS-14 A UI in another process

Covers: F-19

An application written in another language must show Android Auto inside its own layout. It cannot link to the SDK, so the head unit must run as its own process and the application must connect to it.

| Approach | Trade-off |
|---|---|
| A new program for this | Clean, but it must copy the session, USB, wireless and sound code of the service application |
| A server inside the service application | No copy, but no other program can use the network code and the messages |
| An adapter crate that implements the video output, touch source and key source traits | The core does not change; the service application must be able to choose it instead of the window. **Chosen** |

The connection must accept only clients on the same machine that present a secret. The adapter must not decode video: the client does. Sound and microphone must stay with the head unit.

```mermaid
flowchart LR
    Phone[Phone] --- Head[Head unit process]
    Head --- Adapter[aa-adapter-websocket]
    Adapter ---|loopback| Client[Other application]
```

The head unit process must hold the phone session; the other application must get the video and news through the adapter.

## Need to Confirm

1. Whether later Android Auto releases keep accepting the credentials of the developer. One phone accepted them ([TC-904](verification.md#tc-904)). A refusal would make sessions impossible. Check after phone updates.
2. The [session protocol](design.md#session-protocol) comes from other projects. One phone on protocol `6.2` has completed it, pings and goodbye included ([TC-915](verification.md#tc-915)). No other release is recorded. A wrong step would stop or end sessions. Check with other phones.
3. Whether the developer head unit server on the phone accepts a TCP connection from the SDK. This affects testing without USB. Check with a real phone.
4. Whether other phones hold back a write that fills its last packet, and accept the zero-length packet that the USB adapter then sends. One phone did both ([TC-914](verification.md#tc-914)). A phone that rejects it would lose the link. Check with other phones.
5. Whether Linux has already selected USB configuration 1 when the phone returns in accessory mode. The USB adapter relies on this. It could claim the interface on a Debian-based x86_64 distribution ([TC-900](verification.md#tc-900)) and on a Raspberry Pi 4B with Debian ([TC-907](verification.md#tc-907)). Check with other phones and hosts.
6. The [frame layout](design.md#frame-protocol) comes from other projects. One phone states the plaintext length as the total length ([TC-916](verification.md#tc-916)). Other phones are untried. A wrong layout would stop sessions. Check with other phones.
7. The limits of the [ping times](design.md#session-protocol) are choices of this project. One phone answered every ping at the default times ([TC-915](verification.md#tc-915)). Whether a phone asks for other times is not recorded. A wrong limit would end healthy sessions. Check with other phones.
8. Which fields of the discovery response a current release needs. One phone opened no channel without the audio outputs and microphone ([TC-917](verification.md#tc-917)), and did not need the video margins ([TC-918](verification.md#tc-918)). A missing field could stop the session. Check with other releases.
9. Whether phones accept the focus answers and the microphone response of the [service protocol](design.md#service-protocol). One phone accepted the microphone response ([TC-910](verification.md#tc-910)), played on under the focus answers ([TC-908](verification.md#tc-908), [TC-909](verification.md#tc-909)), sent no video without the unprompted video focus ([TC-919](verification.md#tc-919)), and stopped and restarted its video when the head unit took and gave back the screen ([TC-929](verification.md#tc-929)). A wrong layout could stop the media. Check with other phones.
10. The [service messages](design.md#service-protocol) come from other projects. One phone sent video without acknowledgements, took touch ([TC-906](verification.md#tc-906)) and asked for the sensors ([TC-921](verification.md#tc-921)). It also subscribed to speed, gear and parking brake ([TC-930](verification.md#tc-930)). Whether it acts on the values is not recorded, and no phone has read location, odometer or fuel. A wrong message could stop media or input. Check with other phones.
11. Whether other phones send exactly one picture in each video message, as the [GStreamer adapter](design.md#gstreamer-adapter) assumes. One phone did ([TC-922](verification.md#tc-922)). If not, the picture would be damaged. Check with other phones.
12. Whether a phone closes a channel as the [session protocol](design.md#session-protocol) assumes: with message `9` and the control flag, on the channel that closes. No run with a phone has shown a close. If a phone does it another way, opening that channel again would end the session. Check with a phone.
13. Why the sound sometimes breaks over Wi-Fi on 2.4 GHz ([TC-939](verification.md#tc-939)); it did not on 5 GHz ([TC-940](verification.md#tc-940)). Whether the adapter or the band is the cause is not known. F-13 is not met while the sound breaks. Test as in [Wireless setup](wireless-setup.md#need-to-confirm). Also the connection status message, a negative status, the wait for a missing version response and the pings, which come from the source named in the code and were not seen with a phone, and whether connecting the hands-free gateway of a paired phone makes it start the exchange: if one is wrong, the wireless start-up could fail. Keep the application's output of a wireless run.
14. Whether a phone may answer an audio focus loss with a release. The SDK assumes so, and a release therefore does not end what the caller took; no source or run shows it. If a phone never does this, nothing changes. Check the messages of a phone after `pause` and `stop`.
15. Whether a phone understands that a sensor has no value (message `0x8004` with an error that may pass). Another source gives it; no run has checked it. A phone that ignores it would keep using an old value, such as a lost position. Check with a phone and a head unit that has a vehicle sensor.
16. Whether the numbers for the states of the player and of the route, for the distance units and for the manoeuvres mean what another source says. A phone sent the media status and navigation messages with those fields, but not every value was seen. A wrong meaning would make an application draw the wrong arrow or unit. Check against what the phone shows during a route.
17. Whether the states of a call other than incoming and none mean what another source says. A phone reported an incoming call and then none ([TC-950](verification.md#tc-950)). A wrong meaning would make an application show a wrong state. Check the messages during an answered, a held and a muted call.
18. Whether a phone sends `1080x1920`, and whether other phones honour the margins and the portrait sizes. One phone did with `720x1280` ([TC-951](verification.md#tc-951)). A screen of another shape could show a wrong picture. Check with another phone and `--resolution 1080x1920`.

## Related documents

- [Process](process.md): quality gates and traceability.
- [Design](design.md): modules, types, call sequences and the protocol.
- [Requirements](requirements.md)
- [Verification](verification.md)
- [USB setup](usb-setup.md)
