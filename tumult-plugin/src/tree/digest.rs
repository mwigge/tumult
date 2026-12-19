//! The digest of a plugin tree. The build script of this crate reads this
//! file too, so the digests of the bundled trees and the digest of a tree
//! on disk come from the same code.

use sha2::{Digest, Sha256};

/// The SHA-256 of a plugin tree, as 64 hex digits. `files` holds each file
/// as its relative path (with `/` between folders), whether it is
/// executable, and its bytes, sorted by path. Each file adds one line of
/// its path, `x` or `-` for the executable bit and the SHA-256 of its
/// bytes, so a change to any of the three changes the digest.
pub fn tree_digest<'a>(files: impl IntoIterator<Item = (&'a str, bool, &'a [u8])>) -> String {
    let mut tree = Sha256::new();
    for (path, executable, bytes) in files {
        tree.update(path.as_bytes());
        tree.update(b"\0");
        tree.update(if executable { b"x" } else { b"-" });
        tree.update(b"\0");
        tree.update(hex(&Sha256::digest(bytes)).as_bytes());
        tree.update(b"\n");
    }
    hex(&tree.finalize())
}

/// `bytes` as lower-case hex.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}
