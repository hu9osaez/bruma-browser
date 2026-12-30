// WebKit has to start where the last match does, or it would leave a match that still fits.
// With a caret it first counts the matches from the top of the page, so what is selected is the letter before.
// 3 is a text node: a page can have a `Node` of its own.
hasText => {
  const selection = getSelection();
  if (!selection.rangeCount) return;
  const { startContainer: node, startOffset: at } = selection.getRangeAt(0);
  if (hasText && at && node.nodeType === 3) selection.setBaseAndExtent(node, at - 1, node, at);
  else selection.collapseToStart();
}
