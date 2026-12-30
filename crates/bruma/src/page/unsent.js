// Runs in every frame, where the page cannot see it. Knows whether the document holds something that was edited and not sent.
(() => {
  /** Edited elements. `firsts` has what they held at first. Some sites change the default of a field along with its value, so it is kept from the first edit. */
  const edited = new Set();
  /** Neither of them keeps an element that the page dropped, and one that it puts back is still edited. */
  const firsts = new WeakMap();
  const SEARCH = '[type=search], [role=searchbox], [role=search]';
  const UNKNOWN = '';
  const isToggle = e => e.type === 'checkbox' || e.type === 'radio';
  const list = options => options.map(option => option.index).join();

  const first = e => {
    if (isToggle(e)) return e.defaultChecked;
    if (e.options) return list([...e.options].filter(option => option.defaultSelected)) || (e.multiple ? '' : '0');
    if ('defaultValue' in e) return e.defaultValue;
    return e.isContentEditable ? UNKNOWN : undefined;
  };
  const now = e => {
    if (isToggle(e)) return e.checked;
    if (e.options) return list([...e.selectedOptions]);
    if ('value' in e) return String(e.value);
    return e.textContent.trim() || (e.querySelector('img[src]') ? 'image' : '');
  };

  let sent = null;
  addEventListener('submit', event => { sent = event; }, true);

  const tell = isLeaving => webkit.messageHandlers.edited.postMessage(isLeaving);
  addEventListener('input', event => {
    const element = event.composedPath()[0];
    if (!edited.size) tell(false);
    if (sent && element.form === sent.target) sent = null;
    if (firsts.has(element)) return;
    firsts.set(element, first(element));
    for (const one of edited) if (!one.deref()) edited.delete(one);
    edited.add(new WeakRef(element));
  }, true);
  // Going back can bring a whole document from memory. By then the app has forgotten it.
  addEventListener('pageshow', event => {
    if (event.persisted && edited.size) tell(false);
    if (event.persisted && hasFiles) gotFiles();
  });

  let hasFiles = false;
  const gotFiles = () => { hasFiles = true; webkit.messageHandlers.edited.postMessage('files'); };
  // The app calls it for the files that somebody chooses in a dialog.
  globalThis.brumaGotFiles = gotFiles;
  addEventListener('drop', event => { if (event.dataTransfer?.files.length) gotFiles(); }, true);
  addEventListener('paste', event => { if (event.clipboardData?.files.length) gotFiles(); }, true);

  const unsent = () => [...edited].map(one => one.deref()).filter(e => e?.isConnected && !e.closest(SEARCH) && now(e) !== firsts.get(e));
  globalThis.brumaUnsent = () => unsent().length > 0;

  addEventListener('pagehide', event => {
    const form = sent && !sent.defaultPrevented ? sent.target : undefined;
    // WebKit empties these by itself on the way back.
    const isEmptied = e => e.type === 'password' || e.localName === 'input' && e.autocomplete === 'off' || e.form?.autocomplete === 'off';
    if (event.persisted && unsent().some(e => !isEmptied(e) && !(form && e.form === form))) tell(true);
  });
})();
