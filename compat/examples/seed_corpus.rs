//! Writes the vectors as fuzz corpus files (see fuzz/seed.sh).

use greenpack_compat::registry::ALL;

fn main() {
    let dir = std::env::args().nth(1).expect("usage: seed_corpus <dir>");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../test_vectors/greenpack");
    let mut n = 0;
    for file in ["golden.txt", "lenient.txt"] {
        for line in std::fs::read_to_string(format!("{root}/{file}")).unwrap().lines() {
            let mut f = line.split(' ');
            let (name, hex) = (f.next().unwrap(), f.next().unwrap_or(""));
            let idx = ALL.iter().position(|t| *t == name).unwrap() as u8;
            let mut b = vec![idx];
            b.extend(
                (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()),
            );
            std::fs::write(format!("{dir}/{n:05}"), b).unwrap();
            n += 1;
        }
    }
    println!("{n} seeds in {dir}");
}
