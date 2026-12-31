# Showing Android Auto in another application

This guide explains how to run the head unit as a service and how another application on the same computer shows it. That application can be:

- a web page;
- a web view inside a Qt, GTK or Flutter application;
- a client of its own.

This guide is for developers who build that application.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [How it works](#how-it-works)
- [Start the service](#start-the-service)
- [Run it as a systemd service](#run-it-as-a-systemd-service)
- [Try the demo page](#try-the-demo-page)
- [Use the web component](#use-the-web-component)
- [Use a web view](#use-a-web-view)
- [Write a client of your own](#write-a-client-of-your-own)
- [Related documents](#related-documents)

## Prerequisites

- Your certificate and private key.
- The [Docker image](docker.md#build-the-image) or a [native build](native-build.md).
- A sound device and a microphone, because the service plays and records. The Docker image needs a PulseAudio or PipeWire sound server.
- For a native build, SDL2 and GStreamer, or SDL2 and FFmpeg for `--media ffmpeg`. The image holds them.
- A phone, over USB or [Wi-Fi](wireless-setup.md).
- On the showing side, a browser or web view that decodes H.264 with WebCodecs, or your own H.264 decoder.

## Assumptions

The examples need Linux with systemd. The command for the demo page uses the Chromium browser.

## How it works

The service holds the session with the phone. Your application connects to it over a WebSocket, gets the video and the news about the session, and sends touches and keys back. Sound and microphone stay with the service, so music goes on when your application closes. If your application had taken the audio focus, the service returns it.

```mermaid
flowchart LR
    Phone[Android phone] <-->|USB or Wi-Fi| Service[aa-service]
    Service <-->|"WebSocket on 127.0.0.1"| App[Your application]
    Service --> Speakers[Speakers and microphone]
```

- The service accepts connections from the same computer only.
- A client must send a secret, the token, first.
- One client at a time is served. A new one replaces the old one.
- While no client shows the video, the phone does not send it.

## Start the service

Start the service from the Docker image or from a native build. [Arguments of the service application](arguments.md) explains every argument.

In both commands, `vvvv:pppp` is the USB ID of the phone. Leave out `--usb-device` to take [whichever phone is on USB](docker.md#run-with-any-phone).

> [!TIP]
> For a wireless run, see [Wireless setup](wireless-setup.md#run-the-application).

### With Docker

Put `cert.pem` and `key.pem` in a directory of your own, outside the repository. Replace `<directory>` with its full path.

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

The token is then in `<directory>/token`. [Start a container](docker.md#start-a-container) explains the Docker options. The host needs the [USB access rule](usb-setup.md#allow-access-to-the-phone).

Not verified with a phone:

- in a container, the UI service with GStreamer, or on x86_64 ([issue #121](https://github.com/honghai25985/android-auto-sdk/issues/121));
- the UI service's microphone, voice requests, navigation prompts and system sounds ([issue #141](https://github.com/honghai25985/android-auto-sdk/issues/141)).

### From a native build

In the repository root:

```bash
cargo run -p aa-service \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --usb-device vvvv:pppp \
        --ws-port 8765 \
        --ws-token-file "$XDG_RUNTIME_DIR/android-auto.token"
```

### Port and token

`--ws-port` is the port on `127.0.0.1`. It takes the place of the window. `--ws-token-file` is where the service writes the token, readable by your user only.

The port stays as you chose it. The token is new at every start, so your application must read the file again after the service restarts.

`--video-size` and `--screen` set the shape of the video, as for the window.

### Check that it started

The service is ready when it prints `serving the UI on 127.0.0.1:8765; its token is in` followed by the file. It prints `ServicesAdvertised` once a phone session is up.

## Run it as a systemd service

The unit below runs a native build.

[`android-auto.service`](../setup/android-auto.service) is a template of a systemd user unit. Its header says what to replace.

1. Build the program:

   ```bash
   cargo build --release -p aa-service
   ```

2. Install the program, the certificate, the key and the unit where the unit expects them. Keep the key readable by your user only.

   ```bash
   install -D target/release/aa-service ~/.local/bin/aa-service
   install -D -m 600 <certificate file> ~/.config/android-auto/cert.pem
   install -D -m 600 <key file> ~/.config/android-auto/key.pem
   install -D setup/android-auto.service ~/.config/systemd/user/android-auto.service
   ```

3. In `~/.config/systemd/user/android-auto.service`, replace `vvvv:pppp` with the USB ID of the phone.

4. Start it, and have it start at login:

   ```bash
   systemctl --user daemon-reload
   systemctl --user enable --now android-auto
   ```

5. Check it. `systemctl --user status android-auto` must show `active (running)`. After an error, such as a wrong path, it shows `activating (auto-restart)` and tries again every **5 s**.

The token is then in `$XDG_RUNTIME_DIR/android-auto.token`. Read the log with `journalctl --user -u android-auto`. It names what the phone plays and who calls.

`systemctl --user stop android-auto` ends the session with a goodbye to the phone.

## Try the demo page

The service serves a demo page on its own port. The page takes the token from the address after `#`, which a browser does not send to a server.

```bash
chromium "http://127.0.0.1:8765/#$(cat "$XDG_RUNTIME_DIR/android-auto.token")"
```

> [!TIP]
> With Docker, read `<directory>/token` instead.

The page shows the video, two buttons to show and hide it, the state and the news. When the phone asks for your screen, the page shows its own, with one button that goes back.

The token is visible to other programs of your computer while it is on a command line.

## Use the web component

[`android-auto.js`](../crates/aa-adapter-websocket/web/android-auto.js) is one JavaScript module without dependencies. Copy it into your application, so that your page also loads while the service is down and can then show `no-service`. The service serves it at `/android-auto.js` too.

Give the element a size. The picture keeps its shape inside it.

```html
<div id="screen" style="width: 100%; height: 480px"></div>
<script type="module">
  import { connectAndroidAuto } from './android-auto.js';

  const aa = connectAndroidAuto(document.getElementById('screen'), {
    url: 'ws://127.0.0.1:8765',
    // Called at each attempt. readToken is yours: a page cannot read files.
    token: () => readToken(),
  });
  aa.on('state', state => console.log(state));
  aa.on('track', track => console.log(track.title, track.artist));
</script>
```

| Call | Effect |
|---|---|
| `on(name, handler)` | `state`, `playback`, `track`, `navigation`, `turn`, `guidance` or `calls` |
| `show(false)`, `show(true)` | Hides the video (the news still come) or shows it again |
| `focus(how)` | `lower`, `pause` or `stop` takes the audio focus for your own sound, and `back` returns it. A focus not returned is taken again after a reconnect or a new session |
| `close()` | Ends the connection and removes the picture |

`token` may also be a string. The component then cannot reconnect after a restart of the service.

| `state` | Meaning | What your application should do |
|---|---|---|
| `no-service` | The service cannot be reached, or refused the token. The component tries again | Nothing |
| `waiting` | No phone session | Show that no phone is connected |
| `connected` | A phone session is up | Show the picture |
| `head-unit-screen` | The phone asks for your own screen, such as from its exit button | Show your screen. To return, call `show(true)` |
| `replaced` | Another client took over. The component stays disconnected | `close()` and create a new one to take it back |
| `unsupported` | This browser cannot decode the video. The news still come | Tell the user |

Touches with up to **10** fingers are sent. While the picture has the keyboard focus, these keys are sent:

| Key | Head unit |
|---|---|
| Arrow keys, `Enter`, `Escape`, `Home` | Up, down, left, right, select, back, home |
| Space, `n`, `p`, `m` | Play or pause, next, previous, voice search |
| `[`, `]` | Turn the knob |

## Use a web view

An application in another language can show the demo page, or a page of its own with the component, in a web view. The application reads the token file and passes it on.

| Toolkit | Web view | Load the page with |
|---|---|---|
| Qt | Qt WebEngine | `QWebEngineView::load` |
| GTK | WebKitGTK | `webkit_web_view_load_uri` |
| Flutter | A third-party web view plugin on Linux, or an ordinary element on the web | See the plugin |

The view must support WebCodecs with H.264, and the page must come from `127.0.0.1`, `localhost` or HTTPS, or the browser offers no WebCodecs. Not verified: that any of these web views plays the video. See [issue #110](https://github.com/honghai25985/android-auto-sdk/issues/110). Without support the component reports `unsupported`.

## Write a client of your own

A client in any language can talk to the service. The messages are version **1**. The diagram shows their order on one connection.

```mermaid
sequenceDiagram
    participant C as Client
    participant S as Service
    C->>S: WebSocket to ws://127.0.0.1:8765
    C->>S: hello with the token
    S->>C: hello with the picture size
    S->>C: state and the latest news
    S->>C: pictures, news
    C->>S: touch, key, show, focus
```

The first message must be the token, within **5 seconds**:

```json
{"type": "hello", "version": 1, "token": "<content of the token file>"}
```

The service closes the connection on a wrong token, a message it does not know, or one over **64 KiB**. A client that does not read is disconnected. A replaced client gets the close code **4000** and should not connect again by itself.

**Pictures** are binary messages. The first byte is `1` for a key picture and `0` otherwise. The rest is H.264 with start codes. A key picture carries the codec configuration in front, and the video starts with one.

Pictures have the full size of the video. If `--screen` gives it another shape, the picture announced in `hello` is in the middle: crop the margins equally on both sides.

**News** from the service are text messages in JSON. Fields that the phone did not send may be empty or `null`.

| `type` | Fields |
|---|---|
| `hello` | `version`, `width`, `height` |
| `state` | `state`: `waiting`, `connected` or `head-unit-screen` |
| `playback` | `state` (`stopped`, `playing`, `paused`, `unknown`), `source`, `positionS` |
| `track` | `title`, `artist`, `album` |
| `navigation` | `active` |
| `turn` | `maneuver`, `instruction`, `roads` |
| `guidance` | `toTurn`, `secondsToTurn`, `toDestination`, `arrival`, `secondsToArrival`. A distance has `meters`, `label`, `unit` |
| `calls` | `calls`: each with `state`, `seconds`, `number`, `name` |

**Requests** to the service:

| `type` | Fields |
|---|---|
| `touch` | `action` (`down`, `pointer-down`, `move`, `pointer-up`, `up`), `pointers`: each finger with `id`, `x`, `y` in picture pixels, and `index`: which of them the action is about |
| `key` | `key` (`home`, `back`, `up`, `down`, `left`, `right`, `select`, `play-pause`, `next`, `previous`, `search`), `down` |
| `rotary` | `steps`, negative to the left |
| `show` | `video`: `false` hides it, and `true` after that starts it anew with a key picture |
| `focus` | `how`: `lower`, `pause`, `stop` or `back` |

Rules for requests:

- `x`, `y`, `id`, `index` and `steps` must be whole numbers: `120.0` closes the connection.
- A touch names at most **10** fingers, each with its own `id`.
- For `up` and `pointer-up`, `pointers` still holds the finger that lifts, and `index` points at it.
- To get the screen back from `head-unit-screen`, send `show` with `false` and then with `true`. `true` alone does nothing while the video is shown.
- A focus that you took is returned when you disconnect.

The protocol code is [`protocol.rs`](../crates/aa-adapter-websocket/src/protocol.rs).

## Related documents

- [Running the service application with Docker](docker.md)
- [Arguments of the service application](arguments.md)
- [Wireless setup](wireless-setup.md)
- [Design](design.md)
