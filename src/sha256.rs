//! SHA-256 helpers.

use sha2::{Digest, Sha256};

/// Lower-case hexadecimal form of a digest.
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hex digest of a byte slice.
pub fn hex(data: &[u8]) -> String {
    to_hex(&Sha256::digest(data))
}
