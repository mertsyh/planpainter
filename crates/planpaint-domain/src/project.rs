//! Project identity and its managed source document (ADR 0003 skeleton).
//!
//! Plain domain values; persistence DTOs and file layout live in
//! `planpaint-store-fs`. Analysis revisions, regions and history arrive with
//! later tasks.

use std::fmt;

/// SHA-256 digest of a byte sequence.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sha256(pub [u8; 32]);

impl Sha256 {
    /// Lower-case hexadecimal, 64 characters.
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Parses exactly 64 hexadecimal characters (either case).
    pub fn from_hex(s: &str) -> Option<Self> {
        if s.len() != 64 || !s.is_ascii() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Self(out))
    }
}

impl fmt::Debug for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sha256({})", self.to_hex())
    }
}

/// The immutable, managed copy of the imported PDF (TR-10k): the project owns
/// the bytes, so it stays relocatable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceDocument {
    pub sha256: Sha256,
    pub byte_len: u64,
    /// File name at import time; informational only.
    pub original_name: String,
}

/// A project as the engine sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    /// Monotonic; every committed change increments it (optimistic checks, D-024).
    pub revision: u64,
    pub source: SourceDocument,
}

#[cfg(test)]
mod tests {
    use super::Sha256;

    #[test]
    fn hex_round_trip_and_rejections() {
        let h = Sha256(core::array::from_fn(|i| (i * 37) as u8));
        assert_eq!(Sha256::from_hex(&h.to_hex()), Some(h));
        assert_eq!(Sha256::from_hex(&h.to_hex().to_uppercase()), Some(h));
        assert_eq!(Sha256::from_hex("ab"), None);
        assert_eq!(Sha256::from_hex(&"g".repeat(64)), None);
        assert_eq!(Sha256::from_hex(&"é".repeat(32)), None);
    }
}
