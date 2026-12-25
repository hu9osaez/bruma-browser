// The body of a function that takes the article out of the page, after Readability.js. It runs once, where the page cannot see it, and changes nothing there.
// The answer is a tree of texts and `[tag, attributes, ...children]`. What of it gets into the reading view is decided in article.rs.
const DEEPEST = 60, MOST = 100_000;
const DROPPED = new Set('script style noscript template object embed input button select textarea svg canvas audio video link meta title head dialog annotation annotation-xml'.split(' '));
/** Elements that only say how their text looks, or nothing. */
const BLOCKS = new Set('div section article main header footer aside nav center address details summary form fieldset legend hgroup'.split(' '));

if (!document.body) return null;
const copy = document.cloneNode(true);
/** What of the copy stands for each element that the page shows. */
const twins = new Map();
const pair = (here, there) => {
  const [elements, copies] = [here, there].map(root => [...root.querySelectorAll('*')]);
  elements.forEach((e, index) => twins.set(e, copies[index]));
  for (const e of elements) {
    const twin = twins.get(e);
    // Only what the page shows: some hide there the text that they do not give for free. Readability needs the other three.
    if (!/^(noscript|script|style)$/.test(e.localName) && getComputedStyle(e).display === 'none') { twin.remove(); twins.delete(e); continue; }
    if (e.localName !== 'img' || !e.complete || e.naturalWidth < 4) continue;
    // The one that the page chose is already here, and no script will put the others.
    twin.src = e.currentSrc;
    twin.removeAttribute('srcset');
    const isIcon = e.width > 0 && e.width <= 64;
    twin.width = isIcon ? e.width : e.naturalWidth;
    twin.height = isIcon ? e.height : e.naturalHeight;
    if (e.parentElement?.localName === 'picture') twin.parentElement?.querySelectorAll('source').forEach(source => source.remove());
  }
  // A copy leaves out what the components of the page draw, and some keep the code of an article there.
  for (const e of elements) if (e.shadowRoot && twins.has(e)) open(e);
};
function open(host) {
  const root = host.shadowRoot, inside = copy.createDocumentFragment();
  // Into the copy, where a component does not start again.
  inside.append(...[...root.childNodes].map(node => copy.importNode(node, true)));
  pair(root, inside);
  for (const slot of root.querySelectorAll('slot')) {
    const given = slot.assignedNodes().map(node => node.nodeType === Node.ELEMENT_NODE ? twins.get(node) : copy.importNode(node)).filter(Boolean);
    const twin = twins.get(slot);
    twin?.replaceWith(...(given.length ? given : twin.childNodes));
  }
  twins.get(host).replaceChildren(inside);
}
pair(document.body, copy.body);

// A form gives its own fields for any name that they have, and some would hide what Readability asks for.
copy.querySelectorAll('form :is(button, fieldset, img, input, object, output, select, textarea), [form]').forEach(e => ['name', 'id', 'form'].forEach(name => e.removeAttribute(name)));

// These say when it is from, and Readability takes them away.
const dated = copy.querySelector('[itemprop=datePublished], time[pubdate], article time[datetime], main time[datetime]');
const day = dated?.getAttribute('datetime') ?? dated?.getAttribute('content');
const found = new Readability(copy, { serializer: e => e }).parse();
if (!found?.content || found.length < 250) return null;

/** The places that a link of the article goes to. */
const targets = new Set();
const samePage = url => url.hash.length > 1 && url.href.split('#')[0] === document.URL.split('#')[0];
const parse = address => { try { return new URL(address, document.baseURI); } catch { return null; } };
for (const link of found.content.querySelectorAll('a[href]')) {
  const url = parse(link.getAttribute('href'));
  if (url && samePage(url)) targets.add(decode(url.hash.slice(1)));
}
function decode(text) { try { return decodeURIComponent(text); } catch { return text; } }

let left = MOST;
const present = o => Object.fromEntries(Object.entries(o).filter(([, value]) => value));
/** A list, because an element that is not wanted leaves its children in its place. */
function read(node, depth, inCode) {
  if (node.nodeType === Node.TEXT_NODE) return node.data ? [node.data] : [];
  if (node.nodeType !== Node.ELEMENT_NODE || left-- < 0) return [];
  const tag = node.localName;
  if (DROPPED.has(tag)) return [];
  if (depth > DEEPEST) return [node.textContent];
  const children = [];
  for (const child of node.childNodes) children.push(...read(child, depth + 1, inCode || tag === 'pre'));
  const attribute = name => node.getAttribute(name) ?? '';
  const id = attribute('id');
  const about = present({ id: targets.has(id) && id });
  switch (tag) {
    case 'a': {
      const url = parse(attribute('href'));
      const href = !attribute('href') || !url ? '' : samePage(url) ? '#' + decode(url.hash.slice(1)) : url.href;
      return [['a', { ...about, ...present({ href }) }, ...children]];
    }
    case 'img': {
      const src = attribute('src') || attribute('srcset').trim().split(/[\s,]+/)[0];
      const url = src && parse(src);
      // What is left with an empty picture was going to be put by a script.
      if (!url || (url.protocol === 'data:' && url.href.length < 200)) return [];
      return [['img', { ...about, src: url.href, ...present({ alt: attribute('alt'), width: attribute('width'), height: attribute('height') }) }]];
    }
    case 'iframe': {
      const url = parse(attribute('src'));
      return url?.protocol === 'https:' ? [['p', {}, ['a', { href: url.href }, `Contenido de ${url.hostname.replace(/^www\./, '')}`]]] : [];
    }
    case 'td': case 'th': return [[tag, { ...about, ...present({ colspan: attribute('colspan'), rowspan: attribute('rowspan') }) }, ...children]];
    case 'ol': return [[tag, { ...about, ...present({ start: attribute('start') }) }, ...children]];
  }
  if (BLOCKS.has(tag)) return inCode ? [...children, '\n'] : [['div', about, ...children]];
  return [[tag, about, ...children]];
}

const when = new Date(found.publishedTime ?? day ?? NaN);
return JSON.stringify({
  title: found.title || document.title,
  // Some give the address of the author.
  author: /^https?:/.test(found.byline ?? '') ? '' : found.byline ?? '',
  date: isNaN(when) ? '' : when.toLocaleDateString('es', { dateStyle: 'long' }),
  lang: document.documentElement.lang,
  rtl: getComputedStyle(document.body).direction === 'rtl',
  body: read(found.content, 0, false),
});
