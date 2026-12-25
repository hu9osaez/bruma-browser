// Takes the ads out of what a site answers to its own pages. Runs in the page before its scripts, so an error here must never reach them.
// `scriptlets.rs` says what each rule can be.
(rules => {
  const { hostname } = location, { apply, defineProperty, getOwnPropertyDescriptor } = Reflect, { parse, stringify } = JSON;
  const isAt = site => hostname === site || hostname.endsWith(`.${site}`);
  const own = rules.filter(({ on, off }) => on.some(isAt) && !off.some(isAt));
  const isObject = value => value !== null && typeof value === 'object';

  /** A proxy of a native function still prints as one. */
  const wrap = (owner, name, kind, call) => {
    const about = getOwnPropertyDescriptor(owner, name);
    if (about) defineProperty(owner, name, { ...about, [kind]: new Proxy(about[kind], { apply: call }) });
  };

  const keys = (value, step) => {
    if (step === '[]' || step === '[-]') return Array.isArray(value) ? Object.keys(value) : [];
    if (step === '{}' || step === '{-}') return Array.isArray(value) ? [] : Object.keys(value);
    if (step === '*') return Object.keys(value);
    return Object.hasOwn(value, step) ? [step] : [];
  };
  const has = (value, [step, ...rest]) => step === undefined || isObject(value) && keys(value, step).some(key => has(value[key], rest));
  /** Whether there was something to take out. `[-]` and `{-}` take out each one that has the rest of the path. */
  const cut = (value, [step, ...rest]) => {
    if (!isObject(value)) return false;
    const isWhole = step === '[-]' || step === '{-}';
    let found = false;
    // From the end, because an array closes the gap of what leaves.
    for (const key of keys(value, step).reverse()) {
      if (isWhole ? has(value[key], rest) : !rest.length) {
        if (Array.isArray(value)) value.splice(key, 1); else delete value[key];
        found = true;
      } else if (!isWhole && cut(value[key], rest)) found = true;
    }
    return found;
  };
  const prune = (value, { paths, needs }) => needs.every(path => has(value, path)) && paths.map(path => cut(value, path)).includes(true);

  /** The followers of each property that holds the rest of a chain. */
  const held = new WeakMap();
  const hold = (owner, [key, ...rest], value) => {
    const about = getOwnPropertyDescriptor(owner, key);
    if (!rest.length) {
      if (value === undefined || !about || typeof owner[key] === typeof value) defineProperty(owner, key, { get: () => value, set() {}, configurable: true, enumerable: false });
      return;
    }
    if (!held.has(owner)) held.set(owner, new Map());
    const followers = held.get(owner).get(key) ?? [], follow = next => { if (isObject(next) || typeof next === 'function') hold(next, rest, value); };
    if (!followers.length) {
      let now = owner[key];
      const get = () => now, set = next => { now = next; for (const follow of followers) try { follow(next); } catch {} };
      if (!defineProperty(owner, key, { get, set, configurable: true, enumerable: true })) return;
      held.get(owner).set(key, followers);
    }
    followers.push(follow);
    follow(owner[key]);
  };

  const matcher = text => {
    const [, source, flags] = text.match(/^\/(.+)\/([a-z]*)$/) ?? [];
    if (!source) return url => url.includes(text);
    const pattern = new RegExp(source, flags.replace(/[gy]/g, ''));
    return url => pattern.test(url);
  };
  /** Text in, the same text out when it has nothing to take out. Another key of the same length leaves the rest where it was, for a page that reads the answer as it comes. */
  const edits = {
    key: ({ key }) => text => text.replaceAll(`"${key}"`, `"${'_'.repeat(key.length)}"`),
    pattern: ({ pattern, flags, keep }) => { const found = new RegExp(pattern, flags); return text => text.replace(found, keep); },
    prune: rule => text => { const value = parse(text); return prune(value, rule) ? stringify(value) : text; },
  };
  const editors = by => {
    const all = own.filter(rule => rule.by === by).flatMap(rule => { try { return [{ matches: matcher(rule.url), edit: edits[rule.do](rule) }]; } catch { return []; } });
    return all.length && (address => {
      const url = new URL(address, document.baseURI).href;
      return all.filter(({ matches }) => matches(url)).map(({ edit }) => edit);
    });
  };
  const clean = (text, edits) => edits.reduce((text, edit) => { try { return edit(text); } catch { return text; } }, text);

  for (const { chain, value } of own.filter(rule => rule.do === 'set')) try { hold(window, chain, value); } catch {}

  const pruned = own.filter(rule => rule.do === 'prune' && !rule.by);
  const pruneAll = value => { for (const rule of pruned) try { prune(value, rule); } catch {} return value; };
  if (pruned.length) {
    wrap(JSON, 'parse', 'value', (native, self, args) => pruneAll(apply(native, self, args)));
    wrap(Response.prototype, 'json', 'value', (native, self, args) => apply(native, self, args).then(pruneAll));
  }

  const ofFetch = editors('fetch');
  const another = async (answer, edits) => {
    try {
      const text = await answer.clone().text(), left = clean(text, edits);
      if (left === text) return answer;
      const other = new Response(left, answer);
      for (const name of ['url', 'type', 'redirected']) defineProperty(other, name, { value: answer[name] });
      return other;
    } catch { return answer; }
  };
  if (ofFetch) wrap(window, 'fetch', 'value', (native, self, args) => {
    const answer = apply(native, self, args);
    let edits = [];
    try { edits = ofFetch(args[0]?.url ?? args[0]); } catch {}
    return edits.length ? answer.then(answer => another(answer, edits)) : answer;
  });

  const ofRequest = editors('xhr'), asked = new WeakMap();
  if (ofRequest) {
    const requests = XMLHttpRequest.prototype;
    wrap(requests, 'open', 'value', (native, self, args) => {
      try { asked.set(self, { edits: ofRequest(args[1]) }); } catch {}
      return apply(native, self, args);
    });
    for (const name of ['response', 'responseText']) wrap(requests, name, 'get', (native, self, args) => {
      const got = apply(native, self, args), last = asked.get(self);
      if (!got || !last?.edits.length) return got;
      try {
        if (last.got !== got) {
          last.left = typeof got === 'string' ? clean(got, last.edits) : self.responseType === 'json' ? parse(clean(stringify(got), last.edits)) : got;
          last.got = got;
        }
        return last.left;
      } catch { return got; }
    });
  }
})
