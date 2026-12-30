// What extensions made for Chrome expect and WebKit does not have. It runs before any script of an extension.
if (globalThis.chrome?.runtime) {
  for (const name of ['dispose', 'asyncDispose']) {
    if (!Symbol[name]) Object.defineProperty(Symbol, name, { value: Symbol(`Symbol.${name}`) });
  }

  const { declarativeNetRequest, permissions, runtime, scripting } = chrome;
  // WebKit makes its objects again once nobody holds them, and what was added is lost. The array holds them.
  const kept = globalThis[Symbol.for('bruma.kept')] = [chrome, scripting];
  // An assignment does nothing to what these objects have.
  const replace = (object, name, make) => {
    const original = object?.[name];
    if (!original) return;
    kept.push(object);
    Object.defineProperty(object, name, { value: make(original.bind(object)) });
  };

  // WebKit finds the listeners through `browser`. Proton Pass puts there something else, and it would hear nothing more.
  const { browser } = globalThis;
  if (browser) Object.defineProperty(globalThis, 'browser', { configurable: true, get: () => browser, set() {} });

  if (scripting && !scripting.ExecutionWorld) {
    scripting.ExecutionWorld = Object.freeze({ ISOLATED: 'ISOLATED', MAIN: 'MAIN' });
  }

  // WebKit throws when it does not know one of the names. In Chrome the answer is no.
  // It knows nothing of the hidden documents, which are Bruma's, and everybody has the messages that Bruma needs: an
  // extension that sees them would look for another app.
  const { permissions: needed = [] } = runtime.getManifest();
  const MESSAGES = 'nativeMessaging', isHidden = names => names?.includes(MESSAGES) && !needed.includes(MESSAGES);
  replace(permissions, 'contains', contains => (wanted, answer) => {
    try {
      const names = wanted?.permissions;
      if (isHidden(names)) throw Error(MESSAGES);
      if (names) wanted = { ...wanted, permissions: names.filter(name => name !== 'offscreen' || !needed.includes(name)) };
      return answer ? contains(wanted, answer) : contains(wanted);
    } catch {
      if (!answer) return Promise.resolve(false);
      setTimeout(answer, 0, false);
    }
  });
  replace(permissions, 'request', request => (wanted, answer) => {
    if (!isHidden(wanted?.permissions)) return answer ? request(wanted, answer) : request(wanted);
    if (!answer) return Promise.resolve(false);
    setTimeout(answer, 0, false);
  });
  replace(permissions, 'getAll', getAll => async answer => {
    const all = await getAll(), names = all.permissions.filter(name => !isHidden([name]));
    const given = { ...all, permissions: names.concat(needed.filter(name => name === 'offscreen')) };
    return answer ? answer(given) : given;
  });

  // Many extensions listen to everything when they start, and the first name that is missing stops them there. These
  // never happen in Bruma.
  const add = (object, all) => {
    if (!object) return;
    kept.push(object);
    for (const [name, value] of Object.entries(all)) object[name] ??= value;
  };
  const never = () => ({ addListener() {}, removeListener() {}, hasListener: () => false, hasListeners: () => false });
  const events = (...names) => Object.fromEntries(names.map(name => [name, never()]));
  const constants = (...names) => Object.freeze(Object.fromEntries(names.map(name => [name.replace(/[A-Z]/g, '_$&').toUpperCase(), name])));
  const { action, contextMenus, tabs, webNavigation, webRequest } = chrome;
  add(runtime, {
    ...events('onUpdateAvailable', 'onSuspend', 'onSuspendCanceled', 'onRestartRequired', 'onUserScriptConnect', 'onUserScriptMessage'),
    OnInstalledReason: constants('install', 'update', 'chrome_update', 'shared_module_update'),
  });
  add(tabs, events('onZoomChange'));
  add(webNavigation, events('onReferenceFragmentUpdated', 'onTabReplaced', 'onCreatedNavigationTarget'));
  add(webRequest, {
    ...events('onActionIgnored'),
    handlerBehaviorChanged: async () => {},
    ResourceType: constants('main_frame', 'sub_frame', 'stylesheet', 'script', 'image', 'font', 'object', 'xmlhttprequest', 'ping', 'csp_report', 'media', 'websocket', 'webbundle', 'other'),
    OnBeforeRequestOptions: constants('blocking', 'requestBody', 'extraHeaders'),
    OnBeforeSendHeadersOptions: constants('requestHeaders', 'blocking', 'extraHeaders'),
    OnSendHeadersOptions: constants('requestHeaders', 'extraHeaders'),
    OnHeadersReceivedOptions: constants('blocking', 'responseHeaders', 'extraHeaders'),
    OnAuthRequiredOptions: constants('responseHeaders', 'blocking', 'asyncBlocking', 'extraHeaders'),
    OnBeforeRedirectOptions: constants('responseHeaders', 'extraHeaders'),
    OnResponseStartedOptions: constants('responseHeaders', 'extraHeaders'),
    OnCompletedOptions: constants('responseHeaders', 'extraHeaders'),
    OnErrorOccurredOptions: constants('extraHeaders'),
  });
  add(action, { setBadgeTextColor: async () => {} });
  add(contextMenus, {
    ItemType: constants('normal', 'checkbox', 'radio', 'separator'),
    ContextType: constants('all', 'page', 'frame', 'selection', 'link', 'editable', 'image', 'video', 'audio', 'launcher', 'browser_action', 'page_action', 'action'),
  });

  // Extensions do not see the groups of Bruma. Without a number OneTab thinks that every tab is in one, and leaves them alone.
  const alone = found => (Array.isArray(found) ? found.forEach(alone) : found && (found.groupId ??= -1), found);
  for (const name of ['query', 'get', 'getCurrent', 'create', 'update', 'duplicate']) {
    replace(tabs, name, call => (...given) => {
      const answer = typeof given.at(-1) === 'function' && given.pop();
      return answer ? call(...given, found => answer(alone(found))) : call(...given).then(alone);
    });
  }
  const pressed = new WeakMap(), heard = listener => {
    if (!pressed.has(listener)) pressed.set(listener, (tab, ...rest) => listener(alone(tab), ...rest));
    return pressed.get(listener);
  };
  for (const name of ['addListener', 'removeListener', 'hasListener']) {
    replace((action ?? chrome.browserAction)?.onClicked, name, call => listener => call(heard(listener)));
  }

  // A page that changes its address without loading anything. WebKit only says that the tab has another address.
  if (tabs && webNavigation && !webNavigation.onHistoryStateUpdated) {
    const listeners = new Map();
    const fits = (url, filters) => !filters?.length || filters.some(filter => {
      const { hostname: host, pathname: path, search, href } = new URL(url), parts = { host, path, query: search.slice(1), url: href };
      return Object.entries(filter).every(([key, wanted]) => {
        const [, part, how] = key.match(/^(host|path|query|url)(Contains|Equals|Prefix|Suffix|Matches)$/) ?? [], text = parts[part];
        if (key === 'schemes') return wanted.includes(url.split(':')[0]);
        if (how === 'Contains') return (part === 'host' ? `.${text}.` : text).includes(wanted);
        if (how === 'Equals') return text === wanted;
        if (how === 'Prefix') return text.startsWith(wanted);
        if (how === 'Suffix') return text.endsWith(wanted);
        return how !== 'Matches' || new RegExp(wanted).test(text);
      });
    });
    const changed = (tabId, { url }, tab) => {
      if (!url || tab.status !== 'complete') return;
      const details = { tabId, url, frameId: 0, parentFrameId: -1, processId: -1, timeStamp: Date.now(), transitionType: 'link', transitionQualifiers: [], documentLifecycle: 'active', frameType: 'outermost_frame' };
      for (const [listener, filters] of listeners) if (fits(url, filters)) listener(details);
    };
    webNavigation.onHistoryStateUpdated = {
      addListener(listener, filter) {
        // Without a listener WebKit does not have to start the extension for each tab.
        if (!listeners.size) tabs.onUpdated.addListener(changed);
        listeners.set(listener, filter?.url);
      },
      removeListener(listener) {
        if (listeners.delete(listener) && !listeners.size) tabs.onUpdated.removeListener(changed);
      },
      hasListener: listener => listeners.has(listener),
      hasListeners: () => listeners.size > 0,
    };
  }

  // WebKit says that an extension was installed each time it starts again or is turned on. Bitwarden starts again when it
  // locks, and it would open its welcome page. So the extension keeps which version it has been told about.
  const isNew = () => new Promise(answer => {
    const { version } = runtime.getManifest();
    const open = indexedDB.open('bruma');
    open.onupgradeneeded = () => open.result.createObjectStore('told');
    open.onerror = () => answer(true);
    open.onsuccess = () => {
      const change = open.result.transaction('told', 'readwrite'), told = change.objectStore('told');
      const before = told.get('version');
      before.onsuccess = () => told.put(version, 'version');
      change.oncomplete = change.onabort = () => {
        open.result.close();
        answer(before.result !== version);
      };
    };
  });
  let news;
  const told = new WeakMap(), wrapped = listener => {
    if (!told.has(listener)) told.set(listener, async details => {
      if (await (news ??= isNew()) || details.reason !== 'install') listener(details);
    });
    return told.get(listener);
  };
  for (const name of ['addListener', 'removeListener', 'hasListener']) {
    replace(runtime.onInstalled, name, call => listener => call(wrapped(listener)));
  }

  // `fit_rule` in package.rs does the same for the rules in the package, and says why.
  const fit = rule => {
    const { requestDomains, ...rest } = rule.condition ?? {};
    if (!requestDomains || !rest.regexFilter) return [rule];
    const isForPages = String(rest.resourceTypes) === 'main_frame' && !rest.initiatorDomains;
    return isForPages ? [{ ...rule, condition: { ...rest, initiatorDomains: requestDomains } }] : [];
  };
  for (const name of ['updateDynamicRules', 'updateSessionRules']) {
    replace(declarativeNetRequest, name, update => (options, ...rest) => {
      const addRules = options?.addRules?.flatMap?.(fit);
      return update(addRules ? { ...options, addRules } : options, ...rest);
    });
  }
}
