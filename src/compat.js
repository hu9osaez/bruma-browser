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
  replace(runtime.onInstalled, 'addListener', listen => listener => listen(async details => {
    if (await (news ??= isNew()) || details.reason !== 'install') listener(details);
  }));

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
