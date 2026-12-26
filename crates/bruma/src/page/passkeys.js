(() => {
  const credential = window.PublicKeyCredential, native = credential?.getClientCapabilities;
  if (!native) return;
  credential.getClientCapabilities = async function getClientCapabilities() {
    // Read in each call: an extension with passkeys puts its own answer there after this runs.
    const [can, fills, verifies] = await Promise.all([
      native.call(credential),
      credential.isConditionalMediationAvailable(),
      credential.isUserVerifyingPlatformAuthenticatorAvailable(),
    ]);
    const limits = { userVerifyingPlatformAuthenticator: verifies, passkeyPlatformAuthenticator: fills || verifies };
    for (const name in can) can[name] &&= limits[name] ?? fills;
    return can;
  };
})();
