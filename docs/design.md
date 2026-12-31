# Design

How the current code implements the [architecture](architecture.md): source files, types and the calls between them. It is for developers who change the SDK or write an adapter. It also describes the protocol in detail. **Must** marks a rule that a change must keep.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Big picture](#big-picture)
- [Build and language rules](#build-and-language-rules)
- [Modules](#modules)
- [Platform interfaces](#platform-interfaces)
- [Protocol core](#protocol-core)
- [Frame protocol](#frame-protocol)
- [Session protocol](#session-protocol)
- [Service protocol](#service-protocol)
- [Wireless start-up](#wireless-start-up)
- [Runner](#runner)
- [Service application](#service-application)
- [SDL adapter](#sdl-adapter)
- [GStreamer adapter](#gstreamer-adapter)
- [FFmpeg adapter](#ffmpeg-adapter)
- [USB adapter](#usb-adapter)
- [TCP adapter and TLS](#tcp-adapter-and-tls)
- [Test support](#test-support)
- [Related documents](#related-documents)

## Prerequisites

Basic Rust knowledge (traits and ownership) and the crate overview in [DS-01 Crates and dependency rule](architecture.md#ds-01-crates-and-dependency-rule).

## Assumptions

None.

## Big picture

This diagram joins the types that the later sections describe one at a time. Each box around them is a crate, named as in Rust code.

```mermaid
classDiagram
    direction TB
    namespace aa_service {
        class App
        class Sound
        class Screen {
            <<trait>>
        }
    }
    namespace aa_runtime {
        class run {
            <<function>>
        }
        class Host {
            <<trait>>
        }
    }
    namespace aa_core {
        class Engine
        class Tls {
            <<trait>>
        }
    }
    namespace aa_platform {
        class Transport
        class TransportReader {
            <<trait>>
        }
        class TransportWriter {
            <<trait>>
        }
        class VideoOutput {
            <<trait>>
        }
        class TouchSource {
            <<trait>>
        }
        class KeySource {
            <<trait>>
        }
        class AudioOutput {
            <<trait>>
        }
        class AudioInput {
            <<trait>>
        }
    }
    namespace aa_tls {
        class TlsClient
        class Connection
    }
    namespace aa_adapter_usb {
        class ChunkReader
        class NusbOut
    }
    namespace aa_adapter_tcp {
        class Reader
        class Writer
    }
    namespace aa_adapter_bluez {
        class BluezReader["Reader"]
        class BluezWriter["Writer"]
    }
    namespace aa_adapter_sdl {
        class SdlDisplay
        class SdlAudioOutput
        class SdlAudioInput
        class Decoder {
            <<trait>>
        }
    }
    namespace aa_adapter_gstreamer {
        class GstDecoder
        class GstAudioOutput
        class GstAudioInput
    }
    namespace aa_adapter_ffmpeg {
        class FfmpegDecoder
        class PulseOutput
        class PulseInput
    }

    run ..> Host : calls
    run ..> Engine : drives
    run ..> Transport : moves bytes
    Host <|.. App
    Engine *-- Tls
    Tls <|.. Connection
    App *-- TlsClient
    TlsClient ..> Connection : creates
    App o-- Screen : window or UI service
    App o-- Sound
    Sound *-- AudioOutput : speakers
    App o-- AudioInput : microphone
    VideoOutput <|-- Screen
    TouchSource <|-- Screen
    KeySource <|-- Screen
    Screen <|.. SdlDisplay
    SdlDisplay o-- Decoder : decodes with
    Decoder <|.. GstDecoder
    AudioOutput <|.. GstAudioOutput
    AudioInput <|.. GstAudioInput
    Decoder <|.. FfmpegDecoder
    AudioOutput <|.. PulseOutput
    AudioOutput <|.. SdlAudioOutput
    AudioInput <|.. PulseInput
    AudioInput <|.. SdlAudioInput
    Transport *-- TransportReader
    Transport *-- TransportWriter
    TransportReader <|.. ChunkReader : USB
    TransportWriter <|.. NusbOut : USB
    TransportReader <|.. Reader : TCP
    TransportReader <|.. BluezReader : Bluetooth
    TransportWriter <|.. BluezWriter : Bluetooth
    TransportWriter <|.. Writer : TCP
```

`run` is the center. It asks the `Host`, which the service application implements as `App`, for a `Transport` and an `Engine`, and then moves bytes between the two. `App` connects the events of the `Engine` to the window, the speakers and the microphone.

| Part of the picture | Detail |
|---|---|
| `Engine`, `Tls` | [Protocol core](#protocol-core) |
| `run`, `Host` | [Runner](#runner) |
| `App`, `Screen`, `Sound` | [Service application](#service-application) |
| Traits of `aa_platform` | [Platform interfaces](#platform-interfaces) |
| Window, touch and keys | [SDL adapter](#sdl-adapter) |
| Video decoder, speakers and microphone | [GStreamer adapter](#gstreamer-adapter), [FFmpeg adapter](#ffmpeg-adapter) |
| USB link | [USB adapter](#usb-adapter) |
| TCP link and TLS | [TCP adapter and TLS](#tcp-adapter-and-tls) |

## Build and language rules

Rules:

- The only dependency of `aa-core` is `prost`, for protobuf encoding. The core forbids `unsafe` code.
- `aa-tls` uses `rustls` and `ring`.
- Each crate has its own `src/`. All crates except `aa-platform` have `tests/`.
- The SDK must be a Cargo workspace in Rust, with a semantically versioned Rust API and no C or C++ API. It is built from source.
- The minimum Rust version is **1.94**, as Yocto **6.0** ships. Yocto **5.0** ships **1.75**, so it needs the [meta-lts-mixins](https://git.yoctoproject.org/meta-lts-mixins/tree/?h=scarthgap/rust) `scarthgap/rust` layer, whose README says that not every Rust update is tested.
- The Yocto layer must be `meta-aa-receiver/`.

## Modules

Each crate consists of a few source files. The table says what each one does. It leaves out crate roots that only declare modules.

| Crate | File | Content |
|---|---|---|
| `aa-core` | [`wire.rs`](../crates/aa-core/src/wire.rs) | Frames: decoding, fragmenting and reassembly |
| | [`transmit.rs`](../crates/aa-core/src/transmit.rs) | Bounded queue of frames to send |
| | [`messages.rs`](../crates/aa-core/src/messages.rs) | Protobuf message types |
| | [`engine.rs`](../crates/aa-core/src/engine.rs) | Session state machine and control channel |
| | [`engine/services.rs`](../crates/aa-core/src/engine/services.rs) | Service entries, dispatch and video |
| | [`engine/audio.rs`](../crates/aa-core/src/engine/audio.rs) | Audio, microphone and focus |
| | [`engine/controls.rs`](../crates/aa-core/src/engine/controls.rs) | Touch and sensors |
| | [`engine/info.rs`](../crates/aa-core/src/engine/info.rs), [`info.rs`](../crates/aa-core/src/info.rs) | Media status, navigation and phone status, and their data |
| | [`config.rs`](../crates/aa-core/src/config.rs), [`limits.rs`](../crates/aa-core/src/limits.rs) | Head unit description and buffer limits |
| | [`vehicle.rs`](../crates/aa-core/src/vehicle.rs) | Vehicle sensor kinds and values |
| | [`wireless.rs`](../crates/aa-core/src/wireless.rs) | Wireless start-up exchange over Bluetooth |
| | [`liveness.rs`](../crates/aa-core/src/liveness.rs) | Deadlines and pings |
| | [`tls.rs`](../crates/aa-core/src/tls.rs), [`error.rs`](../crates/aa-core/src/error.rs) | TLS interface and errors |
| `aa-platform` | [`lib.rs`](../crates/aa-platform/src/lib.rs) | Platform traits and their error types |
| `aa-runtime` | [`lib.rs`](../crates/aa-runtime/src/lib.rs) | Event loop and reconnection |
| `aa-tls` | [`lib.rs`](../crates/aa-tls/src/lib.rs) | TLS with rustls |
| `aa-adapter-usb` | [`device.rs`](../crates/aa-adapter-usb/src/device.rs) | Finds, switches, opens and resets the phone |
| | [`aoa.rs`](../crates/aa-adapter-usb/src/aoa.rs) | Android Open Accessory (AOA) requests |
| | [`bulk.rs`](../crates/aa-adapter-usb/src/bulk.rs) | Byte stream over bulk endpoints |
| `aa-adapter-tcp` | [`lib.rs`](../crates/aa-adapter-tcp/src/lib.rs) | Byte stream over a socket |
| `aa-adapter-bluez` | [`profile.rs`](../crates/aa-adapter-bluez/src/profile.rs) | Android Auto profile in the Linux Bluetooth service (BlueZ) |
| | [`link.rs`](../crates/aa-adapter-bluez/src/link.rs) | Byte stream over the Bluetooth socket |
| `aa-adapter-websocket` | [`protocol.rs`](../crates/aa-adapter-websocket/src/protocol.rs) | Messages between the head unit and the other application |
| | [`server.rs`](../crates/aa-adapter-websocket/src/server.rs) | Loopback server that admits one client |
| | [`android-auto.js`](../crates/aa-adapter-websocket/web/android-auto.js) | Web component: video, touch, keys and news |
| | [`demo.html`](../crates/aa-adapter-websocket/web/demo.html) | Demo page of the component |
| `aa-adapter-sdl` | [`display.rs`](../crates/aa-adapter-sdl/src/display.rs) | Handle of the window: video, touch and keys |
| | [`thread.rs`](../crates/aa-adapter-sdl/src/thread.rs) | The SDL thread: window and events |
| | [`own.rs`](../crates/aa-adapter-sdl/src/own.rs) | The own screen with the button back |
| | [`decoder.rs`](../crates/aa-adapter-sdl/src/decoder.rs) | The decoder interface and pictures |
| | [`tracker.rs`](../crates/aa-adapter-sdl/src/tracker.rs) | Pointer events to touch samples |
| | [`keys.rs`](../crates/aa-adapter-sdl/src/keys.rs) | Window keys to head unit keys |
| | [`sound.rs`](../crates/aa-adapter-sdl/src/sound.rs) | Speaker and microphone |
| `aa-adapter-gstreamer` | [`decoder.rs`](../crates/aa-adapter-gstreamer/src/decoder.rs) | Video decoder |
| | [`audio.rs`](../crates/aa-adapter-gstreamer/src/audio.rs) | Speaker and microphone |
| | [`part.rs`](../crates/aa-adapter-gstreamer/src/part.rs) | Builds the replaceable part of a pipeline |
| `aa-adapter-ffmpeg` | [`decoder.rs`](../crates/aa-adapter-ffmpeg/src/decoder.rs) | Video decoder |
| | [`audio.rs`](../crates/aa-adapter-ffmpeg/src/audio.rs) | Speaker and microphone on PulseAudio |
| `aa-service` | [`main.rs`](../crates/aa-service/src/main.rs) | Command line |
| | [`media.rs`](../crates/aa-service/src/media.rs) | Chooses and opens the media adapters |
| | [`session.rs`](../crates/aa-service/src/session.rs) | The host of the runner |
| | [`cable.rs`](../crates/aa-service/src/cable.rs) | When USB has the phone in a wireless run |
| | [`news.rs`](../crates/aa-service/src/news.rs) | The lines about the player, the route and the calls |
| | [`sound.rs`](../crates/aa-service/src/sound.rs) | Three speaker streams; lowers media while the phone speaks |
| | [`wireless.rs`](../crates/aa-service/src/wireless.rs) | Bluetooth side of a wireless run |
| | [`pages.rs`](../crates/aa-service/src/pages.rs) | The UI service as the screen; who has the video |
| `aa-fake-phone` | [`lib.rs`](../crates/aa-fake-phone/src/lib.rs), [`projection.rs`](../crates/aa-fake-phone/src/projection.rs) | Scripted phone for tests |
| | [`verifier.rs`](../crates/aa-fake-phone/src/verifier.rs), [`main.rs`](../crates/aa-fake-phone/src/main.rs) | Checks the head unit certificate; command line |

## Platform interfaces

An integrator connects the SDK to a platform by implementing these interfaces.

| Interface | Must be implemented | Sample implementation |
|---|---|---|
| `Host` | To use the runner | `App` (`aa-service`) |
| `TransportReader`, `TransportWriter` | Always | `ChunkReader`, `NusbOut` (`aa-adapter-usb`); `Reader`, `Writer` (`aa-adapter-tcp`); the same names in `aa-adapter-bluez` for the Bluetooth link |
| `Tls` | Always; `aa-tls` provides it | `Connection`, made by `TlsClient` (`aa-tls`) |
| `VideoOutput` | For video | `SdlDisplay` (`aa-adapter-sdl`) |
| `TouchSource` | For touch | `SdlDisplay` (`aa-adapter-sdl`) |
| `KeySource` | For buttons and a knob | `SdlDisplay` (`aa-adapter-sdl`) |
| `AudioOutput` | For sound | `GstAudioOutput` (`aa-adapter-gstreamer`), `SdlAudioOutput` (`aa-adapter-sdl`), `PulseOutput` (`aa-adapter-ffmpeg`) |
| `AudioInput` | For the microphone | `GstAudioInput` (`aa-adapter-gstreamer`), `SdlAudioInput` (`aa-adapter-sdl`), `PulseInput` (`aa-adapter-ffmpeg`) |

`Host` is a trait of `aa-runtime`, and `Tls` is a trait of `aa-core`. The platform traits are in `aa-platform`. In the diagram, hollow arrows mean "implements".

```mermaid
classDiagram
    direction LR
    class VideoOutput {
        <<trait>>
        +restart()
        +push(data, timestamp_us)
        +check()
    }
    class TouchSource {
        <<trait>>
        +poll_touch()
        +reset_touch()
    }
    class KeySource {
        <<trait>>
        +poll_key()
        +reset_keys()
    }
    class AudioOutput {
        <<trait>>
        +push(samples)
        +set_volume(volume)
    }
    class AudioInput {
        <<trait>>
        +start()
        +stop()
        +poll()
    }
    class TransportReader {
        <<trait>>
        +read(buf, timeout)
    }
    class TransportWriter {
        <<trait>>
        +write_all(data, timeout)
    }
    class Transport {
        +reader
        +writer
    }
    Transport *-- TransportReader
    Transport *-- TransportWriter
    VideoOutput <|.. SdlDisplay
    TouchSource <|.. SdlDisplay
    KeySource <|.. SdlDisplay
    AudioOutput <|.. GstAudioOutput
    AudioInput <|.. GstAudioInput
    TransportReader <|.. ChunkReader
    TransportWriter <|.. NusbOut
    TransportReader <|.. Reader
    TransportWriter <|.. Writer
```

A `Transport` consists of a reader and a writer, so that each can be used separately. All transport types are `Send`.

## Protocol core

`Engine` owns the whole state of one session. The caller gives it bytes and time, then takes frames to send and events.

```mermaid
flowchart LR
    In[Received bytes] --> Engine((Engine))
    Time[Current time] --> Engine
    Calls["Caller: touch, keys, microphone, shutdown"] --> Engine
    Engine --> Out[Bytes to send]
    Engine --> Events[Typed events]
    Engine --> Deadline[Next deadline]
    Engine <-->|bytes| Tls["Tls interface"]
```

Its main parts are these.

```mermaid
classDiagram
    direction LR
    class Engine {
        +receive(bytes, now)
        +tick(now)
        +shutdown(now)
        +next_deadline()
        +poll_transmit()
        +limits()
        +poll_event()
        +send_message(channel, id, body)
        +send_touch(action, action_index, pointers, now)
        +send_key(key, down, now)
        +send_rotary(steps, now)
        +send_microphone(samples, now)
        +set_night_mode(night)
        +set_driving_restricted(restricted)
        +set_sensor(value)
        +clear_sensor(kind)
        +set_video_focus(projected)
    }
    class Tls {
        <<trait>>
        +read_tls(input, plaintext)
        +write_plaintext(plaintext)
        +take_output(out)
        +is_handshaking()
    }
    Engine *-- FrameDecoder
    Engine *-- Assembler
    Engine *-- SendQueue
    Engine *-- Liveness
    Engine *-- Tls
    Engine *-- HeadUnit
    Engine ..> Event : queues
    HeadUnit *-- "0..*" Service
    Service *-- ServiceKind
```

Incoming bytes pass through these steps. Each complete message goes to the control channel handlers or to the handler of its service.

```mermaid
sequenceDiagram
    participant C as Caller
    participant E as Engine
    participant D as FrameDecoder
    participant T as Tls
    participant A as Assembler
    participant Q as SendQueue
    C->>E: receive(bytes, now)
    E->>E: tick(now)
    E->>D: push(bytes)
    loop while next_frame() gives a frame
        opt encrypted frame
            E->>T: read_tls(payload)
            T-->>E: plaintext
        end
        E->>A: push(frame)
        opt the message is complete
            E->>E: handle_message(message)
            E->>Q: queue the answers
        end
    end
    C->>E: poll_event() and poll_transmit()
```

The receive path ends the session at the first failed check.

```mermaid
flowchart LR
    Bytes[Bytes] --> Decode["Decode frame"]
    Decode --> Decrypt["Decrypt, if encrypted"]
    Decrypt --> Join["Join frames per channel"]
    Join --> Message[Message]
    Decode -.->|"unknown flag, can never fit"| Reject[End the session]
    Join -.->|"bad order, over a limit"| Reject
```

`handle_message` chooses by state, channel and message ID. For a service channel, `on_service_message` chooses by `ServiceKind`: `on_video`, `on_input`, `on_sensor`, `on_audio` or `on_microphone`.

A full event queue or send queue closes the session.

Rules:

- The caller must pass at most **16 KiB** per call and then take the events. The default limit of **1024 events** is above what one call can produce.
- Events and frames that wait, and bytes that wait to be read, must be bounded. Passing a limit ends the session.
- The reason for the end must be reported once, without received data.
  - Printed events must hold no message bytes.
- The reason must name the side at fault.
  - More bytes in one call than the inbound limit is the caller’s fault, not the phone’s.
  - An encrypted frame that ends a message and gives no data from TLS must end the session, because the message would be cut off. It must be reported as a frame with no data from TLS.
- After a TLS failure the TLS alert must stay ready to send.
- The runner must let its host act on the running session at least every **10 ms**, so that input is not held back.
- Media must reach the caller only between start and stop.
- The caller gets one stop for each start.
  - A repeated start and a stray stop are not reported.
  - The end of the session also ends the stream, without a stop event.
- A touch holds:
  - the time in microseconds since the session started;
  - every pointer (x, y, ID);
  - the index of the changed pointer;
  - the action.
- A touch must be refused unless it has **1 to 10 pointers**, a valid index and positions inside the touchscreen.
- The head unit’s keys and knob must be listed with the touchscreen, as key codes.
  - A key or turn must be refused unless its code is listed.
  - Each key or turn is sent in an input report of its own, with the same time as a touch.
- A sensor service must offer driving status, night mode and the vehicle sensors that the caller lists. The vehicle sensors are location, speed, odometer, fuel, parking brake and gear.
  - A value of a sensor that is not listed, and a position or fuel level out of range, must be refused.
  - The last value of each sensor is kept. It is sent when the phone subscribes and then on each change.
  - A position is sent each time it is set.
  - The caller must be able to withdraw a value, so that a later subscription does not get it. A phone that subscribed must be told that the sensor has no value for now.
  - The requested update rate is not used.
- Driving status is unrestricted until the caller restricts it. A caller that knows the vehicle state must set it in every new session, or the phone allows everything while the vehicle moves.
- A focus request must be answered at once, and the caller must learn of each audio focus request.
- The caller gets the start, the timed data and the stop of each audio stream.

## Frame protocol

The link carries frames. A channel is a numbered stream of messages that shares the link with other channels. Numbers are big-endian.

| Field | Bytes | Meaning |
|---|---|---|
| Channel | 1 | Stream the frame belongs to |
| Flags | 1 | `0x01` first frame, `0x02` last frame, `0x04` control-type message on a service channel, `0x08` encrypted |
| Payload length | 2 | Bytes of payload |
| Total length | 4 | Only on a first frame that is not also the last one |
| Payload | as stated | Message bytes; a message starts with a 2-byte message ID |

- A frame with an unknown flag, or one that can never fit in the input buffer, must end the session.
- A sent message must be split into pieces of at most **16 KiB** before encryption. An encrypted payload may be longer, up to what the length field can state.
- Buffered input, one message and all unfinished messages together must be bounded.
- The total length is only a hint. One over the message limit must be rejected.
- A continuation without a first frame, and a first frame while the channel has an unfinished message, must be rejected.
- Frames of different channels may interleave. Frames of one message must keep the same control and encrypted flags.

Not verified across phone releases: see [issue #123](https://github.com/honghai25985/android-auto-sdk/issues/123).

## Session protocol

The session starts on channel 0, in this order. The head unit is the TLS client.

On each arrow, a number in brackets is the step. The number in parentheses after the name is the message ID. The other protocol sequence diagrams use the same form.

```mermaid
sequenceDiagram
    participant H as Head unit
    participant P as Phone
    H->>P: [1] version request (1), 6.1
    P->>H: [2] version response (2), status 0xffff is incompatible, ping times
    H->>P: [3] TLS 1.2 handshake (3)
    P->>H: [4] TLS 1.2 handshake (3)
    H->>P: [5] authentication complete (4), status 0
    Note over H,P: encrypted from here
    P->>H: [6] service discovery request (5)
    H->>P: [7] service discovery response (6), identity and services
    loop one channel per service
        P->>H: [8] channel open request (7), priority and service ID
        H->>P: [9] channel open response (8), status 0
    end
    loop while running
        H->>P: [10] ping request (11), time in nanoseconds, either side
        P->>H: [11] ping response (12), same time
    end
    H->>P: [12] goodbye request (15), reason, either side, 1 is a user selection
    P->>H: [13] goodbye response (16)
```

The engine has these states. Any error ends the session.

```mermaid
stateDiagram-v2
    [*] --> Version
    Version --> Handshake: version accepted
    Handshake --> Discovery: authenticated
    Discovery --> Running: discovery answered
    Discovery --> Closing: caller shuts down
    Running --> Closing: caller shuts down
    Closing --> Closed: answer, or 1 s
    Running --> Closed: goodbye, silence or error
    Version --> Closed: error or shutdown
    Handshake --> Closed: error or shutdown
    Discovery --> Closed: error
```

Message rules:

- The discovery request must not be read: it names the phone, which is personal data.
- A message that the current step does not expect must end the session. These must also end it:
  - a second discovery request;
  - decrypted data before authentication;
  - an encrypted or plaintext frame at the wrong time.
- Some messages are only reported:
  - an unknown message on the control channel after authentication;
  - on an open service channel, an unknown message, a stop without a stream and media without a stream.
- The service list must hold only the services that the caller registered, each once, never channel 0. The service ID is the channel number, and channel frames carry the control flag.
- A channel must open only for a registered service, on its own number, once until it is closed. Another open request, or a message on a channel that is not open, must end the session.
- A channel close notification (`9`) is a control message on the channel that closes.
  - It must end the channel’s stream, microphone or sensor subscriptions, so that the phone can open the channel again.
  - This message is not verified: see [issue #83](https://github.com/honghai25985/android-auto-sdk/issues/83).
- Messages of a service that the caller runs must reach the caller with their body. The core runs the others ([Service protocol](#service-protocol)).

Time rules:

- The head unit must ping every **1.5 s**. A session without any message for **5 s** must end.
- The phone may ask for other ping times in its version response.
  - A time outside **100 ms** to **60 s**, or unreadable, keeps the default.
  - The timeout is at least two intervals.
- A session without a discovery request after **30 s** must end.
- A goodbye of the phone must be answered and ends the session.
- A shutdown by the caller must say goodbye and end on the answer or after **1 s**. Before authentication, it must end at once.
  - After its own goodbye, the head unit ignores other messages.

Not verified across phone releases: see [issue #123](https://github.com/honghai25985/android-auto-sdk/issues/123).

## Service protocol

For each service that it knows, the core describes the service in the discovery response, answers its requests and reports typed events. It must not decode media. A service without a descriptor is run by the caller.

The head unit must offer the audio outputs and the microphone: without them, a phone may open no channel.

### Video

The video is H.264 baseline, in one size and frame rate that the caller chooses. The sizes `720x1280` and `1080x1920` are numbers `6` and `7`. Phones are not verified with these two sizes: see [issue #108](https://github.com/honghai25985/android-auto-sdk/issues/108).

Both margins are 0 unless the caller fits the video to a screen with `VideoConfig::fit_screen`. The message definition requires both fields.

A margin is the total of two equal black bars that the phone leaves. It is a multiple of 4, so that each bar is an even number of pixels. `content_size` is what remains, and the touch service is declared in it. `SdlDisplay` draws only the part of the picture inside the margins, and `TouchTracker` takes the bar off each pointer position.

```mermaid
sequenceDiagram
    participant P as Phone
    participant H as Head unit
    P->>H: [1] setup (0x8000), codec
    H->>P: [2] configuration (0x8003), ready, 1 unacknowledged
    H->>P: [3] video focus (0x8008), projected or native
    P->>H: [4] start (0x8001), session ID and configuration index
    P->>H: [5] codec configuration (0x0001)
    loop each picture
        P->>H: [6] data (0x0000), 8-byte timestamp in microseconds and video
        H->>P: [7] acknowledgement (0x8004), session ID, count 1, below 6
    end
    P->>H: [8] video focus request (0x8007), mode
    H->>P: [9] video focus (0x8008), projected or native
    P->>H: [10] stop (0x8002)
```

- A setup must be answered with the configuration, and then video focus. A setup for another codec must end the session.
- A phone below protocol major **6** must get one acknowledgement (session ID, count 1) for each media message.
- The screen is the phone’s (mode `1`, projected) unless the caller takes it for the head unit (mode `2`, native). Each change must be sent to every video channel that was set up, marked as not asked for.
- A focus request must be answered with who has the screen, and the caller must learn what the phone asked for.
  - Modes `2` and `3` ask for the screen of the head unit. Mode `4` is projected without input focus.
  - The caller decides whether to follow.
- The video focus must also be sent unprompted after a setup, and marked as not asked for.
  - Without the message, a phone may send no video.

### Touch, keys and sensors

```mermaid
sequenceDiagram
    participant P as Phone
    participant H as Head unit
    P->>H: [1] key binding request (0x8002)
    H->>P: [2] key binding response (0x8003), status 0
    H->>P: [3] input report (0x8001), time and touch, key or turn
    P->>H: [4] sensor request (0x8001), type
    H->>P: [5] sensor response (0x8002), status 0
    H->>P: [6] sensor value (0x8003), also on each change
```

- Sensor type `10` is night mode, and `13` is driving status (`0` unrestricted, `31` fully restricted).
- A sensor request must be answered with the response and then the current value.
  - A vehicle sensor with no value yet gets only the response. Its value follows when the caller sets it.
- Every value must be sent again when the caller changes it.
- When the caller withdraws a value, a phone that subscribed gets a sensor error (`0x8004`) with the sensor type and the status `2`.
  - Status `2` is an error that may pass. See [issue #102](https://github.com/honghai25985/android-auto-sdk/issues/102).
- A request for a sensor that is not offered must not be answered.
- F-10 asks for these sensors if the protocol needs them. Existing head unit implementations offer them, so this project treats them as required.

### Audio and focus

| Service | PCM format, 16 bits | Stream type |
|---|---|---|
| Media output | **48000 Hz**, stereo | `3` |
| Speech output | **16000 Hz**, mono | `1` |
| System output | **16000 Hz**, mono | `2` |
| Microphone | **16000 Hz**, mono | None |

An audio or microphone setup must be answered as a video setup, without video focus. The codec must be PCM. A phone below protocol major **5** must get one acknowledgement for each audio message.

```mermaid
sequenceDiagram
    participant P as Phone
    participant H as Head unit
    P->>H: [1] navigation focus request (0x000D), control channel
    H->>P: [2] navigation focus (0x000E), 2 the phone
    P->>H: [3] audio focus request (0x0012), control channel
    H->>P: [4] audio focus (0x0013)
    P->>H: [5] start (0x8001)
    loop while it plays
        P->>H: [6] data (0x0000), timestamp in microseconds and sound
        H->>P: [7] acknowledgement (0x8004), protocol below 5
    end
    P->>H: [8] stop (0x8002)
```

The audio focus requests are:

- `1`: gain.
- `2` and `3`: gain for a while. With `3`, the gain is over lowered sound.
- `4`: release.

The answers are:

- `1`: held.
- `2`: held for a while.
- `3`: not held.

The caller may take the audio focus for its own sound. The engine then sends the audio focus message without a request:

- `4` to lower;
- `5` to pause;
- `3` to stop;
- `1` to give the focus back.

Nothing is sent unless the session runs. After `3`, a phone may not go on by itself. See [issue #123](https://github.com/honghai25985/android-auto-sdk/issues/123).

A request of the phone meanwhile is granted as usual. A gain for good leaves nothing to give back. A gain for a while, as for a spoken prompt, and a release do not, so the caller can still give the focus back.

The phone reports a voice session with message `17` on the control channel, `1` for its start and `2` for its end. It needs no answer, and the engine tells the caller. Another value or a body that does not decode is reported as not handled.

```mermaid
sequenceDiagram
    participant P as Phone
    participant H as Head unit
    P->>H: [1] microphone request (0x8005), open
    H->>P: [2] microphone response (0x8006), status 0, session 1
    H->>P: [3] start (0x8001), session 1, configuration 0
    loop while open
        H->>P: [4] data (0x0000), 8-byte timestamp in microseconds and sound
        P->>H: [5] acknowledgement (0x8004), ignored
    end
    P->>H: [6] close (0x8005), or stop (0x8002)
```

- The microphone response and the start must be sent when the phone opens the microphone, and the caller must be told. The caller must be told when the phone closes it.
- Recorded sound must be refused while it is closed.
- Nothing may be recorded unless the phone has the microphone open. A session that ends must stop the recording.

Not verified across phone releases: see [issue #123](https://github.com/honghai25985/android-auto-sdk/issues/123) and [issue #67](https://github.com/honghai25985/android-auto-sdk/issues/67).

### Media status and navigation

With these two services the phone tells the head unit about its player and its route. An application can then show them on its own displays. The head unit only listens: it sends nothing on these channels after opening them.

| Service | Message of the phone | Event |
|---|---|---|
| Media status | `0x8001` state, application, position | `PlaybackChanged` |
| | `0x8003` title, artist, album, cover picture | `TrackChanged` |
| Navigation | `0x8003` active, inactive or rerouting | `NavigationChanged` |
| | `0x8006` steps of the route; only the first is reported | `TurnChanged` |
| | `0x8007` distances and arrival | `GuidanceChanged` |

The navigation descriptor must ask for messages at most every **500 ms**, of the kind without pictures (`2`). A phone may drop the session if it is offered kind `1` without picture sizes. A body that does not decode and any other message must be reported as not handled, without ending the session. The text of a track, road or instruction must not appear in the `Debug` output of an event.

The manoeuvre of a turn is a number:

| Number | Manoeuvre |
|---|---|
| `0` | Unknown |
| `1` | Depart |
| `3`, `4` | Keep left and right |
| `5` to `10` | Slight, normal and sharp turns |
| `11`, `12` | U-turns |
| `13` to `24` | Ramps |
| `25` to `28` | Forks and merges |
| `32` to `35`, `43` to `46` | Roundabouts |
| `36` | Straight |
| `39` to `42` | Destination |

Left is the odd number of each pair from `3` to `12`. These numbers are not verified: see [issue #123](https://github.com/honghai25985/android-auto-sdk/issues/123).

### Phone status

With this service the phone tells the head unit about its calls, so that an application can show a call card. The head unit only listens. The sound of a call does not pass here. It stays on Bluetooth: see [Wireless start-up](#wireless-start-up).

The engine reports each message `0x8001` as `CallsChanged`. The message lists every call with state, seconds, number and name. A list without a call means that none is left. A contact photo must not be passed on, and the `Debug` output must show no name or number.

A call is answered or rejected on the phone, or with the buttons that the phone draws in the window. A phone may ignore button messages of the head unit on this channel. See [issue #105](https://github.com/honghai25985/android-auto-sdk/issues/105).

## Wireless start-up

The source is recorded in the code. The connection status message, a negative status, the wait for a missing version response and the pings are unverified: see [issue #125](https://github.com/honghai25985/android-auto-sdk/issues/125).

`Bootstrap` in [`wireless.rs`](../crates/aa-core/src/wireless.rs) runs one exchange with one phone over a Bluetooth link. It does no I/O; `aa-adapter-bluez` gives it the link. A frame is the body length and the message ID, both 16-bit big-endian, and a protobuf body.

```mermaid
sequenceDiagram
    participant H as Head unit
    participant P as Phone
    H->>P: Version request (4)
    P->>H: Version response (5)
    H->>P: Start request (1): address, port
    P->>H: Info request (2)
    H->>P: Info response (3): network, password
    P->>H: Start response (7), connection status (6)
    P->>H: Ping (8)
    H->>P: Ping answer (9)
```

`aa_adapter_bluez::register` offers the profile with the service UUID (universally unique identifier) `4de17a00-52cb-11e6-bdf4-0800200c9a66`. It uses RFCOMM (serial link over Bluetooth) channel **8**. Only one program at a time **can** offer the profile.

The adapter has these calls:

- `Profile::accept` returns each phone with its link.
- `connect_phone` asks BlueZ to connect the hands-free gateway profile of a paired phone. See [issue #125](https://github.com/honghai25985/android-auto-sdk/issues/125).
- `disconnect_phone` drops every connection with the phone.
- `is_connected` tells whether the phone is there.

At most two connections wait, and `accept` takes the newest. After a restart of BlueZ, `accept` reports that the registration is lost.

- The profile **must** require authentication, so that only a paired phone reaches the link.
- Pairing and discoverability **must** be set up outside the SDK.

The head unit sends the start request after the version response, or after **10 s** without one.

- The exchange **must** fail if the info request does not arrive within **30 s**, or the TCP connection within **30 s** of the info response. `tcp_connected` ends the second wait.
- A negative status in message 6 or 7 **must** end the exchange.
- A body over **4096 bytes** **must** end the exchange. At most **64** frames wait to be sent.
- Unknown message IDs **must** be ignored.
- `WirelessSetup` **must** never print the password.

## Runner

`run` is generic over a `Host`, which supplies transports and engines and takes reports.

```mermaid
classDiagram
    direction LR
    class Host {
        <<trait>>
        +connect(attempt)
        +engine(now)
        +drive(engine, now)
        +report(report)
    }
    class Options {
        +first_pause
        +max_pause
    }
    class Attempt {
        <<enumeration>>
        Fresh
        Recover
    }
    class Fatal {
        <<enumeration>>
        IncompatibleVersion
        Tls
        Setup
        InboundLimitTooSmall
    }
    class run {
        <<function>>
        +run(host, options, stop)
    }
    run ..> Host
    run ..> Options
    Host ..> Attempt
    run ..> Fatal : returns
```

`run` makes one session after another. `judge` decides from the end of a session whether to give up, and how to connect next.

```mermaid
sequenceDiagram
    participant R as run
    participant H as Host
    participant S as session
    participant J as judge
    loop until stopped
        R->>H: connect(attempt)
        opt attempt is Recover
            R->>R: discard_input(link)
        end
        R->>H: engine(now)
        R->>S: session(host, link, engine)
        S-->>R: closed or link lost
        R->>J: judge(end, history)
        J-->>R: next attempt, or Fatal
        R->>H: report(Waiting)
        R->>R: sleep_unless(stop, pause)
    end
```

A failed `connect` skips to the pause. One turn of `session` is below.

```mermaid
sequenceDiagram
    participant S as session
    participant H as Host
    participant E as Engine
    participant L as Transport
    opt stop is set
        S->>E: shutdown(now)
    end
    S->>H: drive(engine, now)
    S->>E: poll_event()
    S->>H: report(Event)
    S->>E: poll_transmit()
    S->>L: write_all(frame)
    S->>L: read(buf, wait)
    alt bytes arrived
        S->>E: receive(bytes, now)
    else timeout
        S->>E: tick(now)
    end
```

What `judge` and `run` do with the end of a session:

```mermaid
flowchart TD
    Connect[Connect] -->|"inbound limit below 32 KiB"| Stop
    Connect --> Session[Session]
    Session --> Ends{Why did it end?}
    Ends -->|"version incompatible"| Stop[Give up]
    Ends -->|"TLS failed twice, never accepted"| Stop
    Ends -->|"goodbye of the phone or closed link"| Short[Pause]
    Ends -->|"goodbye of the host or other failure"| Long[Pause]
    Short --> Connect
    Long --> Reset["Reset the link, drop old input"]
    Reset --> Connect
```

Rules:

- The runner must connect again after a session ends, with a pause that grows to at most **5 seconds**.
- It must end when the failure would repeat:
  - an incompatible version;
  - TLS failing **twice in a row** before any phone accepted the head unit;
  - TLS that cannot be set up;
  - an engine whose inbound limit is below **32 KiB**. This is one read and as much again for a waiting frame.
- After a failed session, and after one that the host ended itself, it must have the link reset. It must discard input that is left over. The phone may still have sent data.
  - A closed link needs no reset.
  - The first connection is treated as after a failure, because an earlier run may have left a session open.

## Service application

`App` is the `Host` of the application. It owns the screen, the speakers and the microphone. The screen is the window or, with `--ws-port`, the UI service.

A wireless run with `--usb-device` also has a `Cable`, which decides at each connection whether USB or Wi-Fi gets the phone. The times and counts below are choices of this project.

- USB gets the phone while the phone, or any phone in accessory mode, is listed on the bus.
- A wireless session looks every **1 s** and says goodbye when the phone appears.
- The Bluetooth thread is told, and neither answers nor calls the phone while USB has it.
- The phone counts as unplugged after **5 s** off the bus, so that the switch to accessory mode does not count.
- After **3** attempts with no session started, or **60 s** after the first of them, USB loses the phone until it is unplugged.
  - An attempt while the phone is off the bus does not count.
- TCP connections that waited while USB had the phone are closed.
- As a workaround ([#92](https://github.com/honghai25985/android-auto-sdk/issues/92)), leaving USB disconnects the Bluetooth of the `--bt-phone` phone once, then calls it.
  - The reason is that calling a phone that was still connected may not start Android Auto.

```mermaid
classDiagram
    direction LR
    class Host {
        <<trait>>
    }
    class Screen {
        <<trait>>
    }
    class Sound {
        +handle(event)
        +reset()
    }
    Host <|.. App
    App *-- TlsClient
    App o-- Cable : USB
    App o-- Screen : window or UI service
    App o-- Sound : speakers
    App o-- AudioInput : microphone
    Sound *-- "3" AudioOutput
    VideoOutput <|-- Screen
    TouchSource <|-- Screen
    KeySource <|-- Screen
```

Start-up reads the credentials, opens the screen and speakers, prepares the microphone and hands `App` to the runner. A missing speaker or microphone does not stop the program.

```mermaid
sequenceDiagram
    participant M as main
    participant C as run_command
    participant T as TlsClient
    participant A as App
    participant R as run
    M->>C: run_command(settings)
    C->>T: new(certificate, key)
    C->>C: media::open(pipelines)
    C->>A: new(tls, link, screen)
    C->>C: stop_on_signals and read_input (a signal or an empty line stops, words move the audio focus)
    C->>R: run(app, options, stop)
```

For each session, `engine` lists the services. It offers them only when there is a screen. During the session, the runner calls `drive` and `report`.

```mermaid
sequenceDiagram
    participant R as Runner
    participant A as App
    participant S as Screen
    participant N as Sound
    participant I as AudioInput
    participant E as Engine
    R->>A: drive(engine, now)
    A->>S: check()
    A->>I: poll()
    A->>E: send_microphone(samples)
    A->>S: poll_focus()
    A->>E: take_audio_focus(how) or return_audio_focus()
    A->>S: video_wanted()
    A->>E: set_video_focus(projected)
    A->>S: poll_touch()
    A->>E: send_touch(sample)
    A->>S: poll_key()
    A->>E: send_key(key, down) or send_rotary(steps)
    R->>A: report(Event)
    A->>S: publish(event)
    alt video event
        A->>S: restart() or push(data)
    else audio event
        A->>N: handle(event)
    else microphone event
        A->>I: start() or stop()
    end
```

The window and the UI service act on `publish` and `video_wanted`. Only the UI service acts on the screen's `poll_focus`. The application takes the video from the phone while the window shows its own screen, or while the client of the UI service shows none. The UI service also takes the video for a moment when a client asks for it, so that the phone starts the video anew.

A lost link ends a session without an event, so `App` publishes `Closed` then.

If the video falls behind (`VideoError::Full` or `Stream`), `drive` shuts the session down. After **three such sessions** in a row, `App` ends the program.

An error of the video ends the session or the program.

```mermaid
flowchart TD
    Error[Problem] --> Kind{Where?}
    Kind -->|"sink, closed window"| Program[End the program]
    Kind -->|"rest of the pipeline, or over 4 MiB waiting"| Session["End the session, restart the stream"]
    Session -->|"third in a row"| Program
```

Rules:

- The service application must read the credentials from file paths given on the command line or in its configuration.
- The service application must lower media to **0.2** of its loudness while speech plays or the phone holds the focus for lowered sound.
- After **three sessions in a row** that ended for the video, the program must end and say so. **A minute** of video without a failure must start the count again.

Error handling:

- An error of the sink, such as a closed window, must end the program.
- Another error of the video, or a backlog of video, must end only the session, so that the next one starts a new stream.
- Sessions that keep failing this way must end the program, with the reason.

In a wireless run, built with the `wireless` feature, `run_command` also listens on the given address. It offers the Bluetooth profile and starts a thread for it. `connect` then waits for the phone over TCP, unless USB has the phone.

```mermaid
flowchart LR
    Thread["Bluetooth thread"] -->|"Bootstrap frames"| Phone
    Phone -->|TCP| Connect["App::connect"]
    Connect -->|"connected, lost, goodbye"| Thread
    Window["App::report"] -->|"lost, goodbye"| Thread
```

The thread answers each phone that opens the link. It also calls the phone named with `--bt-phone`, **15 s** after the last call returned or the last exchange ended. It calls only while:

- no link exists;
- no session exists;
- USB does not have the phone.

- A lost or ended session **must** close the Bluetooth link.
- A link that the phone opens again during a session **must** stay open: no second TCP connection follows.
- After a goodbye with reason **1** (the user's choice), the phone **must** be neither called nor answered until one of these happens:
  - it has disconnected and connected again;
  - the program is restarted;
  - with `--usb-device`, the phone has been plugged in and unplugged.
- The password **must** come from a file and hold **8 to 63 bytes**. Neither it nor the phone's address **must** be printed.
- If Bluetooth fails during a run, the program **must** end and say why.

## SDL adapter

One thread makes every SDL call: it owns the window and the sound devices, reads events and runs the decoder. The handle that the session holds only sends to it and receives from it.

```mermaid
classDiagram
    direction LR
    class Sdl {
        +start()
        +display(coded, margins, decoder)
        +audio_output(rate, channels)
        +audio_input(rate)
    }
    class SdlDisplay {
        +inject(event)
    }
    class Decoder {
        <<trait>>
        +decode(data)
        +reset()
        +check()
        +waiting()
    }
    class PictureSender {
        +send(picture)
    }
    class TouchTracker {
        +handle(event)
    }
    class KeyTracker {
        +handle(name, down, now)
    }
    Sdl ..> SdlDisplay : makes
    Sdl ..> SdlAudioOutput : makes
    Sdl ..> SdlAudioInput : makes
    SdlDisplay *-- TouchTracker
    SdlDisplay *-- KeyTracker
    Decoder ..> PictureSender : gives pictures
```

Video goes to the decoder on the SDL thread. Window events come back through bounded queues.

```mermaid
sequenceDiagram
    participant A as App
    participant D as SdlDisplay
    participant S as SDL thread
    participant C as Decoder
    A->>D: push(data)
    D->>S: queue the data
    S->>C: decode(data)
    C-->>S: newest Picture
    S->>S: draw, without the margins
    S-->>D: queue PointerEvent
    A->>D: poll_touch()
    D-->>A: one TouchSample
```

Rules:

- The window must show its own screen when the service says that the phone asked for it. Only its button, or `Enter`, leads back. A new session starts with the video, and a closed one leaves that screen.
  - No tap on that screen reaches the phone.
- SDL must not take over the signals of the process.
- The window must open with the first picture or its own screen, at the size of the video without its margins, and keep that shape when resized.
- Only the newest picture waits to be drawn.
- More than **4 MiB** of video waiting counts as a backlog.
- All video that waits must go to the decoder before the next drawing, so that a slow window does not slow the decoder.
- Closing the handle must close the window and drop the decoder before it returns, waiting at most **2 seconds**.
- No call may block on the video.
- At most **256 window events** of each kind may wait. More are dropped, and then every finger is lifted or every key released.
- A new stream must reset the decoder, drop the video that waits and keep the window. A closed window must be noticed without video, also between sessions.
- A new session must start with no finger down.
- At most **ten fingers** are followed, with small numbers that stay while they touch.
- A touch that begins outside the video is ignored, and one that leaves it stays at its edge.
- Once a touchscreen is seen, the mouse pointer that follows it must not count.
- A window key is known by its X11 key symbol name.
  - A release must be held back **20 ms** and dropped if the same key is pressed again. This hides the auto-repeat of a keyboard.
  - A release without a press must be ignored.
- When a key event was dropped, or the window lost the focus, every held key must be released.
  - When the window loses the focus, every finger must be lifted too.
- A new session must start with no key held.
- Each speaker must take sound without blocking and hold about **one second** of it: half in the program and half in the device.
- The microphone must be open only between start and stop, and keep at most about a quarter of a second.
- A device that SDL stops, such as an unplugged one, must be reported.
- The SDL bindings must be behind a cargo feature that is off by default, so that the crate cross-compiles without SDL libraries.

## GStreamer adapter

The video decoder and each audio output or input own one GStreamer pipeline. `part` builds the replaceable part from its text description.

```mermaid
classDiagram
    direction LR
    class GstDecoder {
        +new(description, pictures)
        +pipeline()
    }
    class GstAudioOutput {
        +new(sink, rate, channels)
        +pipeline()
    }
    class GstAudioInput {
        +new(source)
        +pipeline()
    }
    class part {
        <<function>>
        +part(description, ends)
    }
    GstDecoder ..> part
    GstAudioOutput ..> part
    GstAudioInput ..> part
```

`GstAudioOutput` stamps each buffer with its play time, **60 ms** ahead after a gap, and drops sound that would be more than **1 second** ahead. `GstAudioInput` records only between `start` and `stop`.

The replaceable parts are the video decoder, the end of each output pipeline and the start of the microphone pipeline.

```mermaid
flowchart LR
    subgraph video["Video"]
        V1["appsrc"] --> V2["h264parse"] --> V3["decoder (replaceable)"] --> V4["convert to planar YUV"] --> V5["appsink"]
    end
    V5 --> Window["SdlDisplay"]
```

```mermaid
flowchart LR
    subgraph out["Audio output, one per stream"]
        A1["appsrc"] --> A2["convert, resample, volume"] --> A3["sink (replaceable)"]
    end
    subgraph in["Microphone"]
        M1["source (replaceable)"] --> M2["convert, resample"] --> M3["appsink"]
    end
```

Rules:

- The adapter must play each stream as it arrives, also after a pause. More than **one second** of waiting audio must be dropped.
- Each piece of video is taken as one whole picture, so that it is decoded at once.
- By default the video must be decoded in software (`avdec_h264`). A hardware decoder can hold each picture until the next one arrives; `vah264dec` of GStreamer 1.24.2 did so.
- The adapter keeps what the protocol needs: the stream parser, the audio formats, the volume and the bounds.
- The `GStreamer` bindings must be behind a cargo feature that is off by default, so that the crate cross-compiles without `GStreamer` libraries.
- A replaceable part is a `gst-launch-1.0` description. One that cannot be used must be refused.

## FFmpeg adapter

`aa-adapter-ffmpeg` uses FFmpeg 7 through the `ffmpeg-next` bindings. `FfmpegDecoder` is a decoder of the [SDL adapter](#sdl-adapter). `PulseOutput` and `PulseInput` play and record through the PulseAudio devices of `libavdevice`.

```mermaid
flowchart LR
    H264["H.264 from the phone"] --> Decoder["FfmpegDecoder"] --> Window["SdlDisplay"]
    Samples["Audio samples"] --> Output["PulseOutput"] --> Server["PulseAudio server"]
    Server --> Input["PulseInput"] --> Recorded["Microphone samples"]
```

Rules:

- The video must be decoded in software, on several threads within one picture, so that no picture is held back.
- A picture of more than **1920 by 1088** pixels must be refused before memory is allocated for it.
- A damaged stream must be an error, not a patched picture.
- A new stream must start with a new decoder, which keeps nothing of the old one.
- Each sound device has its own thread, because FFmpeg blocks while it plays and records.
- The adapter must give up on a PulseAudio server that does not answer within **2 seconds**. It must not open a device again until the program restarts.
  - Later sessions then do not wait, and at most one thread stays blocked.
- More than **one second** of waiting audio must be dropped. Closing a speaker drops what waits.
- The bindings must be behind a cargo feature that is off by default.

## USB adapter

The device logic uses three small traits, so that tests run without USB hardware.

```mermaid
classDiagram
    direction LR
    class Bus {
        <<trait>>
        +devices()
        +candidates()
        +start(id, identity)
        +open(id)
        +reset(id)
    }
    class ControlIo {
        <<trait>>
        +control_in(request, index, buf)
        +control_out(request, index, data)
    }
    class BulkIn {
        <<trait>>
        +transfer(timeout)
    }
    Bus <|.. NusbBus
    ControlIo <|.. Control
    BulkIn <|.. NusbIn
    ChunkReader o-- BulkIn
```

`open_accessory` switches the phone only when no accessory is present yet. `recover_accessory` resets an accessory before that, when the runner asks for a recovery. The runner asks after a session that failed or that the host ended, and on the first connection.

`open_any_accessory` does the same without a named phone. It asks each of `Bus::candidates` until one accepts, and counts the failures in the `Refusals` of the caller, by the device's place on the bus. It counts denied devices instead of blaming them: see `AoaError::NoPhone`. `candidates` leaves out devices by their USB class, and its default lists none.

```mermaid
sequenceDiagram
    participant A as App
    participant V as recover_accessory
    participant O as open_accessory
    participant B as NusbBus
    participant S as start_accessory
    opt after a failed or host-ended session, and on the first connection
        A->>V: recover_accessory(bus)
        V->>B: reset(accessory), then devices() until it returned
    end
    A->>O: open_accessory(bus, phone, identity)
    O->>B: devices()
    opt no accessory yet
        O->>B: start(phone, identity)
        B->>S: protocol version, strings, start
    end
    loop until it opens or times out
        O->>B: open(accessory)
    end
    B-->>O: Transport
    O-->>A: Transport
```

Rules:

- If a phone is already in accessory mode, the adapter must open it without sending setup requests.
- Opening the accessory must be tried again until it succeeds or the time limit passes.
- After a reset, an accessory that is listed counts as returned only once it was seen gone, or after **1 s**.
  - The reason is that a phone may leave the bus only shortly after the reset.
  - While no accessory is listed, a device that was not listed before ends the wait. It is taken to be the phone in its normal mode.
- A write whose length is a multiple of the packet size must be followed by a zero-length packet. Without it, a phone may not answer until the next write.

## TCP adapter and TLS

`aa_adapter_tcp::connect` returns a `Transport` whose reader and writer share one socket, which sends each write at once. The fake phone is reached this way. `aa_adapter_tcp::listen` returns a `Listener`, whose `accept` gives a `Transport` of the same kind: in a wireless session, the phone is the side that connects. It accepts any peer that reaches the address.

`TlsClient` loads the certificate and key once. Each `connect` returns a fresh TLS state for one engine.

```mermaid
classDiagram
    direction LR
    class TlsClient {
        +new(certificate_pem, key_pem)
        +connect()
    }
    class Tls {
        <<trait>>
    }
    Tls <|.. Connection
    TlsClient ..> Connection : creates
```

The connection does not verify the certificate of the phone. See [DS-07 Credentials](architecture.md#ds-07-credentials).

Rules:

- The integrator must supply the certificate and private key through the Rust API, as PEM (text encoding) data.

## Test support

Rules:

- The fake phone must work in memory or over a connection that the caller opened. It must send video and report touches, keys and knob turns, so that the window can be tried without a phone.
- Tests must generate a temporary certificate at run time.

## Related documents

- [Architecture](architecture.md): approaches and boundaries.
- [Verification](verification.md): tests and evidence.
- [Running the service application with Docker](docker.md).
- [Arguments of the service application](arguments.md).
