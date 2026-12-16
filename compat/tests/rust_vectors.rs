//! The committed Rust → Go vectors must be what Rust produces now, so the
//! Go test (gocompat/registry/reverse_test.go) checks the current code.

#[test]
fn rust_vectors_are_current() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../test_vectors/greenpack");
    let (golden, lenient, strict) = greenpack_compat::rust_vectors::rust_vectors();
    for (file, want) in [
        ("rust_golden.txt", golden),
        ("rust_lenient.txt", lenient),
        ("rust_strict.txt", strict),
    ] {
        let have = std::fs::read_to_string(format!("{dir}/{file}")).unwrap_or_default();
        assert!(
            have == want,
            "{file} is stale; run: cargo run -p greenpack-compat --example rust_vectors, then go test ./gocompat/..."
        );
    }
}
