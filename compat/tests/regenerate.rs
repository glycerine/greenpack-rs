//! The committed generated code must match what greenpack-rs generates now.

use std::path::Path;

fn check(schema: &str, generated: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let opts = greenpack_gen::emit::Options { random: true };
    let want = greenpack_gen::generate(&root.join(schema), opts).unwrap();
    let have = std::fs::read_to_string(root.join(generated)).unwrap();
    assert!(
        want == have,
        "{generated} is stale; run: cargo run -p greenpack-gen -- -random -file {schema} -o {generated}"
    );
}

#[test]
fn gocompat_is_current() {
    check("gocompat/types.go", "compat/src/gocompat_gen.rs");
}

#[test]
fn deleg3_is_current() {
    check("gocompat/deleg3/delegate3_schema.go", "compat/src/deleg3_gen.rs");
}
