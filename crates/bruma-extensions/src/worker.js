// What is different in the service worker of an extension. It runs after `compat.js`.

// Chrome has no getViews in a worker. WebKit does, and it crashes when the worker reads anything of a view.
// Its objects ignore a new value for what they have, so `chrome` has to be another one. `browser` stays, because WebKit
// finds the listeners through it.
if (globalThis.chrome?.extension) {
  const change = (object, name, value) => new Proxy(object, {
    get(target, key) {
      const found = key === name ? value : Reflect.get(target, key);
      return typeof found === 'function' ? found.bind(target) : found;
    },
  });
  globalThis.chrome = change(chrome, 'extension', change(chrome.extension, 'getViews', () => []));
}

// WebKit runs this worker on the main thread, and there a WebSocket waits for itself forever.
// This one says that the connection failed, which every extension has to expect.
globalThis.WebSocket = class WebSocket extends EventTarget {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSING = 2;
  static CLOSED = 3;
  CONNECTING = 0;
  OPEN = 1;
  CLOSING = 2;
  CLOSED = 3;
  readyState = 0;
  bufferedAmount = 0;
  extensions = '';
  protocol = '';
  binaryType = 'blob';
  onopen = null;
  onmessage = null;
  onerror = null;
  onclose = null;

  constructor(url) {
    super();
    this.url = String(url);
    setTimeout(() => this.#end(true));
  }

  #end(failed) {
    if (this.readyState === 3) return;
    this.readyState = 3;
    const tell = event => {
      this[`on${event.type}`]?.(event);
      this.dispatchEvent(event);
    };
    if (failed) tell(new Event('error'));
    tell(Object.assign(new Event('close'), { code: 1006, reason: '', wasClean: false }));
  }

  send() {
    if (this.readyState === 0) throw new DOMException('Still connecting', 'InvalidStateError');
  }

  close() {
    setTimeout(() => this.#end(false));
  }
};
