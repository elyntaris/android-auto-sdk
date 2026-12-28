/**
 * @file Web component of the Android Auto service.
 *
 * Responsibilities: connects to the service, draws the phone's video in an
 * element, sends its touches and keys, passes the news on, and reconnects.
 *
 * Does not own: the service (see `aa-adapter-websocket`), or how the application
 * reads the token file.
 *
 * Dependencies: WebSocket and WebCodecs of the browser.
 *
 * Constraints: a browser decodes with WebCodecs only on a page from HTTPS or
 * from this machine. Sound and microphone stay with the service.
 */

/** Version of the messages, as the service knows it. */
const PROTOCOL_VERSION = 1;
/** First byte of a picture message that starts the video. */
const KEY_PICTURE = 1;
/** Close code of a client that another has replaced. */
const REPLACED = 4000;
/** Pause before the service is tried again, in ms. */
const RETRY_MS = 2000;
/** Most fingers the service takes in one touch. */
const MAX_FINGERS = 10;
/** Bits of an H.264 NAL unit header that hold its type (ITU-T H.264, 7.3.1). */
const NAL_TYPE_MASK = 0x1f;
/** NAL unit type of a sequence parameter set (ITU-T H.264, table 7-1). */
const NAL_SEQUENCE_PARAMETER_SET = 7;
/** Pictures after which an earlier decoder error is forgotten. */
const HEALTHY_PICTURES = 100;
/** Head unit key of each key of the keyboard. */
const KEYS = {
  Home: 'home', Escape: 'back', Enter: 'select', ' ': 'play-pause',
  ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right',
  n: 'next', p: 'previous', m: 'search',
};
/** Knob steps of each key that turns it. */
const KNOB = { '[': -1, ']': 1 };

/**
 * Returns the WebCodecs name of the H.264 stream that `data` configures, or
 * `null` if it holds no sequence parameter set.
 */
function codec(data) {
  for (let i = 0; i + 6 < data.length; i++) {
    if (data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 1 &&
        (data[i + 3] & NAL_TYPE_MASK) === NAL_SEQUENCE_PARAMETER_SET) {
      // Profile, constraints and level.
      const hex = [4, 5, 6].map(o => data[i + o].toString(16).padStart(2, '0')).join('');
      // Some browsers refuse a baseline stream that does not say it is the
      // constrained kind, which phones send.
      return 'avc1.' + hex.replace(/^4280/, '42e0');
    }
  }
  return null;
}

/**
 * Returns a decoder that draws pictures on `canvas`, without the margins
 * around the picture, which is as large as the canvas.
 *
 * @param {HTMLCanvasElement} canvas
 * @param {(error: ?DOMException) => void} failed Called when decoding fails;
 *   `null` means that this browser cannot decode the stream at all.
 * @returns {{push: Function, stop: Function, healthy: Function}} `push` takes a
 *   picture message, `stop` drops the decoder, so that only a key picture
 *   starts it again, and `healthy` tells whether it has drawn for a while.
 */
function videoOn(canvas, failed) {
  const context = canvas.getContext('2d');
  let decoder = null;
  let pictures = 0;
  let shown = 0;

  /** Draws one decoded frame and frees it. */
  const draw = frame => {
    const left = (frame.displayWidth - canvas.width) / 2;
    const top = (frame.displayHeight - canvas.height) / 2;
    context.drawImage(frame, left, top, canvas.width, canvas.height, 0, 0,
      canvas.width, canvas.height);
    frame.close();
    shown++;
  };
  /** Drops the decoder and clears the picture. */
  const stop = () => {
    if (decoder && decoder.state !== 'closed') decoder.close();
    decoder = null;
    context.clearRect(0, 0, canvas.width, canvas.height);
  };
  /** Configures a decoder from the key picture `data`, if it says how. */
  const start = data => {
    const name = codec(data);
    if (!name) return;
    decoder = new VideoDecoder({ output: draw, error: failed });
    shown = 0;
    try {
      decoder.configure({ codec: name, optimizeForLatency: true });
    } catch {
      failed(null);
    }
  };
  /** Decodes the picture of one binary message. */
  const push = message => {
    const key = message[0] === KEY_PICTURE;
    const data = message.subarray(1);
    if (key && !decoder) start(data);
    if (!decoder || decoder.state !== 'configured') return;
    try {
      // Only the order of the times matters, as each is drawn at once.
      decoder.decode(new EncodedVideoChunk({
        type: key ? 'key' : 'delta', timestamp: pictures++, data,
      }));
    } catch (error) {
      failed(error);
    }
  };
  return { push, stop, healthy: () => shown >= HEALTHY_PICTURES };
}

/**
 * Sends the touches and pointer presses on `canvas`, in pixels of the picture.
 *
 * @param {HTMLCanvasElement} canvas Shows the picture with `object-fit:contain`.
 * @param {(message: object) => void} send
 * @returns {Function} Forgets the fingers, for a new connection.
 */
function watchTouches(canvas, send) {
  /** Fingers down: the browser's pointer id to what is sent for it. */
  const fingers = new Map();

  /** Returns where on the picture `event` is, or `null` if nothing is shown. */
  const place = event => {
    const box = canvas.getBoundingClientRect();
    const scale = Math.min(box.width / canvas.width, box.height / canvas.height);
    if (!(scale > 0)) return null;
    const x = Math.round((event.clientX - box.left - (box.width - canvas.width * scale) / 2) / scale);
    const y = Math.round((event.clientY - box.top - (box.height - canvas.height * scale) / 2) / scale);
    return { x, y, inside: x >= 0 && y >= 0 && x < canvas.width && y < canvas.height };
  };
  /** Sends every finger down, naming the one that `action` is about. */
  const touch = (action, pointerId) => {
    const pointers = [...fingers.values()];
    const index = pointers.indexOf(fingers.get(pointerId));
    send({ type: 'touch', action, index, pointers });
  };
  /** Returns the lowest finger number not in use: phones expect small ones. */
  const freeId = () => {
    const used = new Set([...fingers.values()].map(finger => finger.id));
    let id = 0;
    while (used.has(id)) id++;
    return id;
  };
  /** Ends the finger of `event`, if it is one that is down. */
  const lift = event => {
    if (!fingers.has(event.pointerId)) return;
    touch(fingers.size === 1 ? 'up' : 'pointer-up', event.pointerId);
    fingers.delete(event.pointerId);
  };

  canvas.addEventListener('pointerdown', event => {
    const at = place(event);
    canvas.focus();
    if (!at || !at.inside || fingers.size >= MAX_FINGERS) return;
    canvas.setPointerCapture(event.pointerId);
    fingers.set(event.pointerId, { id: freeId(), x: at.x, y: at.y });
    touch(fingers.size === 1 ? 'down' : 'pointer-down', event.pointerId);
  });
  canvas.addEventListener('pointermove', event => {
    const finger = fingers.get(event.pointerId);
    const at = finger && place(event);
    if (!at) return;
    Object.assign(finger, { x: at.x, y: at.y });
    touch('move', event.pointerId);
  });
  // The capture is also lost when the element goes away under a finger.
  for (const end of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    canvas.addEventListener(end, lift);
  }
  // A long press would open the browser's menu over the picture.
  canvas.addEventListener('contextmenu', event => event.preventDefault());
  return () => fingers.clear();
}

/**
 * Sends the keys typed while `canvas` has the focus.
 *
 * @param {HTMLCanvasElement} canvas Must be focusable.
 * @param {(message: object) => void} send
 */
function watchKeys(canvas, send) {
  /** Keys down: the physical key to the head unit key it pressed. */
  const down = new Map();
  /** Releases the head unit key that the physical key `code` pressed. */
  const release = code => {
    const key = down.get(code);
    if (down.delete(code)) send({ type: 'key', key, down: false });
  };
  canvas.addEventListener('keydown', event => {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const key = KEYS[event.key];
    const steps = KNOB[event.key];
    if (!key && !steps) return;
    event.preventDefault();
    if (steps) send({ type: 'rotary', steps });
    if (!key || event.repeat) return;
    down.set(event.code, key);
    send({ type: 'key', key, down: true });
  });
  // By the physical key: with Shift held meanwhile, `key` is another one.
  canvas.addEventListener('keyup', event => release(event.code));
  canvas.addEventListener('blur', () => [...down.keys()].forEach(release));
}

/**
 * Keeps a connection to the service, trying again until it is closed or
 * another client replaces it.
 *
 * @param {object} options
 * @param {string} options.url Address of the service.
 * @param {string|Function} options.token The token, or what returns it, also as
 *   a promise; asked at each attempt.
 * @param {(data: string|ArrayBuffer) => void} options.received Each message.
 * @param {(replaced: boolean) => void} options.gone Each end of a connection.
 * @returns {{send: Function, renew: Function, close: Function}} `send` drops the
 *   message while there is no connection that has named the token; `renew` connects anew.
 */
function link({ url, token, received, gone }) {
  let socket = null;
  /** The socket that has named the token, which must be its first message. */
  let greeted = null;
  let retry = 0;
  let closed = false;

  /** Opens a socket and names the token on it. */
  const connect = () => {
    socket = new WebSocket(url);
    socket.binaryType = 'arraybuffer';
    socket.onopen = async () => {
      const opened = socket;
      const secret = typeof token === 'function' ? await token() : token;
      if (opened.readyState !== WebSocket.OPEN) return;
      opened.send(JSON.stringify({ type: 'hello', version: PROTOCOL_VERSION, token: secret }));
      greeted = opened;
    };
    socket.onmessage = event => received(event.data);
    socket.onclose = event => {
      if (closed) return;
      const replaced = event.code === REPLACED;
      // Coming back would take the connection from the one that replaced this.
      // Set first: the handler of `gone` may close.
      if (!replaced) retry = setTimeout(connect, RETRY_MS);
      gone(replaced);
    };
  };
  connect();

  return {
    send(message) {
      if (greeted === socket && socket.readyState === WebSocket.OPEN) {
        socket.send(JSON.stringify(message));
      }
    },
    renew() {
      socket.close();
    },
    close() {
      closed = true;
      clearTimeout(retry);
      socket.close();
    },
  };
}

/** Returns a focusable canvas that fills `element`. */
function canvasIn(element) {
  const canvas = document.createElement('canvas');
  canvas.tabIndex = 0;
  canvas.style.cssText = 'display:block;width:100%;height:100%;object-fit:contain;touch-action:none';
  element.append(canvas);
  return canvas;
}

/**
 * Shows the Android Auto of a service in `element`, which should have a size.
 *
 * @param {HTMLElement} element Gets a canvas that fills it.
 * @param {object} options
 * @param {string} options.url Address of the service, `ws://127.0.0.1:<port>`.
 * @param {string|Function} options.token What the service wrote to its token
 *   file, or a function that returns it, also as a promise. The service writes
 *   a new one at each start, so only a function survives a restart of it.
 * @returns {{on: Function, show: Function, focus: Function, close: Function}}
 *   `on(name, handler)` takes `state`, `playback`, `track`, `navigation`,
 *   `turn`, `guidance` or `calls`. The handler of `state` gets one of
 *   `no-service`, `waiting`, `connected`, `head-unit-screen`, `replaced` and
 *   `unsupported`; the others get the message of the service.
 *   `show(visible)` shows or hides the video. `focus(how)` takes the audio
 *   focus with `lower`, `pause` or `stop` and returns it with `back`; a focus
 *   not returned is taken again after a reconnect.
 *   `close()` ends the connection and removes the canvas.
 *
 * Satisfies: F-19
 */
export function connectAndroidAuto(element, { url, token }) {
  const canvas = canvasIn(element);
  const handlers = {};
  let visible = true;
  let supported = 'VideoDecoder' in window;
  let failures = 0;
  let state = '';
  /** The audio focus the application holds, which the service returns when a
   * connection or a session ends. */
  let taken = null;
  let inSession = false;

  /** Calls the handlers of `name`. */
  const tell = (name, value) => (handlers[name] || []).forEach(handler => handler(value));
  /** Tells the state, once for each change. */
  const setState = next => {
    if (next !== state) tell('state', (state = next));
  };
  /** Stops asking for video that cannot be decoded; the news still come. */
  const giveUp = () => {
    supported = false;
    video.stop();
    service.send({ type: 'show', video: false });
    setState('unsupported');
  };
  /** Connects anew for a new start of the video, or gives up. */
  const failed = error => {
    if (!error) return giveUp();
    // A browser takes a decoder back from a page in the background: no fault.
    if (error.name !== 'QuotaExceededError') {
      failures = video.healthy() ? 1 : failures + 1;
    }
    video.stop();
    if (failures > 1) giveUp();
    else service.renew();
  };
  /** Takes one message of the service: a picture or news. */
  const received = data => {
    if (typeof data !== 'string') {
      if (supported && visible) video.push(new Uint8Array(data));
      return;
    }
    const message = JSON.parse(data);
    if (message.type === 'hello') {
      canvas.width = message.width;
      canvas.height = message.height;
      if (!supported) giveUp();
      else if (!visible) service.send({ type: 'show', video: false });
    } else if (message.type === 'state') {
      if (message.state === 'waiting') video.stop();
      else if (!inSession && taken) service.send({ type: 'focus', how: taken });
      inSession = message.state !== 'waiting';
      if (supported) setState(message.state);
    } else {
      tell(message.type, message);
    }
  };
  /** Forgets what belonged to the connection that ended. */
  const gone = replaced => {
    video.stop();
    forgetFingers();
    inSession = false;
    if (replaced) setState('replaced');
    else if (supported) setState('no-service');
  };

  const video = videoOn(canvas, failed);
  const service = link({ url, token, received, gone });
  const forgetFingers = watchTouches(canvas, service.send);
  watchKeys(canvas, service.send);

  return {
    on(name, handler) {
      (handlers[name] ||= []).push(handler);
      if (name === 'state' && state) handler(state);
    },
    show(next) {
      // Hiding first makes the service ask the phone for the screen again.
      if (next && state === 'head-unit-screen') service.send({ type: 'show', video: false });
      visible = next;
      canvas.style.visibility = next ? 'visible' : 'hidden';
      if (!next) video.stop();
      service.send({ type: 'show', video: next && supported });
    },
    focus(how) {
      taken = how === 'back' ? null : how;
      service.send({ type: 'focus', how });
    },
    close() {
      service.close();
      video.stop();
      canvas.remove();
    },
  };
}
