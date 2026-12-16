//! Slices cannot make the reader allocate far more than the input's size.

use greenpack::{ErrorKind, decode_lenient, decode_strict, write_str};
use greenpack_compat::gocompat::Outer;

#[test]
fn many_empty_structs_hit_the_budget() {
    // Outer.Es: 900k elements, each an empty map (one byte) that would
    // decode into a several-hundred-byte Every.
    let n = 900_000u32;
    let mut b = vec![0x81];
    write_str(&mut b, "Es_zid01_slc");
    b.push(0xdd);
    b.extend(n.to_be_bytes());
    b.extend(std::iter::repeat_n(0x80, n as usize));
    assert!(std::mem::size_of::<greenpack_compat::gocompat::Every>() * n as usize > b.len() * 64 + (1 << 20));
    assert_eq!(decode_lenient::<Outer>(&b).unwrap_err().kind, ErrorKind::TooLarge);
    assert!(decode_strict::<Outer>(&b).is_err());
}
