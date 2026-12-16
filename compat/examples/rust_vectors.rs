//! Writes test_vectors/greenpack/rust_golden.txt, rust_lenient.txt and
//! rust_strict.txt.

fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../test_vectors/greenpack");
    let (golden, lenient, strict) = greenpack_compat::rust_vectors::rust_vectors();
    std::fs::write(format!("{dir}/rust_golden.txt"), golden).unwrap();
    std::fs::write(format!("{dir}/rust_lenient.txt"), lenient).unwrap();
    std::fs::write(format!("{dir}/rust_strict.txt"), strict).unwrap();
    println!("wrote {dir}/rust_golden.txt, rust_lenient.txt and rust_strict.txt");
}
