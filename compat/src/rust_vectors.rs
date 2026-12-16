//! The Rust → Go vectors: what Rust writes and what its lenient reader
//! decides, for Go to check (gocompat/registry/reverse_test.go).
//!
//! `cargo run -p greenpack-compat --example rust_vectors` writes them to
//! test_vectors/greenpack/rust_golden.txt and rust_lenient.txt, in the
//! formats of golden.txt and lenient.txt. `tests/rust_vectors.rs` fails if
//! the committed files are stale.

use crate::registry::{ALL, ops};
use greenpack::ErrorKind;
use greenpack::random::{Rng, Shape};
use std::fmt::Write;

const INTERESTING: [u8; 30] = [
    0x00, 0x01, 0x7f, 0x80, 0x81, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc7,
    0xca, 0xcc, 0xcd, 0xcf, 0xd0, 0xd3, 0xd7, 0xd9, 0xdc, 0xde, 0xdf, 0xe0, 0xff,
];

/// The same mutations as gocompat/genvectors, driven by Rust's generator.
fn mutate(input: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut b = input.to_vec();
    if b.is_empty() {
        return vec![rng.pick(&INTERESTING)];
    }
    match rng.below(7) {
        0 => {
            let i = rng.below(b.len());
            b[i] ^= 1 << rng.below(8);
        }
        1 => {
            let i = rng.below(b.len());
            b[i] = rng.pick(&INTERESTING);
        }
        2 => b.truncate(rng.below(b.len())),
        3 => {
            let i = rng.below(b.len());
            let j = i + 1 + rng.below(8.min(b.len() - i));
            b.drain(i..j);
        }
        4 => {
            let i = rng.below(b.len() + 1);
            let ins: Vec<u8> = (0..1 + rng.below(4)).map(|_| rng.pick(&INTERESTING)).collect();
            b.splice(i..i, ins);
        }
        5 => {
            let i = rng.below(b.len());
            let j = i + 1 + rng.below(32.min(b.len() - i));
            let at = rng.below(b.len() + 1);
            let chunk = b[i..j].to_vec();
            b.splice(at..at, chunk);
        }
        _ => b.push(rng.pick(&INTERESTING)),
    }
    b
}

/// Whether every array32/array16 header claims no more elements than
/// bytes remain (Go allocates a slice before reading it; see genvectors).
pub fn sane(b: &[u8]) -> bool {
    for i in 0..b.len() {
        let n = match b[i] {
            0xdc if i + 3 <= b.len() => u16::from_be_bytes([b[i + 1], b[i + 2]]) as usize,
            0xdd if i + 5 <= b.len() => u32::from_be_bytes([b[i + 1], b[i + 2], b[i + 3], b[i + 4]]) as usize,
            0xdc | 0xdd => return true,
            _ => continue,
        };
        if n > b.len() - i {
            return false;
        }
    }
    true
}

fn hex(b: &[u8]) -> String {
    b.iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

/// The strict decoder's verdict on `input`, formatted as strict.txt and
/// rust_strict.txt record it: `ok =` (it re-encodes to `input`), `ok <hex>`
/// (to that), or `err <kind> <offset>`. gocompat/registry's StrictVerdict
/// formats Go's the same way.
pub fn strict_verdict(name: &str, input: &[u8]) -> String {
    match (ops(name).unwrap().strict)(input) {
        Ok(re) if re == input => "ok =".into(),
        Ok(re) => format!("ok {}", hex(&re)),
        Err(e) => format!("err {:?} {}", e.kind, e.offset),
    }
}

/// The inputs of vector files in the golden/lenient format, in order.
pub fn vector_inputs(bodies: &[&str]) -> Vec<(String, Vec<u8>)> {
    let unhex = |s: &str| {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    bodies
        .iter()
        .flat_map(|b| b.lines())
        .map(|l| {
            let mut f = l.split(' ');
            (f.next().unwrap().to_string(), unhex(f.next().unwrap()))
        })
        .collect()
}

/// The Rust → Go vectors: (rust_golden.txt, rust_lenient.txt,
/// rust_strict.txt).
pub fn rust_vectors() -> (String, String, String) {
    let mut rng = Rng::new(0x2026_1216);
    let mut srng = Rng::new(0x2026_1217); // structural mutations
    let (mut golden, mut lenient) = (String::new(), String::new());
    for name in ALL {
        let ops = ops(name).unwrap();
        let randoms = if name.starts_with("deleg3.") { 1 } else { 4 };
        let mut inputs = vec![(ops.zero)()];
        inputs.push((ops.random)(&mut rng, Shape { depth: 0, full: true }));
        for _ in 0..randoms {
            inputs.push((ops.random)(
                &mut rng,
                Shape {
                    depth: 0,
                    full: false,
                },
            ));
        }
        for b in &inputs {
            let _ = writeln!(golden, "{name} {}", hex(b));
        }
        let mut record = |m: &[u8]| match (ops.lenient)(m) {
            Ok((rest, re)) => {
                let _ = writeln!(lenient, "{name} {} ok {rest} {}", hex(m), hex(&re));
            }
            Err(e) if e.kind == ErrorKind::Utf8 => {
                let _ = writeln!(lenient, "{name} {} utf8", hex(m));
            }
            // Rust's own resource limits (PLAN.md §4.5): Go has none.
            Err(e) if matches!(e.kind, ErrorKind::TooLarge | ErrorKind::Depth) => {}
            Err(_) => {
                let _ = writeln!(lenient, "{name} {} err", hex(m));
            }
        };
        for b in inputs.iter().filter(|b| b.len() <= 2048) {
            for _ in 0..60 {
                let mut m = mutate(b, &mut rng);
                if rng.below(3) == 0 {
                    m = mutate(&m, &mut rng);
                }
                if sane(&m) {
                    record(&m);
                }
            }
            for _ in 0..30 {
                let mut m = crate::structmut::mutate(b, &mut srng);
                if srng.below(3) == 0 {
                    m = crate::structmut::mutate(&m, &mut srng);
                }
                if sane(&m) {
                    record(&m);
                }
            }
        }
    }
    let mut strict = String::new();
    for (name, input) in vector_inputs(&[&golden, &lenient]) {
        let _ = writeln!(strict, "{}", strict_verdict(&name, &input));
    }
    (golden, lenient, strict)
}
