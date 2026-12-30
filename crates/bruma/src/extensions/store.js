// What the pages of the Chrome Web Store look for in Chrome to install an extension. `store.rs` calls it with the origin of
// the store, in the world of the page. `store_bridge.js` takes what it asks to Bruma, where the checks are.
origin => {
  if (location.origin !== origin) return;
  const waiting = new Map();
  let last = 0;
  document.addEventListener('bruma-store-answer', ({ detail }) => {
    const { number, value, error } = JSON.parse(detail);
    waiting.get(number)?.({ value, error });
    waiting.delete(number);
  });
  const ask = (call, id) => new Promise(answer => {
    waiting.set(++last, answer);
    const detail = JSON.stringify({ number: last, call, id });
    document.dispatchEvent(new CustomEvent('bruma-store-ask', { detail }));
  });

  const chrome = window.chrome ??= {};
  const runtime = chrome.runtime ??= {};
  // As in Chrome, `lastError` is there only while the callback runs.
  const call = (callback, { value, error }) => {
    if (error !== undefined && error !== null) Object.defineProperty(runtime, 'lastError', { value: { message: error }, configurable: true });
    try { callback(value); } finally { delete runtime.lastError; }
  };
  const method = run => (...given) => {
    const callback = typeof given.at(-1) === 'function' ? given.pop() : undefined;
    const answer = run(...given);
    if (callback) return void answer.then(answer => call(callback, answer));
    return answer.then(({ value, error }) => { if (error !== undefined && error !== null) throw Error(error); return value; });
  };
  const event = () => {
    const listeners = new Set();
    return {
      tell: what => listeners.forEach(listener => listener(what)),
      api: { addListener: listener => void listeners.add(listener), removeListener: listener => void listeners.delete(listener), hasListener: listener => listeners.has(listener) },
    };
  };

  const installed = event(), uninstalled = event();
  document.addEventListener('bruma-store-change', ({ detail }) => {
    const { extension, id } = JSON.parse(detail);
    if (extension) installed.tell(extension); else uninstalled.tell(id);
  });
  chrome.webstorePrivate = {
    isInIncognitoMode: method(() => ask('isPrivate')),
    getExtensionStatus: method(id => ask('status', id)),
    beginInstallWithManifest3: method(async ({ id }) => {
      const { value, error } = await ask('install', id);
      if (error !== undefined && error !== null) return { value: 'unknown_error', error };
      return value.reason == null ? { value: value.result } : { value: value.result, error: value.reason };
    }),
    completeInstall: method(id => ask('complete', id)),
  };
  chrome.management = {
    getAll: method(() => ask('all')),
    uninstall: method(id => ask('remove', id)),
    onInstalled: installed.api,
    onUninstalled: uninstalled.api,
  };
}
