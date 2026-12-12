//! Just enough CBOR to write what WebAuthn asks for.
//!
//! Hand-rolled, like the protobuf reader in [`crate::migration`], and for a
//! sharper reason than keeping a dependency out: **we only ever encode.** The
//! platform hands us a parsed request — `ASPasskeyCredentialRequest` on Apple,
//! request JSON on Android — so no CBOR from a relying party is ever decoded
//! here. A decoder would be attack surface; an encoder is a function with no
//! untrusted input, and the whole of it is forty lines you can read in one
//! sitting.
//!
//! Only the pieces WebAuthn needs: unsigned and negative integers, byte
//! strings, text strings, and maps. No tags, no floats, no indefinite
//! lengths, no arrays.
//!
//! Output is CTAP2 canonical CBOR, which WebAuthn requires for
//! `credentialPublicKey`: shortest-form lengths, and map keys sorted. Sorting
//! is the caller's job here — [`Map::push`] appends in the order given — and
//! both call sites in [`crate::passkey`] are written in canonical order with
//! a test that says so.

/// A CBOR map being built.
pub(crate) struct Map {
    entries: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Map {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Appends one key/value pair, both already encoded.
    pub(crate) fn push(&mut self, key: Vec<u8>, value: Vec<u8>) {
        self.entries.push((key, value));
    }

    /// The encoded map.
    pub(crate) fn finish(self) -> Vec<u8> {
        let mut out = header(5, self.entries.len() as u64);
        for (key, value) in self.entries {
            out.extend_from_slice(&key);
            out.extend_from_slice(&value);
        }
        out
    }
}

/// An unsigned integer, major type 0.
pub(crate) fn uint(value: u64) -> Vec<u8> {
    header(0, value)
}

/// A negative integer, major type 1. `value` is the number itself, so -7 is
/// `nint(7)`: CBOR stores -1-n, which is why the argument is the magnitude
/// minus one.
pub(crate) fn nint(minus_one_minus_value: u64) -> Vec<u8> {
    header(1, minus_one_minus_value)
}

/// A byte string, major type 2.
pub(crate) fn bytes(value: &[u8]) -> Vec<u8> {
    let mut out = header(2, value.len() as u64);
    out.extend_from_slice(value);
    out
}

/// A text string, major type 3.
pub(crate) fn text(value: &str) -> Vec<u8> {
    let mut out = header(3, value.len() as u64);
    out.extend_from_slice(value.as_bytes());
    out
}

/// An empty map, which is what a `none` attestation statement is.
pub(crate) fn empty_map() -> Vec<u8> {
    header(5, 0)
}

/// The initial byte (and any following length bytes) for a major type.
///
/// Shortest form, which canonical CBOR requires: a value under 24 rides in
/// the initial byte, and anything larger picks the smallest width that holds
/// it. Getting this wrong produces CBOR that parses but is not canonical, and
/// a relying party that re-encodes the public key to compare it would then
/// disagree with us.
fn header(major: u8, value: u64) -> Vec<u8> {
    let high = major << 5;
    match value {
        0..=23 => vec![high | value as u8],
        24..=0xff => vec![high | 24, value as u8],
        0x100..=0xffff => {
            let mut out = vec![high | 25];
            out.extend_from_slice(&(value as u16).to_be_bytes());
            out
        }
        0x1_0000..=0xffff_ffff => {
            let mut out = vec![high | 26];
            out.extend_from_slice(&(value as u32).to_be_bytes());
            out
        }
        _ => {
            let mut out = vec![high | 27];
            out.extend_from_slice(&value.to_be_bytes());
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_use_the_shortest_form() {
        // The boundaries are where a hand-written encoder goes wrong, and the
        // expectations come from RFC 8949 §3, not from this code.
        assert_eq!(uint(0), vec![0x00]);
        assert_eq!(uint(23), vec![0x17]);
        assert_eq!(uint(24), vec![0x18, 0x18]);
        assert_eq!(uint(255), vec![0x18, 0xff]);
        assert_eq!(uint(256), vec![0x19, 0x01, 0x00]);
        assert_eq!(uint(65_535), vec![0x19, 0xff, 0xff]);
        assert_eq!(uint(65_536), vec![0x1a, 0x00, 0x01, 0x00, 0x00]);

        // -1 is 0x20 and -7 (ES256) is 0x26, per RFC 8949's table.
        assert_eq!(nint(0), vec![0x20]);
        assert_eq!(nint(6), vec![0x26]);
    }

    #[test]
    fn strings_and_maps_match_rfc_8949_examples() {
        assert_eq!(bytes(&[0x01, 0x02, 0x03, 0x04]), vec![0x44, 1, 2, 3, 4]);
        assert_eq!(text("a"), vec![0x61, 0x61]);
        assert_eq!(empty_map(), vec![0xa0]);

        // RFC 8949 §3.4.1: {1: 2, 3: 4} encodes as a2 01 02 03 04.
        let mut map = Map::new();
        map.push(uint(1), uint(2));
        map.push(uint(3), uint(4));
        assert_eq!(map.finish(), vec![0xa2, 0x01, 0x02, 0x03, 0x04]);
    }
}
