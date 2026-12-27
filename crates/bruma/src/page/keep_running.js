// WebKit never suspends a page that owes an answer to the app. This one only comes when Bruma lets the page go, or when the
// document leaves the screen.
return new Promise(done => {
  // While a document gives way to the next one, Bruma can ask twice.
  globalThis.brumaLetGo?.();
  const end = () => { removeEventListener('pagehide', end); done(); };
  globalThis.brumaLetGo = end;
  addEventListener('pagehide', end);
});
