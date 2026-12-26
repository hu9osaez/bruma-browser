//! How a .crx starts: 12 bytes, and then a header with the signatures and the identity. The rest of the file is a .zip.

use std::iter;

use crate::package::Id;

/// How many bytes `read_start` wants.
pub const START: usize = 12;
/// The only one that Chrome still takes.
pub const VERSION: u32 = 3;

/// The version of the format and the length of the header. `None` when it is not a .crx.
pub fn read_start(start: &[u8; START]) -> Option<(u32, u64)> {
    let number = |at: usize| u32::from_le_bytes(start[at..at + 4].try_into().expect("four bytes"));
    (start.starts_with(b"Cr24")).then(|| (number(4), number(8).into()))
}

/// Who the header says that the extension is. Nothing here checks it.
pub fn signed_id(header: &[u8]) -> Option<Id> {
    let first = |message, wanted| {
        let mut found = fields(message).map_while(|field| field);
        found.find_map(|(number, data)| (number == wanted).then_some(data))
    };
    read_id(first(first(header, SIGNED)?, ID)?)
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
    /// Takes only a header that reads in one way: `signed_id` takes the first of two identities, and Chrome the last.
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

    #[test]
    fn the_header_of_a_crx_has_an_identity() {
        let id: Vec<u8> = (0..16).map(|n| n * 17).collect();
        let field = |tag: &[u8], data: &[u8]| [tag, &[data.len() as u8], data].concat();
        let signed = field(&[0x82, 0xf1, 0x04], &field(&[0x0a], &id));
        let header = [field(&[0x12], b"a signature"), signed].concat();
        let found = signed_id(&header).unwrap();
        assert_eq!(found.as_str(), "aabbccddeeffgghhiijjkkllmmnnoopp");
        assert_eq!(signed_id(&header[..header.len() - 1]), None);
        assert_eq!(signed_id(b""), None);
        assert_eq!(signed_id(&[0xff; 20]), None);
    }
}
