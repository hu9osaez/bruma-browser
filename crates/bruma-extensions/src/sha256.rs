//! SHA-256 of macOS, for data that comes in pieces.

use std::ffi::{c_int, c_uchar, c_uint, c_void};

pub type Hash = [u8; 32];

/// `CC_SHA256_CTX` of CommonCrypto.
#[repr(C)]
struct State {
    count: [u32; 2],
    hash: [u32; 8],
    pending: [u32; 16],
}

pub struct Sha256(State);

impl Sha256 {
    pub fn new() -> Self {
        let mut state = State {
            count: [0; 2],
            hash: [0; 8],
            pending: [0; 16],
        };
        // SAFETY: the function writes a state.
        unsafe { CC_SHA256_Init(&mut state) };
        Self(state)
    }

    pub fn add(&mut self, data: &[u8]) {
        // The length that it takes has 32 bits.
        for part in data.chunks(1 << 30) {
            // SAFETY: the state is one that `CC_SHA256_Init` made, and the function reads `part`.
            unsafe { CC_SHA256_Update(&mut self.0, part.as_ptr().cast(), part.len() as c_uint) };
        }
    }

    pub fn finish(mut self) -> Hash {
        let mut hash = [0; 32];
        // SAFETY: the state is one that `CC_SHA256_Init` made, and the function writes 32 bytes.
        unsafe { CC_SHA256_Final(hash.as_mut_ptr(), &mut self.0) };
        hash
    }
}

pub fn sha256(data: &[u8]) -> Hash {
    let mut hash = Sha256::new();
    hash.add(data);
    hash.finish()
}

unsafe extern "C" {
    fn CC_SHA256_Init(state: *mut State) -> c_int;
    fn CC_SHA256_Update(state: *mut State, data: *const c_void, length: c_uint) -> c_int;
    fn CC_SHA256_Final(hash: *mut c_uchar, state: *mut State) -> c_int;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pieces_do_not_matter() {
        let mut hash = Sha256::new();
        for piece in ["a", "", "bc"] {
            hash.add(piece.as_bytes());
        }
        // printf abc | shasum -a 256
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let digits = hash.finish().map(|byte| format!("{byte:02x}"));
        assert_eq!(digits.concat(), expected);
    }
}
