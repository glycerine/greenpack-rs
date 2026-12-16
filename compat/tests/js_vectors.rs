//! JavaScript → Rust: what greenpack-js wrote and decided (js_golden.txt,
//! js_lenient.txt, js_strict.txt, from `node test/js_vectors.js` in
//! greenpack-js, whose tests keep them current).

mod common;
use common::*;
use greenpack_compat::rust_vectors::{strict_verdict, vector_inputs};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Rust decodes (strict and lenient) every value JavaScript encoded and
/// re-encodes the same bytes.
#[test]
fn js_golden_round_trip() {
    let mut seen = std::collections::BTreeSet::new();
    for l in lines("js_golden.txt") {
        let ops = ops(&l[0]).unwrap_or_else(|| panic!("unknown type {}", l[0]));
        seen.insert(l[0].clone());
        let b = unhex(&l[1]);
        let re = (ops.strict)(&b)
            .unwrap_or_else(|e| panic!("{}: strict rejects JavaScript's encoding: {e}\n {}", l[0], l[1]));
        assert!(
            re == b,
            "{}: strict re-encoding differs\n js   {}\n rust {}",
            l[0],
            l[1],
            hex(&re)
        );
        let (rest, re) = (ops.lenient)(&b).unwrap_or_else(|e| panic!("{}: lenient: {e}", l[0]));
        assert_eq!((rest, &re), (0, &b), "{}: lenient", l[0]);
    }
    assert_eq!(seen.len(), ALL.len(), "js_golden.txt does not cover every type");
}

/// Rust's lenient reader gives JavaScript's verdict, trailing count and
/// value on every input JavaScript mutated.
#[test]
fn js_lenient_matches_rust() {
    let (mut ok, mut err) = (0, 0);
    for l in lines("js_lenient.txt") {
        let ops = ops(&l[0]).unwrap();
        let got = (ops.lenient)(&unhex(&l[1]));
        match l[2].as_str() {
            "ok" => {
                let (rest, re) = got
                    .unwrap_or_else(|e| panic!("{} {}: JavaScript accepts, Rust rejects: {e}", l[0], l[1]));
                assert_eq!(rest.to_string(), l[3], "{} {}: trailing bytes", l[0], l[1]);
                assert_eq!(
                    hex(&re),
                    l.get(4).cloned().unwrap_or_default(),
                    "{} {}: value",
                    l[0],
                    l[1]
                );
                ok += 1;
            }
            "err" => {
                assert!(
                    got.is_err(),
                    "{} {}: JavaScript rejects, Rust accepts",
                    l[0],
                    l[1]
                );
                err += 1;
            }
            "utf8" => {
                let e = got.expect_err(&format!("{} {}: invalid UTF-8 accepted", l[0], l[1]));
                assert_eq!(e.kind, greenpack::ErrorKind::Utf8, "{} {}", l[0], l[1]);
            }
            v => panic!("bad verdict {v}"),
        }
    }
    assert!(ok > 1000 && err > 1000, "corpus too small: {ok} ok, {err} err");
}

/// Rust's strict decoder gives JavaScript's strict verdict on every input:
/// the same value, or the same error kind at the same offset.
#[test]
fn js_strict_matches_rust() {
    let read = |f: &str| {
        std::fs::read_to_string(format!(
            "{}/../test_vectors/greenpack/{f}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let inputs = vector_inputs(&[&read("js_golden.txt"), &read("js_lenient.txt")]);
    let want = read("js_strict.txt");
    let want: Vec<&str> = want.lines().collect();
    assert_eq!(
        inputs.len(),
        want.len(),
        "js_strict.txt does not match its inputs"
    );
    let mut ok = 0;
    for ((name, input), want) in inputs.iter().zip(want) {
        let got = strict_verdict(name, input);
        assert!(got == want, "{name} {}\n js   {want}\n rust {got}", hex(input));
        ok += want.starts_with("ok") as usize;
    }
    assert!(ok > 1000 && inputs.len() - ok > 5000, "corpus too small");
}
