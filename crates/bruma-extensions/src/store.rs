//! What the Chrome Web Store offers, and whether a package is the one that it published.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

use objc2::AnyThread;
use objc2_foundation::{NSData, NSString, NSURL, NSXMLDocument, NSXMLElement, NSXMLNodeOptions};

use crate::crx::{self, Header};
use crate::package::{Id, Result, UNREADABLE};
use crate::sha256::{Sha256, sha256};
use crate::signature;

pub use crate::sha256::Hash;

const NOT_IN_STORE: &str = "refused.not_in_store";
const NOT_OFFERED: &str = "refused.not_offered";
const STRANGE_ANSWER: &str = "refused.strange_answer";
const NOT_PUBLISHED: &str = "refused.not_published";

/// Of the key that the Chrome Web Store signs every package with, as in `crx_verifier.cc` of Chromium.
pub const PUBLISHER: Hash = [
    0x61, 0xf7, 0xf2, 0xa6, 0xbf, 0xcf, 0x74, 0xcd, 0x0b, 0xc1, 0xfe, 0x24, 0x97, 0xcc, 0x9b, 0x04,
    0x25, 0x4c, 0x65, 0x8f, 0x79, 0xf2, 0x14, 0x53, 0x92, 0x86, 0x7e, 0xa8, 0x36, 0x63, 0x67, 0xcf,
];

/// What the store has now for an extension.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub id: Id,
    pub version: String,
    pub url: String,
    pub hash: Hash,
}

impl Offer {
    /// Reads the answer to `question`.
    pub fn read(answer: &[u8], id: &Id) -> Result<Self> {
        let document = NSXMLDocument::initWithData_options_error(
            NSXMLDocument::alloc(),
            &NSData::with_bytes(answer),
            NSXMLNodeOptions::NodeLoadExternalEntitiesNever,
        );
        let root = document.ok().and_then(|document| document.rootElement());
        let root = root.ok_or(STRANGE_ANSWER)?;
        let apps = root.elementsForName(&NSString::from_str("app"));
        let app = apps
            .iter()
            .find(|app| attribute(app, "appid").as_deref() == Some(id.as_str()));
        let app = app.ok_or(STRANGE_ANSWER)?;
        match attribute(&app, "status").as_deref() {
            Some("ok") => {}
            Some("error-unknownApplication") => return Err(NOT_IN_STORE),
            _ => return Err(STRANGE_ANSWER),
        }
        let check = app.elementsForName(&NSString::from_str("updatecheck"));
        let check = check.firstObject().ok_or(STRANGE_ANSWER)?;
        match attribute(&check, "status").as_deref() {
            Some("ok") => {}
            Some("noupdate") => return Err(NOT_OFFERED),
            _ => return Err(STRANGE_ANSWER),
        }
        let offer = || {
            Some(Self {
                id: id.clone(),
                version: attribute(&check, "version").filter(|text| !text.trim().is_empty())?,
                url: attribute(&check, "codebase").filter(|url| is_https(url))?,
                hash: read_hash(&attribute(&check, "hash_sha256")?)?,
            })
        };
        offer().ok_or(STRANGE_ANSWER)
    }
}

fn attribute(element: &NSXMLElement, name: &str) -> Option<String> {
    let attribute = element.attributeForName(&NSString::from_str(name))?;
    Some(attribute.stringValue()?.to_string())
}

fn is_https(url: &str) -> bool {
    let url = NSURL::URLWithString(&NSString::from_str(url));
    url.is_some_and(|url| {
        let is = |scheme: &str| url.scheme().is_some_and(|s| s.to_string() == scheme);
        is("https") && url.host().is_some_and(|host| !host.is_empty())
    })
}

fn read_hash(text: &str) -> Option<Hash> {
    let digits = text.chars().map(|digit| digit.to_digit(16));
    let digits: Vec<u32> = digits.collect::<Option<_>>()?;
    let bytes = digits.chunks(2).map(|pair| (pair[0] << 4 | pair[1]) as u8);
    (digits.len() == 64).then(|| bytes.collect::<Vec<_>>().try_into().expect("32 bytes"))
}

/// The version of Chrome that Bruma says it is when it asks. The store does not give the packages that ask for a newer
/// Chrome than this one, so it has to move with the stable version of Chrome.
const CHROME: &str = "159.0.0.0";

/// The address that says what the store has for an extension.
pub fn question(id: &Id) -> String {
    let id = id.as_str();
    format!(
        "https://clients2.google.com/service/update2/crx?prodversion={CHROME}&acceptformat=crx3&x=id%3D{id}%26uc"
    )
}

/// Far more than the signatures of a package with tens of thousands of files.
const LONGEST_HEADER: u64 = 16 << 20;

/// Checks the bytes of a downloaded .crx, before anything reads what is inside: they are the ones of `offer`, every
/// signature is good, and one is of the key that its identity comes from and another one of `publisher`.
pub fn verify(file: &Path, offer: &Offer, publisher: &Hash) -> Result<()> {
    let mut file = File::open(file).map_err(|_| UNREADABLE)?;
    match is_published(&mut file, offer, publisher) {
        Ok(true) => Ok(()),
        // It ends before its header does.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => Err(NOT_PUBLISHED),
        Ok(false) => Err(NOT_PUBLISHED),
        Err(_) => Err(UNREADABLE),
    }
}

/// As `VerifyCrx3` of Chromium does when it wants the proof of the publisher.
fn is_published(file: &mut File, offer: &Offer, publisher: &Hash) -> std::io::Result<bool> {
    let mut start = [0; crx::START];
    file.read_exact(&mut start)?;
    let Some((crx::VERSION, length @ ..=LONGEST_HEADER)) = crx::read_start(&start) else {
        return Ok(false);
    };
    let mut header = Vec::new();
    file.by_ref().take(length).read_to_end(&mut header)?;
    if header.len() as u64 != length || looks_like_zip(&header) {
        return Ok(false);
    }
    let mut whole = Sha256::new();
    whole.add(&start);
    whole.add(&header);
    let Some(header) = Header::read(&header) else {
        return Ok(false);
    };
    let mut signed = Sha256::new();
    signed.add(b"CRX3 SignedData\0");
    signed.add(&(header.signed.len() as u32).to_le_bytes());
    signed.add(header.signed);

    // A package can have hundreds of megabytes.
    let mut part = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut part)?;
        if read == 0 {
            break;
        }
        whole.add(&part[..read]);
        signed.add(&part[..read]);
    }
    let signed = signed.finish();
    let has_key =
        |is_it: &dyn Fn(&[u8]) -> bool| header.proofs.iter().any(|proof| is_it(proof.key));
    Ok(whole.finish() == offer.hash
        && header.id == offer.id
        && has_key(&|key| Id::from_hash_of(key) == header.id)
        && has_key(&|key| sha256(key) == *publisher)
        && header
            .proofs
            .iter()
            .all(|proof| signature::is_good(proof, &signed)))
}

/// Whether a program that looks for the end of a .zip could find one here. Chrome does not take such a header.
fn looks_like_zip(header: &[u8]) -> bool {
    let is_end = |mark: &[u8]| matches!(mark, b"PK\x05\x06" | b"PK\x06\x07" | b"PK\x06\x06");
    header.windows(4).any(is_end)
}

/// The extension that a page of the store is about, from the path of its address.
pub fn shown_in(path: &str) -> Option<Id> {
    let mut parts = path.strip_prefix("/detail/")?.split('/');
    let first = parts.next().filter(|part| !part.is_empty())?;
    // The one that publishes chooses the name before the identity, and it can look like the identity of another one.
    parts
        .next()
        .and_then(Id::parse)
        .or_else(|| Id::parse(first))
}

/// What happened with the extensions that somebody tried.
const PROBLEMS: &[(&str, &str)] = &[
    // Tampermonkey.
    (
        "dhdgffkkebhmkfjojejmpbldmpobfkfo",
        "problems.does_not_start",
    ),
    // Violentmonkey.
    (
        "jinjaccalgkegednnccohejagnlnfdag",
        "problems.runs_no_scripts",
    ),
    // Stylus.
    ("clngdbkpkpeebahjckkjfobafhncgmne", "problems.does_not_work"),
    // Return YouTube Dislike.
    ("gebbhagfogifgggkldgodflihgfeippi", "problems.no_dislikes"),
];

/// The name of a text that says what does not work in Bruma, for the extensions that somebody tried. `why` of
/// `package` says it.
pub fn known_problem(id: &Id) -> Option<&'static str> {
    let known = PROBLEMS.iter().find(|(known, _)| *known == id.as_str());
    known.map(|(_, problem)| *problem)
}

/// Compares versions as Chrome does. One that Chrome would not take is not older than any, nor any older than it.
pub fn is_older(version: &str, than: &str) -> bool {
    matches!((read_version(version), read_version(than)), (Some(a), Some(b)) if a < b)
}

/// Up to four numbers. The ones that are missing are 0.
fn read_version(text: &str) -> Option<[u32; 4]> {
    let mut version = [0; 4];
    for (at, part) in text.split('.').enumerate() {
        // `parse` takes a sign.
        let is_number = part.bytes().all(|digit| digit.is_ascii_digit());
        *version.get_mut(at)? = part.parse().ok().filter(|_| is_number)?;
    }
    Some(version)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicU32, Ordering};

    use objc2_core_foundation::{CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType};
    use objc2_security::{
        SecKey, kSecAttrKeySizeInBits, kSecAttrKeyType, kSecAttrKeyTypeECSECPrimeRandom,
        kSecAttrKeyTypeRSA, kSecKeyAlgorithmECDSASignatureMessageX962SHA256,
        kSecKeyAlgorithmRSASignatureMessagePKCS1v15SHA256,
    };

    use super::*;
    use crate::package::why;

    fn id(text: &str) -> Id {
        Id::parse(text).unwrap()
    }

    const DARK_READER: &str = "eimadpbcbfnmbkopoojfekhnkhdbieeh";

    /// What the store answers, with this inside of the application.
    fn answer(status: &str, check: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><gupdate xmlns="http://www.google.com/update2/response" protocol="2.0" server="prod"><daystart elapsed_days="7299"/><app appid="{DARK_READER}" cohort="1::" status="{status}">{check}</app></gupdate>"#
        )
    }

    const CHECK: &str = r#"<updatecheck _esbAllowlist="true" codebase="https://clients2.googleusercontent.com/crx/blobs/A/B.crx?a=1&amp;b=2" fp="" hash_sha256="7fd7c9bd78d7a4bff7880758a1179761b854c6d8bb052c4c7a633e31836e4770" protected="0" size="866763" status="ok" version="4.9.138"/>"#;

    fn read(answer: &str) -> Result<Offer> {
        Offer::read(answer.as_bytes(), &id(DARK_READER))
    }

    #[test]
    fn reads_what_the_store_offers() {
        let offer = read(&answer("ok", CHECK)).unwrap();
        assert_eq!(offer.id.as_str(), DARK_READER);
        assert_eq!(offer.version, "4.9.138");
        assert_eq!(
            offer.url,
            "https://clients2.googleusercontent.com/crx/blobs/A/B.crx?a=1&b=2"
        );
        assert_eq!(offer.hash[..4], [0x7f, 0xd7, 0xc9, 0xbd]);
        assert_eq!(offer.hash[28..], [0x83, 0x6e, 0x47, 0x70]);
    }

    #[test]
    fn says_why_the_store_offers_nothing() {
        let unknown = read(&answer("error-unknownApplication", ""));
        assert_eq!(unknown, Err(NOT_IN_STORE));
        let withdrawn = read(&answer("ok", r#"<updatecheck status="noupdate"/>"#));
        assert_eq!(withdrawn, Err(NOT_OFFERED));
        for (reason, text) in [
            (
                NOT_IN_STORE,
                "La Chrome Web Store no conoce esta extensión.",
            ),
            (
                NOT_PUBLISHED,
                "El paquete no es el que publicó la Chrome Web Store.",
            ),
        ] {
            assert_eq!(why(reason), text);
        }
    }

    #[test]
    fn does_not_take_an_answer_that_makes_no_sense() {
        let good = answer("ok", CHECK);
        let hash = "7fd7c9bd78d7a4bff7880758a1179761b854c6d8bb052c4c7a633e31836e4770";
        for (part, other) in [
            (DARK_READER, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            ("</gupdate>", ""),
            (r#""1::" status="ok""#, r#""1::" status="restricted""#),
            (r#""1::" status="ok""#, r#""1::""#),
            (r#"size="866763" status="ok""#, r#"status="error-internal""#),
            (r#"size="866763" status="ok""#, ""),
            ("updatecheck", "manifest"),
            ("https:", "http:"),
            ("https:", "file:"),
            ("https://clients2.googleusercontent.com", ""),
            ("https://clients2.googleusercontent.com", "https://"),
            ("4.9.138", ""),
            ("4.9.138", " "),
            ("version=\"4", "other=\"4"),
            (hash, ""),
            (hash, &hash[2..]),
            (hash, &format!("{hash}00")),
            (hash, &hash.replace("7f", "+f")),
            (hash, &hash.replace("7f", "ñ")),
            ("hash_sha256", "hash"),
        ] {
            let bad = good.replace(part, other);
            assert_ne!(bad, good, "{part}");
            assert_eq!(read(&bad), Err(STRANGE_ANSWER), "{part} -> {other}");
        }
        for bad in ["", "<", "<!DOCTYPE html><p>Sorry", "{}"] {
            assert_eq!(read(bad), Err(STRANGE_ANSWER), "{bad}");
        }
    }

    #[test]
    fn an_answer_cannot_bring_another_file() {
        let app = answer("ok", CHECK);
        let app = &app[app.find("<app").unwrap()..app.find("</gupdate>").unwrap()];
        let file = File::new(app.as_bytes());
        let address = file.0.display();
        let bad = format!(
            r#"<!DOCTYPE gupdate [<!ENTITY other SYSTEM "file://{address}">]><gupdate>&other;</gupdate>"#
        );
        assert_eq!(read(&bad), Err(STRANGE_ANSWER));
    }

    #[test]
    fn asks_about_one_extension() {
        assert_eq!(
            question(&id(DARK_READER)),
            "https://clients2.google.com/service/update2/crx?prodversion=159.0.0.0&acceptformat=crx3&x=id%3Deimadpbcbfnmbkopoojfekhnkhdbieeh%26uc"
        );
    }

    #[test]
    fn a_page_of_the_store_shows_an_extension() {
        let other = "a".repeat(32);
        for path in [
            "/detail/dark-reader/{}",
            "/detail/dark-reader/{}/",
            "/detail/dark-reader/{}/reviews",
            "/detail/{}",
            "/detail/{}/",
            "/detail/{}/reviews",
            "/detail/%E6%9A%97/{}",
            // Its name is the identity of another one.
            &format!("/detail/{other}/{{}}"),
        ] {
            let path = path.replace("{}", DARK_READER);
            assert_eq!(shown_in(&path), Some(id(DARK_READER)), "{path}");
        }
        for path in [
            "",
            "/",
            "/{}",
            "/detail",
            "/detail/",
            "/detail/dark-reader",
            "/detail//{}",
            "/detail/a/b/{}",
            "/detail/dark-reader/{}a",
            "/category/{}",
            "/es/detail/dark-reader/{}",
            "/details/dark-reader/{}",
            "detail/dark-reader/{}",
        ] {
            let path = path.replace("{}", DARK_READER);
            assert_eq!(shown_in(&path), None, "{path}");
        }
    }

    #[test]
    fn says_what_happened_with_the_ones_that_were_tried() {
        for (tried, text) in [
            (
                "dhdgffkkebhmkfjojejmpbldmpobfkfo",
                "Cuando la probamos en Bruma, no llegó a iniciar.",
            ),
            (
                "jinjaccalgkegednnccohejagnlnfdag",
                "Cuando la probamos en Bruma, se abría pero no ejecutaba ningún script.",
            ),
            (
                "clngdbkpkpeebahjckkjfobafhncgmne",
                "Cuando la probamos en Bruma, no funcionó.",
            ),
            (
                "gebbhagfogifgggkldgodflihgfeippi",
                "Cuando la probamos en Bruma, no mostraba el número de «No me gusta».",
            ),
        ] {
            assert_eq!(why(known_problem(&id(tried)).unwrap()), text);
        }
        assert_eq!(known_problem(&id(DARK_READER)), None);
    }

    #[test]
    fn versions_compare_as_numbers() {
        for (old, new) in [
            ("4.9.9", "4.10"),
            ("1", "1.0.0.1"),
            ("1.2.3.4", "2"),
            ("0.9", "0.10"),
        ] {
            assert!(is_older(old, new), "{old} {new}");
            assert!(!is_older(new, old), "{new} {old}");
        }
        for (one, same) in [("1", "1.0.0.0"), ("1.2", "1.2"), ("1.02", "1.2")] {
            assert!(!is_older(one, same) && !is_older(same, one));
        }
        for strange in [
            "",
            "1.",
            "1.2.3.4.5",
            "1.0-beta",
            "+1",
            "1.99999999999",
            "x",
        ] {
            for version in ["0", "9999"] {
                assert!(!is_older(strange, version), "{strange}");
                assert!(!is_older(version, strange), "{strange}");
            }
        }
    }

    /// A file of its own that goes away.
    struct File(std::path::PathBuf);

    impl File {
        fn new(bytes: &[u8]) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("bruma-store-{}-{next}", std::process::id());
            let file = std::env::temp_dir().join(name);
            fs::write(&file, bytes).unwrap();
            Self(file)
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn element(kind: u8, data: &[u8]) -> Vec<u8> {
        let length = data.len() as u16;
        let [high, low] = length.to_be_bytes();
        let length: &[u8] = match length {
            0..128 => &[low],
            128..256 => &[0x81, low],
            _ => &[0x82, high, low],
        };
        [&[kind], length, data].concat()
    }

    struct Signer {
        is_rsa: bool,
        key: CFRetained<SecKey>,
        /// Its SubjectPublicKeyInfo.
        info: Vec<u8>,
    }

    impl Signer {
        fn rsa(bits: i32) -> Self {
            let algorithm = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01\x05\x00";
            Self::new(true, bits, algorithm)
        }

        fn elliptic() -> Self {
            let algorithm =
                b"\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07";
            Self::new(false, 256, algorithm)
        }

        fn new(is_rsa: bool, bits: i32, algorithm: &[u8]) -> Self {
            let bits = CFNumber::new_i32(bits);
            // SAFETY: the attributes have the types that the function wants. The key stays in memory.
            let (key, public) = unsafe {
                let kind = if is_rsa {
                    kSecAttrKeyTypeRSA
                } else {
                    kSecAttrKeyTypeECSECPrimeRandom
                };
                let attributes = CFDictionary::<CFString, CFType>::from_slices(
                    &[kSecAttrKeyType, kSecAttrKeySizeInBits],
                    &[kind.as_ref(), bits.as_ref()],
                );
                let key = SecKey::new_random_key(attributes.as_opaque(), null_mut()).unwrap();
                let public = key.public_key().unwrap();
                (key, public.external_representation(null_mut()).unwrap())
            };
            let bits = element(3, &[&[0], &*public.to_vec()].concat());
            Self {
                is_rsa,
                key,
                info: element(0x30, &[element(0x30, algorithm), bits].concat()),
            }
        }

        fn id(&self) -> [u8; 16] {
            sha256(&self.info)[..16].try_into().unwrap()
        }

        fn sign(&self, data: &[u8]) -> Vec<u8> {
            // SAFETY: the algorithm is one of the key.
            let signature = unsafe {
                let algorithm = if self.is_rsa {
                    kSecKeyAlgorithmRSASignatureMessagePKCS1v15SHA256
                } else {
                    kSecKeyAlgorithmECDSASignatureMessageX962SHA256
                };
                let data = CFData::from_bytes(data);
                self.key.signature(algorithm, &data, null_mut())
            };
            signature.unwrap().to_vec()
        }
    }

    fn field(number: u64, data: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for mut value in [number << 3 | 2, data.len() as u64] {
            while value > 127 {
                bytes.push(value as u8 | 128);
                value >>= 7;
            }
            bytes.push(value as u8);
        }
        [&bytes, data].concat()
    }

    #[derive(Clone)]
    struct Proof {
        field: u64,
        key: Vec<u8>,
        signature: Vec<u8>,
    }

    /// The parts of a package, to change them.
    #[derive(Clone)]
    struct Parts {
        id: [u8; 16],
        /// More of what is signed.
        more: Vec<u8>,
        proofs: Vec<Proof>,
        /// More of the header, that nobody signs.
        unsigned: Vec<u8>,
        zip: Vec<u8>,
    }

    impl Parts {
        fn new(id: [u8; 16], signers: &[&Signer], zip: &[u8]) -> Self {
            Self::with_more(id, Vec::new(), signers, zip)
        }

        fn with_more(id: [u8; 16], more: Vec<u8>, signers: &[&Signer], zip: &[u8]) -> Self {
            let mut parts = Self {
                id,
                more,
                proofs: Vec::new(),
                unsigned: Vec::new(),
                zip: zip.into(),
            };
            let signed = parts.signed();
            let length = (signed.len() as u32).to_le_bytes();
            let data = [b"CRX3 SignedData\0", &length[..], &signed, zip].concat();
            parts.proofs = Vec::from_iter(signers.iter().map(|signer| Proof {
                field: if signer.is_rsa { 2 } else { 3 },
                key: signer.info.clone(),
                signature: signer.sign(&data),
            }));
            parts
        }

        fn signed(&self) -> Vec<u8> {
            [field(1, &self.id), self.more.clone()].concat()
        }

        fn header(&self) -> Vec<u8> {
            let proofs = self.proofs.iter().map(|proof| {
                let parts = [field(1, &proof.key), field(2, &proof.signature)];
                field(proof.field, &parts.concat())
            });
            let mut header = proofs.collect::<Vec<_>>().concat();
            header.extend(field(10_000, &self.signed()));
            header.extend(&self.unsigned);
            header
        }

        fn bytes(&self) -> Vec<u8> {
            let header = self.header();
            let length = (header.len() as u32).to_le_bytes();
            [b"Cr24\x03\0\0\0", &length[..], &header, &self.zip].concat()
        }
    }

    /// Someone who makes an extension, and the store.
    struct Made {
        developer: Signer,
        store: Signer,
        zip: Vec<u8>,
    }

    impl Made {
        fn new() -> Self {
            Self {
                developer: Signer::rsa(1024),
                store: Signer::elliptic(),
                // More than what is read at once.
                zip: (0..100_000u32).map(|n| (n % 251) as u8).collect(),
            }
        }

        fn good(&self) -> Parts {
            self.signed_by(&[&self.developer, &self.store])
        }

        fn signed_by(&self, signers: &[&Signer]) -> Parts {
            Parts::new(self.developer.id(), signers, &self.zip)
        }

        fn offer(&self, package: &[u8]) -> Offer {
            Offer {
                id: Id::from_bytes(self.developer.id()),
                version: "1".into(),
                url: String::new(),
                hash: sha256(package),
            }
        }

        /// Checks these bytes when the store says that they are the ones it has.
        fn verify(&self, package: &[u8]) -> Result<()> {
            self.verify_as(package, &self.offer(package))
        }

        fn verify_as(&self, package: &[u8], offer: &Offer) -> Result<()> {
            verify(&File::new(package).0, offer, &sha256(&self.store.info))
        }
    }

    #[test]
    fn takes_what_the_store_published() {
        let mut made = Made::new();
        assert_eq!(made.verify(&made.good().bytes()), Ok(()));
        let more = Signer::rsa(2048);
        let three = made.signed_by(&[&more, &made.developer, &made.store]);
        assert_eq!(made.verify(&three.bytes()), Ok(()));
        made.developer = Signer::elliptic();
        assert_eq!(made.verify(&made.good().bytes()), Ok(()));
    }

    #[test]
    fn refuses_other_bytes() {
        let made = Made::new();
        let good = made.good();
        let offer = made.offer(&good.bytes());

        let mut changed = good.clone();
        changed.zip[70_000] ^= 1;
        assert_eq!(made.verify_as(&changed.bytes(), &offer), Err(NOT_PUBLISHED));
        // Whoever changed it can also say so in the answer of the store, and has no key.
        assert_eq!(made.verify(&changed.bytes()), Err(NOT_PUBLISHED));

        // The signatures do not cover this, and the hash does.
        let mut unsigned = good.clone();
        unsigned.unsigned = field(4, b"more");
        assert_eq!(made.verify(&unsigned.bytes()), Ok(()));
        assert_eq!(
            made.verify_as(&unsigned.bytes(), &offer),
            Err(NOT_PUBLISHED)
        );
    }

    #[test]
    fn refuses_what_the_store_did_not_sign() {
        let made = Made::new();
        let alone = made.signed_by(&[&made.developer]);
        assert_eq!(made.verify(&alone.bytes()), Err(NOT_PUBLISHED));
        let stranger = Signer::elliptic();
        let other = made.signed_by(&[&made.developer, &stranger]);
        assert_eq!(made.verify(&other.bytes()), Err(NOT_PUBLISHED));

        // The key of the store is not a secret.
        let mut borrowed = other.clone();
        borrowed.proofs[1].key = made.store.info.clone();
        assert_eq!(made.verify(&borrowed.bytes()), Err(NOT_PUBLISHED));
        borrowed.proofs[1].signature.clear();
        assert_eq!(made.verify(&borrowed.bytes()), Err(NOT_PUBLISHED));
    }

    #[test]
    fn refuses_another_extension() {
        let made = Made::new();
        let stranger = Signer::rsa(1024);
        // One of the store, that is not the one of the offer.
        let other = Parts::new(stranger.id(), &[&stranger, &made.store], &made.zip);
        assert_eq!(made.verify(&other.bytes()), Err(NOT_PUBLISHED));
        // It says that it is the one of the offer, and does not have its key.
        let false_id = made.signed_by(&[&stranger, &made.store]);
        assert_eq!(made.verify(&false_id.bytes()), Err(NOT_PUBLISHED));
    }

    #[test]
    fn refuses_one_bad_signature_among_good_ones() {
        let made = Made::new();
        let (rsa, elliptic) = (Signer::rsa(2048), Signer::elliptic());
        let good = made.signed_by(&[&made.developer, &made.store, &rsa, &elliptic]);
        assert_eq!(made.verify(&good.bytes()), Ok(()));
        for at in 0..4 {
            let mut bad = good.clone();
            bad.proofs[at].signature[40] ^= 1;
            assert_eq!(made.verify(&bad.bytes()), Err(NOT_PUBLISHED), "{at}");
        }
        // Good signatures of keys that are not written as they have to be.
        type Change = fn(&mut Proof);
        let changes: [(&str, Change); 9] = [
            ("more at the end", |proof| proof.key.push(0)),
            ("more inside", |proof| {
                let length = if proof.field == 2 { 3 } else { 1 };
                proof.key[length] += 1;
                proof.key.push(0);
            }),
            ("a length with more bytes than it needs", |proof| {
                let longer: &[u8] = if proof.field == 2 {
                    &[0x83, 0]
                } else {
                    &[0x81, proof.key[1]]
                };
                proof.key.splice(1..2, longer.iter().copied());
            }),
            ("cut", |proof| proof.key.truncate(20)),
            ("empty", |proof| proof.key.clear()),
            ("another algorithm", |proof| {
                let start = proof.key.iter().position(|byte| *byte == 6);
                let at = start.unwrap() + 2;
                proof.key[at] ^= 1;
            }),
            ("another kind of key", |proof| proof.field ^= 1),
            ("another kind of element", |proof| proof.key[0] = 0x31),
            ("bits that are left", |proof| {
                // Where the bits start in a key of 2048 bits and in one of P-256.
                let at = if proof.field == 2 { 23 } else { 25 };
                assert_eq!(proof.key[at], 0);
                proof.key[at] = 1;
            }),
        ];
        for (name, change) in changes {
            for at in [2, 3] {
                let mut bad = good.clone();
                change(&mut bad.proofs[at]);
                assert_eq!(made.verify(&bad.bytes()), Err(NOT_PUBLISHED), "{name} {at}");
            }
        }
    }

    #[test]
    fn refuses_a_header_that_reads_in_two_ways() {
        let made = Made::new();
        let both = [&made.developer, &made.store];
        let two_ids = field(1, &[7; 16]);
        let two_ids = Parts::with_more(made.developer.id(), two_ids, &both, &made.zip);
        assert_eq!(made.verify(&two_ids.bytes()), Err(NOT_PUBLISHED));

        for (name, unsigned) in [
            ("two signed parts", field(10_000, &field(1, &[7; 16]))),
            ("the end of a .zip", field(4, b"PK\x05\x06")),
            ("the end of a large .zip", field(4, b"PK\x06\x06")),
            ("where that end is", field(4, b"PK\x06\x07")),
            ("a number", vec![0x20, 0]),
            ("a field that does not end", vec![0x22, 9, 1]),
            ("too long", field(4, &vec![0; 16 << 20])),
        ] {
            let mut bad = made.good();
            bad.unsigned = unsigned;
            assert_eq!(made.verify(&bad.bytes()), Err(NOT_PUBLISHED), "{name}");
        }
    }

    #[test]
    fn refuses_a_package_that_is_cut_or_lies_about_its_length() {
        let mut made = Made::new();
        made.zip.clear();
        let good = made.good().bytes();
        assert_eq!(made.verify(&good), Ok(()));
        for length in 0..good.len() {
            assert_eq!(made.verify(&good[..length]), Err(NOT_PUBLISHED), "{length}");
        }
        let header = (good.len() - crx::START) as u32;
        for length in [0, 1, header - 1, header + 1, 1 << 24, 1 << 31, u32::MAX] {
            let mut bad = good.clone();
            bad[8..12].copy_from_slice(&length.to_le_bytes());
            assert_eq!(made.verify(&bad), Err(NOT_PUBLISHED), "{length}");
        }
        for (at, byte) in [(0, b'c'), (2, b'O'), (4, 2), (4, 4), (7, 1)] {
            let mut bad = good.clone();
            bad[at] = byte;
            assert_eq!(made.verify(&bad), Err(NOT_PUBLISHED), "{at}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_a_false_one() {
        let made = Made::new();
        let offer = made.offer(b"");
        for file in ["/nowhere/a.crx", "/"] {
            assert_eq!(
                verify(Path::new(file), &offer, &PUBLISHER),
                Err("refused.unreadable")
            );
        }
    }
}
