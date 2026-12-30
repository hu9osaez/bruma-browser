// Selects an eligible article without copying the document. Both the indicator and the extractor use it.
(() => {
  const ENOUGH = 1200, seen = new Set(), counted = new Map(), lengths = new Map();
  const isCounted = e => { for (; e; e = e.parentElement) if (counted.has(e)) return true; return false; };
  for (const e of document.querySelectorAll('article p, article pre, article br + br')) {
    // Some articles use line breaks instead of paragraphs.
    const block = e.localName === 'br' ? e.parentElement : e;
    if (seen.has(block) || isCounted(block)) continue;
    seen.add(block);
    const article = block.closest('article');
    const length = lengths.get(article) ?? 0;
    if (length >= ENOUGH || block.closest('li, nav, aside, footer, dialog, [role=dialog]') || !block.checkVisibility({ visibilityProperty: true })) continue;
    // The paragraphs inside of a block with line breaks may have counted already.
    const inside = block === e ? 0 : [...counted].reduce((sum, [other, size]) => block.contains(other) ? sum + size : sum, 0);
    const size = block.textContent.trim().length - inside;
    if (size < 80) continue;
    counted.set(block, size);
    lengths.set(article, length + size);
  }
  const eligible = new Set([...lengths].filter(([, length]) => length >= ENOUGH).map(([article]) => article));
  const outer = [...eligible].filter(article => {
    for (let parent = article.parentElement?.closest('article'); parent; parent = parent.parentElement?.closest('article')) {
      if (eligible.has(parent)) return false;
    }
    return true;
  });
  const main = outer.filter(article => article.closest('main, [role=main]'));
  const candidates = main.length ? main : outer;
  return candidates.length === 1 ? candidates[0] : null;
})()
