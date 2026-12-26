// Takes what `store.js` asks to Bruma, from the world of the scripts of Bruma, which no page can enter. `store.rs` calls it
// with the origin of the store.
origin => {
  if (location.origin !== origin) return;
  const tell = (name, what) => document.dispatchEvent(new CustomEvent(name, { detail: JSON.stringify(what) }));
  document.addEventListener('bruma-store-ask', async ({ detail }) => {
    const { number, call, id } = JSON.parse(detail);
    const answer = await webkit.messageHandlers.store.postMessage(JSON.stringify({ call, id }));
    tell('bruma-store-answer', { number, ...JSON.parse(answer) });
  });
  globalThis.brumaStoreChanged = change => { tell('bruma-store-change', change); };
}
