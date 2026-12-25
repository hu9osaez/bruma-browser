// The body of an async function. Makes the video that a person most likely means float, and says whether it does.
const find = root => [...root.querySelectorAll('*')].flatMap(one => one.localName === 'video' ? [one] : one.shadowRoot ? find(one.shadowRoot) : []);
const size = one => { const { width, height } = one.getBoundingClientRect(); return width * height; };
const videos = find(document).filter(one => one.videoWidth);
videos.sort((a, b) => a.paused - b.paused || size(b) - size(a));
if (!videos.length) return false;
await videos[0].requestPictureInPicture();
return true;
