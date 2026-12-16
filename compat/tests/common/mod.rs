//! Shared by the compat tests: the vector files.
#![allow(dead_code)]

pub use greenpack_compat::registry::{ALL, ops};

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
