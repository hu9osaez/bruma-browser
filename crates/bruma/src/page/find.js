// Paints what was found in the main frame, because WebKit shows it as text that nobody is using.
// `brumaFound(true)` after a search that found something, and `brumaFound(false)` to clean.
globalThis.brumaFound = found => {
  const name = 'bruma-found', selection = getSelection();
  if (!globalThis.brumaSheet) {
    globalThis.brumaSheet = new CSSStyleSheet();
    brumaSheet.replaceSync(`::highlight(${name}) { background-color: #ffd60a; color: #000 }`);
  }
  document.adoptedStyleSheets = document.adoptedStyleSheets.filter(sheet => sheet !== brumaSheet);
  CSS.highlights.delete(name);
  if (!found || !selection.rangeCount) return;
  document.adoptedStyleSheets.push(brumaSheet);
  // The one of the selection moves with it, and WebKit would not clean where it was.
  CSS.highlights.set(name, new Highlight(selection.getRangeAt(0).cloneRange()));
};
