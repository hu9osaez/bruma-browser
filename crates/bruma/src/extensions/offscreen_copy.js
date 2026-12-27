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
