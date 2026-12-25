// A candidate of our own: goes down from the body for as long as one child has most of the prose, and leaves out what looks like something else.
globalThis.ownArticle = document => {
  const OUT = 'nav, aside, footer, form, button, dialog, style, script, noscript, template, [role=navigation], [role=complementary], [aria-hidden=true]';
  const OTHER = /comment|share|social|related|newsletter|promo|sponsor|advert|\bad-|cookie|consent|gdpr|didomi|subscri|breadcrumb|navbox|infobox|editsection|reflist|sidebar|toolbar|noprint/i;
  const isShown = e => getComputedStyle(e).display !== 'none';
  // Some sites say in the class of the whole page that it has ads or comments.
  const whole = document.body.textContent.length;
  const isOther = e => OTHER.test(`${e.id} ${typeof e.className === 'string' ? e.className : ''}`) && e.textContent.length < 0.3 * whole;
  const isOut = e => e !== document.body && (e.matches(OUT) || isOther(e) || !isShown(e));
  const prose = new Map();
  const weigh = e => {
    if (isOut(e)) return 0;
    let own = 0, links = 0, sum = 0;
    for (const child of e.childNodes) {
      if (child.nodeType === 3) own += child.data.trim().length;
      else if (child.nodeType === 1) {
        if (/^(A|B|I|EM|STRONG|SPAN|CODE|SUP|SUB|Q|CITE|TIME|SMALL|MARK|FONT|ABBR|S|U)$/.test(child.tagName) && !child.querySelector('p, div, br + br')) { const size = child.textContent.trim().length; child.tagName === 'A' ? links += size : own += size; } else sum += weigh(child);
      }
    }
    if (own > 40 && own > links) sum += own;
    prose.set(e, sum); return sum;
  };
  let root = document.body; const all = weigh(root);
  if (all < 500) return null;
  for (let next = root; next; ) { root = next; next = [...root.children].find(child => (prose.get(child) ?? 0) > 0.7 * prose.get(root)); }
  if (/^(P|SPAN|FONT)$/.test(root.tagName)) root = root.parentElement;
  const text = e => { if (isOut(e)) return ''; const size = e.textContent.trim().length; if (/^(DIV|SECTION|UL|TABLE)$/.test(e.tagName) && size) { const links = [...e.querySelectorAll('a')].reduce((n, a) => n + a.textContent.trim().length, 0); if (links / size > 0.6) return ''; } return [...e.childNodes].map(c => c.nodeType === 3 ? c.data : c.nodeType === 1 ? text(c) : '').join('') + (getComputedStyle(e).display === 'inline' ? '' : ' '); };
  return { text: text(root) };
};
