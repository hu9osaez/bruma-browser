// Whether the page looks like an article, for less than what laying it out once more costs: it only reads the text of its paragraphs.
(() => {
  const ENOUGH = 1200, seen = new Set(), blocks = new Map();
  for (const e of document.querySelectorAll('p, pre, br + br')) {
    // Old pages have no paragraphs, only text between breaks.
    const block = e.localName === 'br' ? e.parentElement : e;
    if (seen.has(block)) continue;
    seen.add(block);
    const size = block.textContent.trim().length;
    if (size < 80 || block.closest('li, nav, aside, footer, dialog, [role=dialog]') || !block.checkVisibility()) continue;
    blocks.set(block, size);
  }
  const around = new Map();
  for (const [block, size] of blocks) {
    // Sections and columns split an article, but not much deeper than this.
    for (let e = block, level = 0; e && level < 4; e = e.parentElement, level++) {
      const sum = (around.get(e) ?? 0) + size;
      if (sum >= ENOUGH) return true;
      around.set(e, sum);
    }
  }
  return false;
})()
