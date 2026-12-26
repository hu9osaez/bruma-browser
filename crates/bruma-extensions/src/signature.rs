//! Whether a signature is good, with the Security framework of macOS.

use std::ptr::null_mut;

use objc2_core_foundation::{CFData, CFDictionary, CFRetained};
use objc2_security::{
    SecKey, kSecAttrKeyClass, kSecAttrKeyClassPublic, kSecAttrKeyType,
    kSecAttrKeyTypeECSECPrimeRandom, kSecAttrKeyTypeRSA,
    kSecKeyAlgorithmECDSASignatureDigestX962SHA256,
    kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA256,
};

use crate::crx::Proof;
use crate::sha256::Hash;

/// Whether `proof` signs the data that has this hash.
pub fn is_good(proof: &Proof, signed: &Hash) -> bool {
    // SAFETY: these are constants of the system.
    let (kind, info, algorithm) = unsafe {
        if proof.is_rsa {
            (
                kSecAttrKeyTypeRSA,
                RSA,
                kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA256,
            )
        } else {
            (
                kSecAttrKeyTypeECSECPrimeRandom,
                P256,
                kSecKeyAlgorithmECDSASignatureDigestX962SHA256,
            )
        }
    };
    let Some(key) = bare_key(proof.key, info) else {
        return false;
    };
    // SAFETY: the attributes have the types that the function wants, and it can be told not to say the error.
    let key: Option<CFRetained<SecKey>> = unsafe {
        let attributes = CFDictionary::from_slices(
            &[kSecAttrKeyType, kSecAttrKeyClass],
            &[kind, kSecAttrKeyClassPublic],
        );
        SecKey::with_data(&CFData::from_bytes(key), attributes.as_opaque(), null_mut())
    };
    key.is_some_and(|key| {
        let (signed, signature) = (
            CFData::from_bytes(signed),
            CFData::from_bytes(proof.signature),
        );
        // SAFETY: as above.
        unsafe { key.verify_signature(algorithm, &signed, &signature, null_mut()) }
    })
}

const SEQUENCE: u8 = 0x30;
const BIT_STRING: u8 = 3;
/// `rsaEncryption` and a null, in DER.
const RSA: &[u8] = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01\x05\x00";
/// `id-ecPublicKey` and `prime256v1`, in DER.
const P256: &[u8] = b"\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07";

/// The key inside a SubjectPublicKeyInfo of that algorithm, which is the part that `SecKey` takes.
fn bare_key<'a>(mut info: &'a [u8], algorithm: &[u8]) -> Option<&'a [u8]> {
    let mut parts = element(&mut info, SEQUENCE)?;
    let found = element(&mut parts, SEQUENCE)?;
    let bits = element(&mut parts, BIT_STRING)?;
    // The first byte says how many bits at the end are not of the key.
    let (unused, key) = bits.split_first()?;
    let valid = info.is_empty() && parts.is_empty() && found == algorithm && *unused == 0;
    valid.then_some(key)
}

/// Takes from `data` one element of DER, which has to be of that kind. A length has only one valid way to be written.
fn element<'a>(data: &mut &'a [u8], kind: u8) -> Option<&'a [u8]> {
    let rest = data.strip_prefix(&[kind])?;
    let (length, rest) = match rest {
        [short @ 0..=0x7f, rest @ ..] => ((*short).into(), rest),
        [0x81, long @ 0x80..=0xff, rest @ ..] => ((*long).into(), rest),
        [0x82, high @ 1..=0xff, low, rest @ ..] => (u16::from_be_bytes([*high, *low]).into(), rest),
        _ => return None,
    };
    let (element, rest) = rest.split_at_checked(length)?;
    *data = rest;
    Some(element)
}
