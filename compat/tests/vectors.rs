//! Rust greenpack against what Go greenpack v0.545.0 wrote and accepted
//! (test_vectors/greenpack, made by gocompat/genvectors).

mod common;
use common::*;
use std::collections::BTreeSet;

#[test]
fn registry_covers_vectors() {
    let golden: BTreeSet<String> = lines("golden.txt").into_iter().map(|l| l[0].clone()).collect();
    let ours: BTreeSet<String> = ALL.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        golden, ours,
        "genvectors/registry.go and tests/common/registry.rs must list the same types"
    );
}

/// Go's bytes decode (strict and lenient) and re-encode identically.
#[test]
fn golden_round_trip() {
    let mut n = 0;
    for l in lines("golden.txt") {
        let ops = ops(&l[0]).unwrap();
        let b = unhex(&l[1]);
        match (ops.strict)(&b) {
            Ok(re) => assert!(
                re == b,
                "{}: strict re-encoding differs\n go  {}\n rust {:02x?}",
                l[0],
                l[1],
                re
            ),
            Err(e) => panic!("{}: strict rejects Go's encoding: {e}\n {}", l[0], l[1]),
        }
        let (rest, re) = (ops.lenient)(&b).unwrap_or_else(|e| panic!("{}: lenient: {e}", l[0]));
        assert_eq!((rest, &re), (0, &b), "{}: lenient", l[0]);
        n += 1;
    }
    assert!(n > 200, "only {n} golden vectors");
}

/// The lenient reader gives Go's verdict, trailing count and value (via
/// its re-encoding) on every mutated input.
#[test]
fn lenient_matches_go() {
    let (mut ok, mut err) = (0, 0);
    for l in lines("lenient.txt") {
        let ops = ops(&l[0]).unwrap();
        let input = unhex(&l[1]);
        let got = (ops.lenient)(&input);
        match l[2].as_str() {
            "ok" => {
                let want_rest: usize = l[3].parse().unwrap();
                let want = unhex(l.get(4).map(String::as_str).unwrap_or(""));
                match got {
                    Ok((rest, re)) => {
                        assert_eq!(rest, want_rest, "{} {}: trailing bytes", l[0], l[1]);
                        assert!(
                            re == want,
                            "{} {}: value differs\n go  {}\n rust {}",
                            l[0],
                            l[1],
                            l[4],
                            hex(&re)
                        );
                    }
                    Err(e) => panic!("{} {}: Go accepts, Rust lenient rejects: {e}", l[0], l[1]),
                }
                ok += 1;
            }
            "err" => {
                assert!(
                    got.is_err(),
                    "{} {}: Go rejects, Rust lenient accepts",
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

/// Strict acceptance implies that Go accepts too, with no trailing bytes,
/// and that everything present in the input is in canonical form: the
/// input is the re-encoding of its value minus some whole fields (fields a
/// writer that did not know them would leave out), at any depth.
#[test]
fn strict_accepts_only_canonical() {
    let mut accepted = 0;
    for l in lines("lenient.txt")
        .into_iter()
        .chain(lines("golden.txt").into_iter().map(|mut l| {
            l.extend(["ok".into(), "0".into()]);
            l
        }))
    {
        let ops = ops(&l[0]).unwrap();
        let input = unhex(&l[1]);
        if let Ok(re) = (ops.strict)(&input) {
            assert_eq!(l[2], "ok", "{} {}: strict accepts what Go rejects", l[0], l[1]);
            assert_eq!(l[3], "0", "{} {}: strict accepted trailing bytes", l[0], l[1]);
            let a = parse(&input).0;
            let b = parse(&re).0;
            assert!(
                sub(&a, &b),
                "{} {}: strict accepted a non-canonical encoding\n canonical {}",
                l[0],
                l[1],
                hex(&re)
            );
            assert_eq!(
                (ops.strict)(&re).as_deref(),
                Ok(&re[..]),
                "{}: re-encoding is not a fixed point",
                l[0]
            );
            accepted += 1;
        }
    }
    assert!(accepted > 200, "only {accepted} accepted");
}

/// A msgpack value split into maps, arrays and opaque scalars.
enum V<'a> {
    Map(Vec<(&'a [u8], V<'a>)>),
    Arr(Vec<V<'a>>),
    Scalar(&'a [u8]),
}

fn parse(b: &[u8]) -> (V<'_>, usize) {
    let count = |n: usize, at: usize| -> (usize, usize) {
        let mut v = 0usize;
        for k in 0..n {
            v = v << 8 | b[at + k] as usize;
        }
        (v, at + n)
    };
    let (kind, n, mut at) = match b[0] {
        0x80..=0x8f => ('m', (b[0] & 0x0f) as usize, 1),
        0x90..=0x9f => ('a', (b[0] & 0x0f) as usize, 1),
        0xde => ('m', count(2, 1).0, 3),
        0xdf => ('m', count(4, 1).0, 5),
        0xdc => ('a', count(2, 1).0, 3),
        0xdd => ('a', count(4, 1).0, 5),
        _ => {
            let mut r = greenpack::Reader::new(b, false);
            r.skip().unwrap();
            let len = b.len() - r.rest().len();
            return (V::Scalar(&b[..len]), len);
        }
    };
    if kind == 'm' {
        let mut es = Vec::new();
        for _ in 0..n {
            let (k, kl) = parse(&b[at..]);
            let V::Scalar(k) = k else {
                panic!("map key is not a scalar")
            };
            at += kl;
            let (v, vl) = parse(&b[at..]);
            at += vl;
            es.push((k, v));
        }
        (V::Map(es), at)
    } else {
        let mut es = Vec::new();
        for _ in 0..n {
            let (v, vl) = parse(&b[at..]);
            at += vl;
            es.push(v);
        }
        (V::Arr(es), at)
    }
}

/// `a` is `b` with zero or more map entries removed (and unknown ones
/// added), at any depth.
fn sub(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Scalar(x), V::Scalar(y)) => x == y,
        (V::Arr(x), V::Arr(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| sub(p, q)),
        (V::Map(x), V::Map(y)) => {
            // Entries of `a` appear in `b` in the same order, except
            // unknown fields (keys `b` lacks), which strict reading skips.
            let mut j = 0;
            for (k, v) in x {
                match y.iter().position(|e| e.0 == *k) {
                    None => continue,
                    Some(p) if p < j => return false,
                    Some(p) => {
                        if !sub(v, &y[p].1) {
                            return false;
                        }
                        j = p + 1;
                    }
                }
            }
            true
        }
        _ => false,
    }
}

/// Every strict prefix of a golden vector is rejected, in both modes.
#[test]
fn every_prefix_rejected() {
    for l in lines("golden.txt") {
        let ops = ops(&l[0]).unwrap();
        let b = unhex(&l[1]);
        let step = (b.len() / 2000).max(1);
        for n in (0..b.len()).step_by(step) {
            assert!(
                (ops.strict)(&b[..n]).is_err(),
                "{}: strict accepts a {n}-byte prefix",
                l[0]
            );
            assert!(
                (ops.lenient)(&b[..n]).is_err(),
                "{}: lenient accepts a {n}-byte prefix",
                l[0]
            );
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Go → Rust, strict: on every input of golden.txt and lenient.txt, Rust's
/// strict decoder gives Go's verdict (strict.txt, from greenpack -strict):
/// the same value, or the same error kind at the same offset.
#[test]
fn strict_matches_go() {
    let read = |f: &str| {
        std::fs::read_to_string(format!(
            "{}/../test_vectors/greenpack/{f}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let inputs = greenpack_compat::rust_vectors::vector_inputs(&[&read("golden.txt"), &read("lenient.txt")]);
    let want = read("strict.txt");
    let want: Vec<&str> = want.lines().collect();
    assert_eq!(inputs.len(), want.len(), "strict.txt is stale: run genvectors");
    let mut ok = 0;
    for ((name, input), want) in inputs.iter().zip(want) {
        let got = greenpack_compat::rust_vectors::strict_verdict(name, input);
        assert!(got == want, "{name} {}\n go   {want}\n rust {got}", hex(input));
        ok += want.starts_with("ok") as usize;
    }
    assert!(ok > 1000 && inputs.len() - ok > 5000, "corpus too small");
}
