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

// WebKit adds inherited styles to top-level elements when sanitizing clipboard
// HTML. Some importers use a bare custom tag as a format marker. Give WebKit
// a parent to style, after the extension's document copy handler has run.
window.addEventListener('copy', event => {
  if (!event.isTrusted || !event.defaultPrevented || !event.clipboardData) return;

  const html = event.clipboardData.getData('text/html');
  const tag = /^<([a-z][a-z0-9._]*-[a-z0-9._-]+)>/.exec(html)?.[1];
  if (!tag) return;
  const close = '</' + tag + '>';
  if (!html.endsWith(close) || html.indexOf(close) !== html.length - close.length) return;

  // With a normal block, WebKit can turn a leading empty line into an
  // interchange newline and drop the enclosing marker. A table formatting
  // context keeps the fragment together without adding any text.
  event.clipboardData.setData('text/html', '<div style="display:table">' + html + '</div>');
});
