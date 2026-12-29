// Selects an eligible article without copying the document. Both the indicator and the extractor use it.
(() => {
  const ENOUGH = 1200, seen = new Set(), lengths = new Map();
  for (const e of document.querySelectorAll('article p, article pre, article br + br')) {
    // Some articles use line breaks instead of paragraphs.
    const block = e.localName === 'br' ? e.parentElement : e;
    if (seen.has(block)) continue;
    seen.add(block);
    const article = block.closest('article');
    const length = lengths.get(article) ?? 0;
    if (length >= ENOUGH || block.closest('li, nav, aside, footer, dialog, [role=dialog]') || !block.checkVisibility()) continue;
    const size = block.textContent.trim().length;
    if (size >= 80) lengths.set(article, length + size);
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
