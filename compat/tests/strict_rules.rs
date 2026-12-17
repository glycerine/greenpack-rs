//! One or more hand-built inputs per strict-profile rule (PLAN.md §4.2),
//! each checked against the error class it must produce. Each also shows
//! the lenient reader's verdict where Go's differs.

use greenpack::{ErrorKind, Msg, decode_lenient, decode_strict, encode, write_map_header, write_str};
use greenpack_compat::gocompat::{Every, NoZids, Pair, Times};

/// A map of (key, raw value bytes) entries.
fn m(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = Vec::new();
    write_map_header(&mut b, entries.len() as u32);
    for (k, v) in entries {
        write_str(&mut b, k);
        b.extend_from_slice(v);
    }
    b
}

fn strict_err<T: Msg + std::fmt::Debug>(b: &[u8]) -> ErrorKind {
    decode_strict::<T>(b)
        .expect_err(&format!("strict accepted {b:02x?}"))
        .kind
}

fn lenient_ok<T: Msg>(b: &[u8]) -> T {
    decode_lenient::<T>(b)
        .unwrap_or_else(|e| panic!("lenient rejected {b:02x?}: {e}"))
        .0
}

const A: &str = "A_zid00_u08";
const S: &str = "S_zid01_str";

#[test]
fn canonical_input_accepted() {
    let p = Pair { a: 5, s: "hi".into() };
    let b = encode(&p);
    assert_eq!(b, m(&[(A, &[5]), (S, b"\xa2hi")]));
    assert_eq!(decode_strict::<Pair>(&b).unwrap(), p);
}

#[test]
fn rule01_trailing_bytes() {
    let mut b = m(&[(A, &[5])]);
    b.push(0);
    assert_eq!(strict_err::<Pair>(&b), ErrorKind::Trailing);
    assert_eq!(decode_lenient::<Pair>(&b).unwrap().1, &[0]);
}

#[test]
fn rule02_malformed_keys() {
    for k in [
        "A_zid0_u08",
        "A_zid000_u08",
        "A_zid00_U08",
        "_zid00_u08",
        "A-b_zid00_u08",
        "",
    ] {
        assert_eq!(strict_err::<Pair>(&m(&[(k, &[5])])), ErrorKind::BadKey, "{k:?}");
    }
    // A bin key, and an integer key.
    let mut b = vec![0x81, 0xc4, 11];
    b.extend_from_slice(A.as_bytes());
    b.push(5);
    assert_eq!(strict_err::<Pair>(&b), ErrorKind::BadKey);
    assert!(decode_lenient::<Pair>(&b).is_err(), "Go rejects bin keys too");
    assert_eq!(strict_err::<Pair>(&[0x81, 0x01, 0x05]), ErrorKind::BadKey);
}

#[test]
fn rule03_zid_order() {
    let dup = m(&[(A, &[5]), (A, &[7])]);
    assert_eq!(strict_err::<Pair>(&dup), ErrorKind::NonCanonical);
    assert_eq!(lenient_ok::<Pair>(&dup).a, 7, "Go: last wins");
    let swapped = m(&[(S, b"\xa1x"), (A, &[5])]);
    assert_eq!(strict_err::<Pair>(&swapped), ErrorKind::NonCanonical);
    assert_eq!(lenient_ok::<Pair>(&swapped).a, 5);
    // The same zid under another name is a repeat too.
    assert_eq!(
        strict_err::<Pair>(&m(&[(A, &[5]), ("B_zid00_u08", &[7])])),
        ErrorKind::NonCanonical
    );
}

#[test]
fn rule04_known_zid_other_key() {
    for k in ["B_zid00_u08", "A_zid00_u16"] {
        let b = m(&[(k, &[5])]);
        assert_eq!(strict_err::<Pair>(&b), ErrorKind::KeyMismatch, "{k}");
        assert_eq!(lenient_ok::<Pair>(&b).a, 0, "Go skips {k}");
    }
}

#[test]
fn rule05_nil() {
    assert_eq!(strict_err::<Pair>(&[0xc0]), ErrorKind::Nil);
    assert_eq!(lenient_ok::<Pair>(&[0xc0]), Pair::default());
    assert_eq!(strict_err::<Pair>(&m(&[(A, &[0xc0])])), ErrorKind::Nil);
    assert_eq!(
        strict_err::<Times>(&m(&[("At_zid00_tim", &[0xc0])])),
        ErrorKind::Nil
    );
}

#[test]
fn rule06_fixed_arrays() {
    let mut short = vec![0xc4, 31];
    short.extend([0u8; 31]);
    assert_eq!(
        strict_err::<Every>(&m(&[("Fix_zid10_ary", &short)])),
        ErrorKind::ArrayLength
    );
    let mut cut = vec![0xc4, 32];
    cut.extend([0u8; 20]);
    assert_eq!(
        strict_err::<Every>(&m(&[("Fix_zid10_ary", &cut)])),
        ErrorKind::Short
    );
}

#[test]
fn rule07_integers() {
    assert_eq!(
        strict_err::<Pair>(&m(&[(A, &[0xd0, 5])])),
        ErrorKind::Type,
        "signed form"
    );
    assert_eq!(
        strict_err::<Pair>(&m(&[(A, &[0xff])])),
        ErrorKind::Type,
        "negative fixint"
    );
    assert_eq!(
        strict_err::<Pair>(&m(&[(A, &[0xcd, 1, 0x2c])])),
        ErrorKind::Overflow
    );
}

#[test]
fn rule08_utf8() {
    let b = m(&[(S, &[0xa1, 0xff])]);
    assert_eq!(strict_err::<Pair>(&b), ErrorKind::Utf8);
    // Go's lenient reader accepts it; Rust's cannot hold it in a String.
    assert_eq!(decode_lenient::<Pair>(&b).unwrap_err().kind, ErrorKind::Utf8);
}

#[test]
fn rule09_types_and_extensions() {
    assert_eq!(
        strict_err::<Pair>(&m(&[(A, &[0xca, 0x40, 0xa0, 0, 0])])),
        ErrorKind::Type,
        "float"
    );
    assert_eq!(strict_err::<Pair>(&m(&[(A, &[0xc3])])), ErrorKind::Type, "bool");
    assert_eq!(
        strict_err::<Pair>(&m(&[(S, &[0xc4, 1, b'x'])])),
        ErrorKind::Type,
        "bin for str"
    );
    // Unknown fields are checked too: floats, signed and foreign ext.
    assert_eq!(
        strict_err::<Pair>(&m(&[("X_zid05_f64", &[0xcb, 0, 0, 0, 0, 0, 0, 0, 0])])),
        ErrorKind::Type
    );
    assert_eq!(
        strict_err::<Pair>(&m(&[("X_zid05_i64", &[0xd0, 0xff])])),
        ErrorKind::Type
    );
    assert_eq!(
        strict_err::<Pair>(&m(&[("X_zid05_ext", &[0xd4, 9, 0])])),
        ErrorKind::Ext
    );
    // A time in the msgpack standard form (ext -1).
    assert_eq!(
        strict_err::<Times>(&m(&[("At_zid00_tim", &[0xd6, 0xff, 0, 0, 0, 1])])),
        ErrorKind::Short,
        "Go checks the 15-byte length first"
    );
}

#[test]
fn rule10_limits() {
    // 65 nested arrays inside an unknown field.
    let mut v = vec![0x91; 65];
    v.push(1);
    assert_eq!(strict_err::<Pair>(&m(&[("X_zid05_slc", &v)])), ErrorKind::Depth);
    assert_eq!(lenient_ok::<Pair>(&m(&[("X_zid05_slc", &v)])).a, 0);
    let mut big = vec![0x81];
    write_str(&mut big, "X_zid05_bin");
    big.extend([0xc6, 0, 0x20, 0, 0]);
    big.extend(vec![0u8; 2 << 20]);
    assert!(
        decode_strict::<Pair>(&big).is_ok(),
        "no limit on the input's size"
    );
    // A declared length past the input fails before allocating.
    assert_eq!(
        strict_err::<Every>(&m(&[("Ps_zid16_slc", &[0xdd, 0xff, 0xff, 0xff, 0xff])])),
        ErrorKind::Short
    );
}

#[test]
fn rule11_shortest_forms() {
    for v in [
        &[0xcc, 5][..],
        &[0xcd, 0, 5],
        &[0xce, 0, 0, 0, 5],
        &[0xcf, 0, 0, 0, 0, 0, 0, 0, 5],
    ] {
        assert_eq!(
            strict_err::<Pair>(&m(&[(A, v)])),
            ErrorKind::NonCanonical,
            "{v:02x?}"
        );
        assert_eq!(lenient_ok::<Pair>(&m(&[(A, v)])).a, 5);
    }
    assert_eq!(
        strict_err::<Pair>(&m(&[(S, b"\xd9\x01x")])),
        ErrorKind::NonCanonical,
        "str8"
    );
    assert_eq!(
        strict_err::<Every>(&m(&[("Bin_zid09_bin", &[0xc5, 0, 1, 7])])),
        ErrorKind::NonCanonical
    );
    let mut b = vec![0xde, 0, 1];
    write_str(&mut b, A);
    b.push(5);
    assert_eq!(strict_err::<Pair>(&b), ErrorKind::NonCanonical, "map16");
    assert_eq!(
        strict_err::<Every>(&m(&[("U64s_zid21_slc", &[0xdc, 0, 1, 5])])),
        ErrorKind::NonCanonical
    );
}

#[test]
fn rule12_time_and_duration() {
    let t = |sec: i64, ns: u32| {
        let mut v = vec![0xc7, 12, 5];
        v.extend(sec.to_be_bytes());
        v.extend(ns.to_be_bytes());
        m(&[("At_zid00_tim", &v)])
    };
    assert!(decode_strict::<Times>(&t(1, 999_999_999)).is_ok());
    assert_eq!(strict_err::<Times>(&t(1, 1_000_000_000)), ErrorKind::NonCanonical);
    let l = lenient_ok::<Times>(&t(1, 1_000_000_000)).at;
    assert_eq!((l.unix_secs(), l.nanos()), (2, 0), "Go normalizes");
    let d = |v: &[u8]| m(&[("Dur_zid01_dur", v)]);
    for v in [
        &[0xc7, 1, 7, 5][..],
        &[0xc7, 2, 7, 0xd0, 5],
        &[0xc7, 9, 7, 5, 1, 2, 3, 4, 5, 6, 7, 8],
    ] {
        assert_eq!(strict_err::<Times>(&d(v)), ErrorKind::NonCanonical, "{v:02x?}");
        assert_eq!(lenient_ok::<Times>(&d(v)).dur.0, 5);
    }
}

#[test]
fn rule13_present_but_empty() {
    assert_eq!(strict_err::<Pair>(&m(&[(A, &[0])])), ErrorKind::NonCanonical);
    assert_eq!(strict_err::<Pair>(&m(&[(S, &[0xa0])])), ErrorKind::NonCanonical);
    assert_eq!(
        strict_err::<Every>(&m(&[("Ps_zid16_slc", &[0x90])])),
        ErrorKind::NonCanonical
    );
    // Always-written fields may hold their zero value.
    let zero_dur = m(&[("Dur_zid01_dur", &[0xc7, 9, 7, 0xd3, 0, 0, 0, 0, 0, 0, 0, 0])]);
    assert!(decode_strict::<Times>(&zero_dur).is_ok());
}

#[test]
fn evolution() {
    // An unknown zid is skipped.
    let b = m(&[(A, &[5]), (S, b"\xa1x"), ("New_zid02_u64", &[9])]);
    assert_eq!(decode_strict::<Pair>(&b).unwrap(), Pair { a: 5, s: "x".into() });
    // ...unless it is listed in Critical.
    let mut e = Every {
        critical: vec![31],
        ..Default::default()
    };
    assert!(decode_strict::<Every>(&encode(&e)).is_ok());
    e.critical = vec![32];
    assert_eq!(strict_err::<Every>(&encode(&e)), ErrorKind::Version);
    // A missing field is its zero value.
    assert_eq!(decode_strict::<Pair>(&m(&[(S, b"\xa1x")])).unwrap().a, 0);
    // Structs without zids have no unknown fields.
    assert_eq!(strict_err::<NoZids>(&m(&[("Q__u08", &[1])])), ErrorKind::BadKey);
    assert!(decode_strict::<NoZids>(&m(&[("A__u08", &[1])])).is_ok());
}

#[test]
fn present_but_empty_offset_is_the_fields_key() {
    // A placeholder (skipped) field, then a present-but-empty one: the
    // error is at the empty field's key (offset 20), as Go reports it.
    let b = m(&[("Retired_zid25_rct", &[0x80]), ("other_zid26_u32", &[0])]);
    let e = decode_strict::<Every>(&b).unwrap_err();
    assert_eq!((e.kind, e.offset), (ErrorKind::NonCanonical, 20));
}

#[test]
fn lenient_utf8_checks_the_final_value() {
    let bad = &[0xa1, 0xff];
    let good = &[0xa1, b'x'];
    let b = m(&[(S, bad), (S, good)]);
    assert_eq!(lenient_ok::<Pair>(&b).s, "x");
    assert_eq!(strict_err::<Pair>(&b), ErrorKind::Utf8);
    let b = m(&[(S, good), (S, bad)]);
    assert_eq!(decode_lenient::<Pair>(&b).unwrap_err().kind, ErrorKind::Utf8);
    let key = "Strs_zid19_slc";
    let b = m(&[(key, &[0x91, 0xa1, 0xff]), (key, &[0x90])]);
    assert!(lenient_ok::<Every>(&b).strs.is_empty());
}

#[test]
fn unknown_zid_holding_maps() {
    // An unknown zid's value is skipped, but the strict reader still checks
    // it. A map whose first key is a zid key is an unknown struct (rule
    // 2); otherwise it is a map with string or integer keys, which must be
    // ascending and of one kind (rule 11). Verdicts are Go greenpack
    // v0.548.0's; the lenient reader skips them all.
    let b = |v: &[u8]| m(&[(A, &[5]), ("New_zid02_rct", v)]);
    let k = |s: &str| {
        let mut o = Vec::new();
        write_str(&mut o, s);
        o
    };
    let cat = |parts: &[&[u8]]| parts.concat();
    let ok = [
        ("string keys", cat(&[&[0x81], &k("a"), &[1]])),
        ("integer keys", vec![0x82, 0x00, 0x01, 0x01, 0x01]),
        ("negative integer keys", vec![0x82, 0xff, 0x01, 0x00, 0x01]),
    ];
    for (name, v) in ok {
        let p = decode_strict::<Pair>(&b(&v)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(p.a, 5, "{name}");
    }
    let bad = [
        (
            "unordered string keys",
            cat(&[&[0x82], &k("b"), &[1], &k("a"), &[1]]),
            ErrorKind::NonCanonical,
        ),
        (
            "duplicate string keys",
            cat(&[&[0x82], &k("a"), &[1], &k("a"), &[2]]),
            ErrorKind::NonCanonical,
        ),
        (
            "unordered integer keys",
            vec![0x82, 0x01, 0x01, 0x00, 0x01],
            ErrorKind::NonCanonical,
        ),
        (
            "a string key, then an integer key",
            cat(&[&[0x82], &k("a"), &[1, 0x00, 0x01]]),
            ErrorKind::Type,
        ),
        (
            "a struct whose second key is not a zid key",
            cat(&[&[0x82], &k(A), &[1], &k("b"), &[1]]),
            ErrorKind::BadKey,
        ),
    ];
    for (name, v, want) in bad {
        assert_eq!(strict_err::<Pair>(&b(&v)), want, "{name}");
        assert_eq!(lenient_ok::<Pair>(&b(&v)).a, 5, "{name}: lenient");
    }
}
