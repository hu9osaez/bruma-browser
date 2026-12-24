// Runs in every frame, where the page cannot see it. Knows whether the document holds something that was edited and not sent.
(() => {
  /** Edited elements, with what they held at first. Some sites change the default of a field along with its value, so it is kept from the first edit. */
  const edited = new Map();
  const SEARCH = '[type=search], [role=searchbox], [role=search]';
  const isToggle = e => e.type === 'checkbox' || e.type === 'radio';
  const list = options => options.map(option => option.index).join();

  const first = e => {
    if (isToggle(e)) return e.defaultChecked;
    if (e.options) return list([...e.options].filter(option => option.defaultSelected)) || (e.multiple ? '' : '0');
    if ('defaultValue' in e) return e.defaultValue.trim();
    // Nothing is known about anything else, so it always counts as edited.
    return e.isContentEditable ? '' : undefined;
  };
  const now = e => {
    if (isToggle(e)) return e.checked;
    if (e.options) return list([...e.selectedOptions]);
    if ('value' in e) return String(e.value).trim();
    return e.textContent.trim() || (e.querySelector('img[src]') ? 'image' : '');
  };

  const tell = () => webkit.messageHandlers.edited.postMessage(null);
  addEventListener('input', event => {
    const element = event.composedPath()[0];
    if (!edited.size) tell();
    if (!edited.has(element)) edited.set(element, first(element));
  }, true);
  // Going back can bring a whole document from memory. By then the app has forgotten it.
  addEventListener('pageshow', event => { if (event.persisted && edited.size) tell(); });

  globalThis.brumaUnsent = () => [...edited].some(([e, before]) => e.isConnected && !e.closest(SEARCH) && now(e) !== before);
})();
