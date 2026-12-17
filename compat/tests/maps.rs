#[allow(unused_imports)]
mod common;
#[path = "../maps/generated.rs"]
pub mod generated;

use generated::Table;
use greenpack::{decode_lenient, decode_strict, encode};
use std::path::Path;

#[test]
fn generated_map_schema_is_current() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("maps/types.go");
    let code = greenpack_gen::generate(&src, greenpack_gen::emit::Options { random: true }).unwrap();
    assert_eq!(code, include_str!("../maps/generated.rs"));
}

#[test]
fn go_map_vectors() {
    let rows = include_str!("../maps/vectors.txt");
    assert_eq!(rows.lines().count(), 365);
    for (i, line) in rows.lines().enumerate() {
        let (left, right) = line.split_once('|').unwrap();
        let l: Vec<_> = left.split_whitespace().collect();
        let b = common::unhex(l[1]);
        match decode_lenient::<Table>(&b) {
            Ok((v, rest)) => {
                assert_eq!(l[2], "ok", "row {i}");
                assert_eq!(rest.len(), l[3].parse().unwrap());
                assert_eq!(encode(&v), common::unhex(l[4]), "row {i}");
            }
            Err(e) => assert_eq!(l[2], "err", "row {i}: {e}"),
        }
        match decode_strict::<Table>(&b) {
            Ok(v) => {
                assert!(right.starts_with("ok "), "row {i}: {right}");
                let want = if right == "ok =" {
                    b
                } else {
                    common::unhex(&right[3..])
                };
                assert_eq!(encode(&v), want, "row {i}");
            }
            Err(e) => assert_eq!(right, format!("err {:?} {}", e.kind, e.offset), "row {i}"),
        }
    }
}

#[test]
fn random_maps_round_trip() {
    use greenpack::random::{Random, Rng, Shape};
    let mut rng = Rng::new(17);
    for i in 0..128 {
        let v = Table::random(
            &mut rng,
            Shape {
                depth: 0,
                full: i % 2 == 0,
            },
        );
        let b = encode(&v);
        assert_eq!(decode_strict::<Table>(&b).unwrap(), v);
        assert_eq!(decode_lenient::<Table>(&b).unwrap().0, v);
    }
}
