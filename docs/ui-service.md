# Showing Android Auto in another application

This guide explains how to run the head unit as a service and how another application on the same computer shows it: a web page, a web view inside a Qt, GTK or Flutter application, or a client of its own. It is for developers who build that application.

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
- [Need to Confirm](#need-to-confirm)
- [Related documents](#related-documents)

## Prerequisites

- The setup of [Running the service application](running.md#prerequisites), with the certificate and key.
- GStreamer, because the service plays the sound and records the microphone, see [Setup guide](setup.md).
- A phone, over USB or [Wi-Fi](wireless-setup.md).
- On the showing side, a browser or web view that decodes H.264 with WebCodecs, or your own H.264 decoder.

## Assumptions

The page was shown in Chromium 156 on a Raspberry Pi 4B with Debian 13 and a real phone over USB ([TC-953](verification.md#tc-953)).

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

In the repository root:

```bash
cargo run -p aa-service \
    --features gstreamer \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --device vvvv:pppp \
        --ws-port 8765 \
        --ws-token-file "$XDG_RUNTIME_DIR/android-auto.token"
```

`vvvv:pppp` is the USB ID of the phone, see [Running the service application](running.md). Add `wireless` to `--features` for a [wireless run](wireless-setup.md).

| Option | Meaning |
|---|---|
| `--ws-port <port>` | Port on `127.0.0.1`. It takes the place of the window, so `--gs-video-sink` and `--gs-video` cannot be used with it |
| `--ws-token-file <file>` | Where the token is written, readable by your user only. Required with `--ws-port` |

The port stays as you chose it. The token is new at every start, so your application must read the file again after the service restarts.

`--resolution` and `--screen` set the shape of the video, as for the window.

The service is ready when it prints `serving the UI on 127.0.0.1:8765; its token is in` followed by the file. It prints `ServicesAdvertised` once a phone session is up.

## Run it as a systemd service

[`android-auto.service`](android-auto.service) is a template of a systemd user unit. Its header says what to replace.

1. Build the program:

   ```bash
   cargo build --release -p aa-service \
       --features gstreamer
   ```

2. Install the program, the certificate, the key and the unit where the unit expects them. Keep the key readable by your user only.

   ```bash
   install -D target/release/aa-service ~/.local/bin/aa-service
   install -D -m 600 <certificate file> ~/.config/android-auto/cert.pem
   install -D -m 600 <key file> ~/.config/android-auto/key.pem
   install -D docs/android-auto.service ~/.config/systemd/user/android-auto.service
   ```

3. In `~/.config/systemd/user/android-auto.service`, replace `vvvv:pppp` with the USB ID of the phone.

4. Start it, and have it start at login:

   ```bash
   systemctl --user daemon-reload
   systemctl --user enable --now android-auto
   ```

5. Check it. `systemctl --user status android-auto` must show `active (running)`.

The token is then in `$XDG_RUNTIME_DIR/android-auto.token`. Read the log with `journalctl --user -u android-auto`; it names what the phone plays and who calls. `systemctl --user stop android-auto` ends the session with a goodbye to the phone.

## Try the demo page

The service serves a demo page on its own port. The page takes the token from the address after `#`, which a browser does not send to a server.

```bash
chromium "http://127.0.0.1:8765/#$(cat "$XDG_RUNTIME_DIR/android-auto.token")"
```

The page shows the video, two buttons to show and hide it, the state and the news. The token is visible to other programs of your computer while it is on a command line.

## Use the web component

[`android-auto.js`](../crates/aa-adapter-websocket/web/android-auto.js) is one JavaScript module without dependencies. Copy it into your application, so that your page also loads while the service is down and can then show `no-service`. The service serves it at `/android-auto.js` too. Give the element a size; the picture keeps its shape inside it.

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
| `show(false)`, `show(true)` | Hides the video, the news still come; shows it again |
| `focus(how)` | `lower`, `pause` or `stop` takes the audio focus for your own sound; `back` returns it. A focus not returned is taken again after a reconnect or a new session |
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
| Flutter | A third-party web view plugin on Linux; an ordinary element on the web | See the plugin |

The view must support WebCodecs with H.264, and the page must come from `127.0.0.1`, `localhost` or HTTPS, or the browser offers no WebCodecs. None of these web views was tried. Without support the component reports `unsupported`.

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

**Pictures** are binary messages. The first byte is `1` for a key picture and `0` otherwise; the rest is H.264 with start codes. A key picture carries the codec configuration in front, and the video starts with one.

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
| `guidance` | `toTurn`, `secondsToTurn`, `toDestination`, `arrival`, `secondsToArrival`; a distance has `meters`, `label`, `unit` |
| `calls` | `calls`: each with `state`, `seconds`, `number`, `name` |

**Requests** to the service:

| `type` | Fields |
|---|---|
| `touch` | `action` (`down`, `pointer-down`, `move`, `pointer-up`, `up`), `pointers`: each finger with `id`, `x`, `y` in picture pixels; `index`: which of them the action is about |
| `key` | `key` (`home`, `back`, `up`, `down`, `left`, `right`, `select`, `play-pause`, `next`, `previous`, `search`), `down` |
| `rotary` | `steps`, negative to the left |
| `show` | `video`: `false` hides it; `true` after that starts it anew with a key picture |
| `focus` | `how`: `lower`, `pause`, `stop` or `back` |

Rules for requests:

- `x`, `y`, `id`, `index` and `steps` must be whole numbers: `120.0` closes the connection.
- A touch names at most **10** fingers, each with its own `id`.
- For `up` and `pointer-up`, `pointers` still holds the finger that lifts, and `index` points at it.
- To get the screen back from `head-unit-screen`, send `show` with `false` and then with `true`. `true` alone does nothing while the video is shown.
- A focus that you took is returned when you disconnect.

The protocol code is [`protocol.rs`](../crates/aa-adapter-websocket/src/protocol.rs).

## Need to Confirm

1. Whether Qt WebEngine, WebKitGTK or a Flutter web view plays the video. Distributions may build them without H.264. Load the demo page in each.
2. Whether a page of your own, of another origin, can use the component and connect. Only the demo page of the service was tried. Try the HTML above from your own server.
3. Firefox did not decode the video of one phone on an x86_64 computer in an early trial, although it played other H.264. On a Raspberry Pi 4B, Firefox ESR 153 showed the video of a phone. Try your browser with your phone.
4. The demo page on x86_64 with a real phone was not checked with this version ([TC-952](verification.md#tc-952)).
5. Whether the steps of [Run it as a systemd service](#run-it-as-a-systemd-service) work as written. The unit ran on a Raspberry Pi with the paths of the source checkout, not from `~/.local/bin`, and was not enabled at login.
6. What the page does when the browser takes the decoder from a tab in the background. Leave the tab hidden for a long time and return.

## Related documents

- [Running the service application](running.md)
- [Wireless setup](wireless-setup.md)
- [Design](design.md)
