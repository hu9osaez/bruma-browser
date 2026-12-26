//! How a .crx starts: 12 bytes, and then a header with the signatures and the identity. The rest of the file is a .zip.

use std::io::{self, Read};
use std::iter;

use crate::package::Id;
use crate::sha256::{Hash, Sha256};
use crate::signature;

pub const START: usize = 12;
/// The only one that Chrome still takes.
pub const VERSION: u32 = 3;

/// The version of the format and the length of the header. `None` when it is not a .crx.
pub fn read_start(start: &[u8; START]) -> Option<(u32, u64)> {
    let number = |at: usize| u32::from_le_bytes(start[at..at + 4].try_into().expect("four bytes"));
    (start.starts_with(b"Cr24")).then(|| (number(4), number(8).into()))
}

/// The identity that `header` proves for the .zip that `archive` reads, or `None`.
pub fn proven_id(header: &[u8], mut archive: impl Read) -> io::Result<Option<Id>> {
    let Some(header) = Header::read(header) else {
        return Ok(None);
    };
    let mut signed = header.start_signed();
    let mut part = vec![0; 1 << 16];
    loop {
        match archive.read(&mut part)? {
            0 => break,
            read => signed.add(&part[..read]),
        }
    }
    Ok(header.is_proven(&signed.finish()).then_some(header.id))
}

fn read_id(bytes: &[u8]) -> Option<Id> {
    Some(Id::from_bytes(bytes.try_into().ok()?))
}

// The numbers of the fields, as in `crx3.proto` of Chromium.
const RSA: u64 = 2;
const ELLIPTIC: u64 = 3;
const SIGNED: u64 = 10_000;
const ID: u64 = 1;
const KEY: u64 = 1;
const SIGNATURE: u64 = 2;

pub struct Header<'a> {
    pub id: Id,
    /// What every signature covers, besides the .zip.
    pub signed: &'a [u8],
    pub proofs: Vec<Proof<'a>>,
}

pub struct Proof<'a> {
    pub is_rsa: bool,
    /// A SubjectPublicKeyInfo.
    pub key: &'a [u8],
    pub signature: &'a [u8],
}

impl<'a> Header<'a> {
    /// Takes only a header that reads in one way: of two identities, one program could take the first and Chrome the last.
    pub fn read(header: &'a [u8]) -> Option<Self> {
        let header = all_fields(header)?;
        let signed = only(&header, SIGNED)?;
        let proofs = header.iter().filter_map(|&(number, proof)| {
            let is_rsa = number == RSA;
            (is_rsa || number == ELLIPTIC).then(|| {
                let proof = all_fields(proof)?;
                Some(Proof {
                    is_rsa,
                    key: only(&proof, KEY)?,
                    signature: only(&proof, SIGNATURE)?,
                })
            })
        });
        Some(Self {
            id: read_id(only(&all_fields(signed)?, ID)?)?,
            signed,
            proofs: proofs.collect::<Option<_>>()?,
        })
    }

    /// The hash of what the signatures cover, up to where the .zip starts.
    pub fn start_signed(&self) -> Sha256 {
        let mut signed = Sha256::new();
        signed.add(b"CRX3 SignedData\0");
        signed.add(&(self.signed.len() as u32).to_le_bytes());
        signed.add(self.signed);
        signed
    }

    /// Whether every signature is good, and one is of the key that the identity comes from.
    pub fn is_proven(&self, signed: &Hash) -> bool {
        let is_own = |proof: &Proof| Id::from_hash_of(proof.key) == self.id;
        self.proofs.iter().any(is_own)
            && self
                .proofs
                .iter()
                .all(|proof| signature::is_good(proof, signed))
    }
}

type Field<'a> = (u64, &'a [u8]);

fn only<'a>(fields: &[Field<'a>], wanted: u64) -> Option<&'a [u8]> {
    let mut found = fields.iter().filter(|(number, _)| *number == wanted);
    let (_, data) = found.next()?;
    found.next().is_none().then_some(data)
}

fn all_fields(message: &[u8]) -> Option<Vec<Field<'_>>> {
    fields(message).collect()
}

/// The fields of a protobuf message, which have to hold bytes. Everything in this header does. The first `None` inside
/// is where it stops making sense.
fn fields(mut message: &[u8]) -> impl Iterator<Item = Option<Field<'_>>> {
    fn number(message: &mut &[u8]) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = message.split_first()?;
            *message = rest;
            value |= u64::from(byte & 127) << shift;
            if byte & 128 == 0 {
                return Some(value);
            }
        }
        None
    }
    fn field<'a>(message: &mut &'a [u8]) -> Option<Field<'a>> {
        let tag = number(message)?;
        let length = number(message)?.try_into().ok()?;
        if tag & 7 != 2 {
            return None;
        }
        let (data, rest) = message.split_at_checked(length)?;
        *message = rest;
        Some((tag >> 3, data))
    }
    iter::from_fn(move || (!message.is_empty()).then(|| field(&mut message)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::{Made, Signer};

    #[test]
    fn only_the_key_of_an_identity_proves_it() {
        let made = Made::new();
        let proven = |signers: &[&Signer], zip: &[u8]| {
            proven_id(&made.signed_by(signers).header(), zip).unwrap()
        };
        let own = Some(Id::from_bytes(made.developer.id()));
        assert_eq!(proven(&[&made.developer], &made.zip), own);
        assert_eq!(proven(&[&made.store, &made.developer], &made.zip), own);
        assert_eq!(proven(&[&made.developer], &made.zip[1..]), None);
        assert_eq!(proven(&[&made.store], &made.zip), None);
        assert_eq!(proven(&[], &made.zip), None);
    }

    #[test]
    fn a_header_that_makes_no_sense_proves_nothing() {
        let made = Made::new();
        let header = made.good().header();
        for bad in [
            b"".as_slice(),
            &[0xff; 20],
            &header[1..],
            &header[..header.len() - 1],
        ] {
            assert_eq!(proven_id(bad, made.zip.as_slice()).unwrap(), None);
        }
    }
}
