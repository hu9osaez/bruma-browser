// Smallest possible stand-ins for the Chrome APIs WebKit lacks. They answer, they do not do the work.
// Purpose: find out whether a missing API is the only thing that stops an extension from starting.
(() => {
  const ev = () => ({ addListener() {}, removeListener() {}, hasListener: () => false });
  const ok = v => (...a) => { const f = a.at(-1); if (typeof f === 'function') f(v); return Promise.resolve(v); };
  const add = (n, o) => { try { if (!chrome[n]) Object.defineProperty(chrome, n, { value: o, configurable: true }); else for (const k in o) if (!(k in chrome[n])) try { Object.defineProperty(chrome[n], k, { value: o[k], configurable: true }); } catch {} } catch {} };
  add('notifications', { create: ok(''), clear: ok(true), onClicked: ev(), onClosed: ev(), onButtonClicked: ev() });
  add('offscreen', { createDocument: ok(), closeDocument: ok(), hasDocument: ok(false), Reason: {} });
  add('sidePanel', { open: ok(), setOptions: ok(), setPanelBehavior: ok() });
  add('downloads', { download: ok(0), search: ok([]), cancel: ok(), onChanged: ev() });
  add('userScripts', { register: ok(), unregister: ok(), getScripts: ok([]), configureWorld: ok(), update: ok() });
  add('idle', { queryState: ok('active'), setDetectionInterval() {}, onStateChanged: ev() });
  add('management', { getSelf: ok({ installType: 'normal' }) });
  add('privacy', { services: {}, network: {}, websites: {} });
  add('runtime', { getContexts: ok([]), onUpdateAvailable: ev() });
  add('storage', { managed: { get: ok({}), onChanged: ev() } });
})();
