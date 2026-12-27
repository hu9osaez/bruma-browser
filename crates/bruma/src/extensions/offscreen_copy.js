// Some extensions select a space so their copy listener can supply HTML. WebKit
// sees no visible range and skips the listener unless we preserve the space.
window.addEventListener('beforecopy', event => {
  if (!event.isTrusted) return;
  const selection = getSelection();
  if (!selection || selection.rangeCount !== 1 || selection.isCollapsed || selection.toString()) return;

  const range = selection.getRangeAt(0);
  const node = range.commonAncestorContainer;
  const box = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
  if (!box?.isContentEditable || !/^[ \t\r\n]+$/.test(range.toString())) return;

  const original = box.getAttribute('style');
  box.style.whiteSpaceCollapse = 'preserve';
  const applied = box.getAttribute('style');
  queueMicrotask(() => {
    if (box.getAttribute('style') !== applied) return;
    if (original === null) box.removeAttribute('style');
    else box.setAttribute('style', original);
  });

  // WebKit computes the visible selection when the range is added.
  selection.removeAllRanges();
  selection.addRange(range);
}, true);

// WebKit rewrites the HTML that a page copies before other apps get it: it adds
// inherited styles, turns percentages into the pixels of a page of its own and
// can lose a custom tag. Chrome gives it as it is, and extensions count on that.
// So Bruma writes it, and WebKit is left with nothing to write.
window.addEventListener('copy', event => {
  if (!event.isTrusted || !event.defaultPrevented || !event.clipboardData) return;

  const html = event.clipboardData.getData('text/html');
  if (!html) return;
  const text = event.clipboardData.getData('text/plain');
  event.clipboardData.clearData();
  // Half of a pair of UTF-16 becomes U+FFFD, as when Chrome writes it.
  webkit.messageHandlers.copied.postMessage({ html: html.toWellFormed(), text: text.toWellFormed() });
});
