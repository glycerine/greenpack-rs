//! greenpack-rs -js emits exactly what greenpack-js's own generator emits
//! (test_vectors/js/, which greenpack-js's tests check against its
//! generator).

use std::path::Path;

fn check(schema: &str, want: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let got = greenpack_gen::generate_js(&root.join(schema), "greenpack-js").unwrap();
    let want = std::fs::read_to_string(root.join(want)).unwrap();
    assert!(
        got == want,
        "{schema}: -js output differs from greenpack-js's ({want})"
    );
}

#[test]
fn gocompat_js() {
    check("gocompat/types.go", "test_vectors/js/gocompat_gen.js");
}

#[test]
fn deleg3_js() {
    check(
        "gocompat/deleg3/delegate3_schema.go",
        "test_vectors/js/deleg3_gen.js",
    );
}

#[test]
fn js_strings_are_json() {
    use greenpack_gen::emit_js::js_string;
    assert_eq!(js_string("a\"b\\c\n\u{1}é"), "\"a\\\"b\\\\c\\n\\u0001é\"");
}
