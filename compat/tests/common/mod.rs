//! Shared by the compat tests: a registry of the generated types, and the
//! vector files.
#![allow(dead_code)]

use greenpack::{Error, Msg, decode_lenient, decode_strict, encode};

/// Lenient decode: trailing byte count and re-encoding.
pub type LenientFn = fn(&[u8]) -> Result<(usize, Vec<u8>), Error>;

/// Type-erased operations on one generated type.
pub struct Ops {
    /// Strict decode, then re-encode.
    pub strict: fn(&[u8]) -> Result<Vec<u8>, Error>,
    /// Lenient decode: trailing byte count and re-encoding.
    pub lenient: LenientFn,
}

fn strict<T: Msg>(b: &[u8]) -> Result<Vec<u8>, Error> {
    decode_strict::<T>(b).map(|v| encode(&v))
}

fn lenient<T: Msg>(b: &[u8]) -> Result<(usize, Vec<u8>), Error> {
    decode_lenient::<T>(b).map(|(v, rest)| (rest.len(), encode(&v)))
}

macro_rules! registry {
    ($($m:ident :: $t:ident),* $(,)?) => {
        /// Every generated type's name, as the vectors spell it.
        pub const ALL: &[&str] = &[$(concat!(stringify!($m), ".", stringify!($t))),*];

        pub fn ops(name: &str) -> Option<Ops> {
            $(
                if name == concat!(stringify!($m), ".", stringify!($t)) {
                    return Some(Ops {
                        strict: strict::<greenpack_compat::$m::$t>,
                        lenient: lenient::<greenpack_compat::$m::$t>,
                    });
                }
            )*
            None
        }
    };
}

include!("registry.rs");

pub fn unhex(s: &str) -> Vec<u8> {
    assert!(s.len() % 2 == 0, "odd hex length");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// A vector file's lines, split on spaces.
pub fn lines(name: &str) -> Vec<Vec<String>> {
    let path = format!("{}/../test_vectors/greenpack/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .lines()
        .map(|l| l.split(' ').map(String::from).collect())
        .collect()
}
