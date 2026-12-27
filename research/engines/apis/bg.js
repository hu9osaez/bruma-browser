// Tells site.mjs which extension APIs the engine gives to a background with every permission.
const root = globalThis.browser?.runtime ? globalThis.browser : globalThis.chrome;
const members = (value, name, deep, list) => {
  for (const key of new Set([...Object.getOwnPropertyNames(value), ...Object.getOwnPropertyNames(Object.getPrototypeOf(value) ?? {})])) {
    if (key in Object.prototype) continue;
    let member; try { member = value[key]; } catch { continue; }
    if (member === undefined || member === null) continue;
    const path = name ? `${name}.${key}` : key;
    if (typeof member === 'function') list.push(path);
    else if (typeof member === 'object') {
      if (typeof member.addListener === 'function') list.push(path);
      else if (deep < 2 && !Array.isArray(member) && !/^[A-Z][A-Za-z]*$/.test(key)) members(member, path, deep + 1, list);
    }
  }
  return list;
};
const said = members(root, '', 0, []).filter(path => path.includes('.')).sort();
fetch('http://localhost:8765/__report', { method: 'POST', mode: 'no-cors', body: JSON.stringify({ kind: 'apis', url: root.runtime.getURL(''), ua: navigator.userAgent, results: said }) });
