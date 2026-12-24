// What extensions made for Chrome expect and WebKit does not have. It runs before any script of an extension.
if (globalThis.chrome?.runtime) {
  for (const name of ['dispose', 'asyncDispose']) {
    if (!Symbol[name]) Object.defineProperty(Symbol, name, { value: Symbol(`Symbol.${name}`) });
  }
  const { scripting, declarativeNetRequest: rules } = chrome;
  // WebKit makes these objects again once nobody holds them, and what was added is lost. The array holds them.
  globalThis[Symbol.for('bruma.kept')] = [chrome, scripting, rules];
  if (scripting && !scripting.ExecutionWorld) {
    scripting.ExecutionWorld = Object.freeze({ ISOLATED: 'ISOLATED', MAIN: 'MAIN' });
  }

  // `fit_rule` in package.rs does the same for the rules in the package, and says why.
  const fit = rule => {
    const { requestDomains, ...rest } = rule.condition ?? {};
    if (!requestDomains || !rest.regexFilter) return [rule];
    const isForPages = String(rest.resourceTypes) === 'main_frame' && !rest.initiatorDomains;
    return isForPages ? [{ ...rule, condition: { ...rest, initiatorDomains: requestDomains } }] : [];
  };
  for (const name of ['updateDynamicRules', 'updateSessionRules']) {
    const update = rules?.[name];
    // An assignment does nothing to what WebKit's objects have.
    if (update) Object.defineProperty(rules, name, {
      value(options, ...rest) {
        const addRules = options?.addRules?.flatMap?.(fit);
        return update.call(rules, addRules ? { ...options, addRules } : options, ...rest);
      },
    });
  }
}
