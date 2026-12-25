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

  /** Calls `act` with what `owner[key]` holds, now and each time that it changes. */
  const held = new WeakMap();
  const follow = (owner, key, act) => {
    if (!held.has(owner)) held.set(owner, new Map());
    const all = held.get(owner), followers = all.get(key) ?? [];
    if (!all.has(key)) {
      let now = owner[key];
      const get = () => now, set = next => { now = next; for (const act of [...followers]) try { act(next); } catch {} };
      if (!defineProperty(owner, key, { get, set, configurable: true, enumerable: true })) return;
      all.set(key, followers);
    }
    followers.push(act);
    act(owner[key]);
  };
  /** Makes the end of `chain` be `value`, whatever the page puts there. */
  const hold = (owner, [key, ...rest], value) => {
    if (rest.length) return follow(owner, key, next => { if (isObject(next) || typeof next === 'function') hold(next, rest, value); });
    const about = getOwnPropertyDescriptor(owner, key);
    if (value !== undefined && about && typeof owner[key] !== typeof value) return;
    defineProperty(owner, key, { get: () => value, set() {}, configurable: true, enumerable: false });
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

  /** YouTube makes who takes out its ads wait as long as they last. It does not when it is asked as for a preview, which has none,
   *  so an answer with ads gets the video of a second one. All else stays, like the addresses that keep the history of the person. */
  const again = own.find(rule => rule.do === 'again'), ask = fetch, { Request } = window;
  const PLAYER = '/youtubei/v1/player?prettyPrint=false';
  const isAgain = again ? matcher(again.url) : () => false;
  /** Whether the second one was good. */
  const join = (first, second) => {
    if (second.playabilityStatus?.status !== 'OK' || second.videoDetails?.videoId !== first.videoDetails?.videoId || again.sign in second || !second.streamingData) return false;
    const start = first.playerConfig?.playbackStartConfig;
    first.streamingData = second.streamingData;
    first.playerConfig = start ? { ...second.playerConfig, playbackStartConfig: start } : second.playerConfig;
    return true;
  };
  /** Asks for the second one, for as long as a person would wait. */
  const askAsPreview = async (question, options) => {
    const body = stringify({ ...question, params: again.params });
    return (await ask(PLAYER, { ...options, method: 'POST', body, signal: AbortSignal.timeout(3000) })).json();
  };
  /** The script after the first answer reads it at once, and to make it wait is to stop the page. So the player begins with that one,
   *  which only has a slow video, and changes to the second when it comes. */
  const improve = async first => {
    if (!isObject(first) || !(again.sign in first)) return;
    const get = name => window.ytcfg?.get?.(name), { videoId } = first.videoDetails;
    const second = await askAsPreview({
      context: get('INNERTUBE_CONTEXT'), videoId,
      playbackContext: { contentPlaybackContext: { signatureTimestamp: get('STS'), html5Preference: 'HTML5_PREF_WANTS' } },
    }, { headers: { 'content-type': 'application/json', 'x-goog-visitor-id': get('VISITOR_DATA') ?? '' } });
    if (!join(first, second)) return;
    const player = document.getElementById('movie_player'), [PLAYS, IS_PAUSED] = [1, 2];
    // Without a player, the one to come reads the answer as it is now. The person may be in another video already.
    if (player?.getVideoData?.().video_id === videoId && ![PLAYS, IS_PAUSED].includes(player.getPlayerState())) player.loadVideoByPlayerVars({ videoId, raw_player_response: first });
  };
  /** `request` is a copy of what the page sent, which may be compressed. */
  const askAgain = async (request, first) => {
    let body = new Blob([await request.arrayBuffer()]).stream();
    const headers = new Headers(request.headers);
    if (headers.get('content-encoding') === 'gzip') body = body.pipeThrough(new DecompressionStream('gzip'));
    headers.delete('content-encoding');
    const { context, playerRequest, ...own } = await new Response(body).json();
    const second = await askAsPreview({ context, ...playerRequest ?? own }, { headers, credentials: request.credentials });
    // The answer to `get_watch` is a list, with the video in one of its parts.
    const part = [first].flat().find(part => part.playerResponse);
    join(part?.playerResponse ?? first, second);
  };

  if (again) try { follow(window, 'ytInitialPlayerResponse', first => { improve(first).catch(() => {}); }); } catch {}
  for (const { chain, value } of own.filter(rule => rule.do === 'set')) try { hold(window, chain, value); } catch {}

  const pruned = own.filter(rule => rule.do === 'prune' && !rule.by);
  const pruneAll = value => { for (const rule of pruned) try { prune(value, rule); } catch {} return value; };
  if (pruned.length) {
    wrap(JSON, 'parse', 'value', (native, self, args) => pruneAll(apply(native, self, args)));
    wrap(Response.prototype, 'json', 'value', (native, self, args) => apply(native, self, args).then(pruneAll));
  }

  const ofFetch = editors('fetch') || (() => []);
  const another = async (answer, edits, request) => {
    try {
      const text = await answer.clone().text();
      let left = clean(text, edits);
      if (request && text.includes(`"${again.sign}"`)) try {
        const first = parse(left);
        await askAgain(request, first);
        left = stringify(first);
      } catch {}
      if (left === text) return answer;
      const other = new Response(left, answer);
      for (const name of ['url', 'type', 'redirected']) defineProperty(other, name, { value: answer[name] });
      return other;
    } catch { return answer; }
  };
  if (again || own.some(rule => rule.by === 'fetch')) wrap(window, 'fetch', 'value', (native, self, args) => {
    let edits = [], request;
    try {
      const [input, options] = args, address = input?.url ?? input;
      edits = ofFetch(address);
      if (isAgain(String(address))) request = input instanceof Request ? input.clone() : new Request(input, options);
    } catch {}
    const answer = apply(native, self, args);
    return edits.length || request ? answer.then(answer => another(answer, edits, request)) : answer;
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
