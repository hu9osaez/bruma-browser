// What WebKit does not have and Bruma does for the extensions. It runs after `compat.js`, and `bridge.rs` answers.
// WebKit lets an extension send messages to its app, and nothing else gets out of a worker.
if (globalThis.chrome?.runtime?.sendNativeMessage) {
  const { runtime } = chrome, kept = globalThis[Symbol.for('bruma.kept')];
  const manifest = runtime.getManifest(), has = name => manifest.permissions?.includes(name);
  const send = runtime.sendNativeMessage.bind(runtime);
  const ask = async (call, details) => {
    const { error, value } = JSON.parse(await send('app.bruma', JSON.stringify({ call, ...details })));
    if (error) throw Error(error);
    return value;
  };
  /** As in Chrome, the last argument can be a function that gets the answer. */
  const callable = act => async (...given) => {
    const answer = typeof given.at(-1) === 'function' && given.pop();
    if (!answer) return act(...given);
    // WebKit lets nobody else write `runtime.lastError`.
    answer(await act(...given).catch(error => console.error(error)));
  };
  const names = (...all) => Object.freeze(Object.fromEntries(all.map(name => [name.toUpperCase().replaceAll('-', '_'), name])));

  if (has('notifications')) {
    const events = {};
    for (const name of ['onClicked', 'onButtonClicked', 'onClosed', 'onPermissionLevelChanged', 'onShowSettings']) {
      const all = new Set();
      events[name] = {
        addListener: listener => { all.add(listener); },
        removeListener: listener => { all.delete(listener); },
        hasListener: listener => all.has(listener),
        hasListeners: () => all.size > 0,
        dispatch: given => all.forEach(listener => { try { listener(...given); } catch (error) { reportError(error); } }),
      };
    }
    let last = 0;
    const tell = news => {
      for (const { number, name, given } of news) {
        if (number > last) events[last = number, name].dispatch(given);
      }
    };
    // Bruma starts the background before it says anything, and then what happened waits there.
    const background = manifest.background?.page ?? '_generated_background_page.html';
    const isBackground = !globalThis.document || location.href === runtime.getURL(background);
    // Before its script has run, the background would not hear them.
    let take = () => {};
    const isReady = () => { (take = () => ask('events').then(tell))(); };
    if (!globalThis.document) globalThis[Symbol.for('bruma.ready')] = isReady;
    else if (isBackground) addEventListener('load', isReady);
    const channel = new BroadcastChannel('bruma.events');
    channel.onmessage = ({ data }) => { isBackground ? take() : tell(data); };
    kept.push(channel);

    const details = options => {
      const { iconUrl } = options ?? {};
      return { options: iconUrl ? { ...options, iconUrl: new URL(iconUrl, runtime.getURL('/')).href } : options };
    };
    chrome.notifications = {
      TemplateType: names('basic', 'image', 'list', 'progress'),
      PermissionLevel: names('granted', 'denied'),
      create: callable(async (id, options) => {
        if (typeof id !== 'string') [id, options] = ['', id ?? options];
        id ||= crypto.randomUUID();
        await ask('notifications.create', { id, ...details(options) });
        return id;
      }),
      update: callable((id, options) => ask('notifications.update', { id, ...details(options) })),
      clear: callable(id => ask('notifications.clear', { id })),
      getAll: callable(() => ask('notifications.getAll')),
      getPermissionLevel: callable(() => ask('notifications.getPermissionLevel')),
      ...events,
    };
  }

  if (has('offscreen')) {
    chrome.offscreen = {
      Reason: Object.freeze(Object.fromEntries(['TESTING', 'AUDIO_PLAYBACK', 'IFRAME_SCRIPTING', 'DOM_SCRAPING', 'BLOBS',
        'DOM_PARSER', 'USER_MEDIA', 'DISPLAY_MEDIA', 'WEB_RTC', 'CLIPBOARD', 'LOCAL_STORAGE', 'WORKERS', 'BATTERY_STATUS',
        'MATCH_MEDIA', 'GEOLOCATION'].map(name => [name, name]))),
      createDocument: callable(({ url }) => ask('offscreen.createDocument', { url: new URL(url, runtime.getURL('/')).href })),
      closeDocument: callable(() => ask('offscreen.closeDocument')),
      hasDocument: callable(() => ask('offscreen.hasDocument')),
    };
  }

  if (!runtime.getContexts) {
    runtime.ContextType = names('TAB', 'POPUP', 'BACKGROUND', 'OFFSCREEN_DOCUMENT');
    runtime.getContexts = callable(async (filter = {}) => {
      const origin = location.origin, base = { documentOrigin: origin, frameId: 0, incognito: false, tabId: -1, windowId: -1 };
      const pages = (await ask('contexts')).map(page => ({ ...base, ...page }));
      const tabs = await chrome.tabs?.query({ url: runtime.getURL('*') }).catch(() => []) ?? [];
      const all = pages.concat(tabs.map(tab => ({ ...base, contextType: 'TAB', documentUrl: tab.url, tabId: tab.id, windowId: tab.windowId })));
      const fits = (list, value) => !list || list.includes(value);
      return all.filter(one => fits(filter.contextTypes, one.contextType) && fits(filter.documentUrls, one.documentUrl)
        && fits(filter.tabIds, one.tabId) && fits(filter.windowIds, one.windowId));
    });
    kept.push(runtime);
  }
}
