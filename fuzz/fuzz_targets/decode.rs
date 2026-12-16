//! Decodes arbitrary bytes as one of the generated types (picked by the
//! first byte), in both modes. Checks: no panic; strict acceptance implies
//! lenient acceptance of the same value; both encodings are fixed points.
//!
//!     cargo +nightly fuzz run decode
//!
//! Seed the corpus from the vectors with `fuzz/seed.sh`.
#![no_main]

use greenpack_compat::registry::{ALL, ops};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&pick, input)) = data.split_first() else {
        return;
    };
    let ops = ops(ALL[pick as usize % ALL.len()]).unwrap();
    let lenient = (ops.lenient)(input);
    if let Ok(re) = (ops.strict)(input) {
        let (rest, lre) = lenient.as_ref().expect("strict accepts what lenient rejects");
        assert_eq!(*rest, 0);
        assert_eq!(&re, lre, "strict and lenient values differ");
        assert_eq!(
            (ops.strict)(&re).as_ref(),
            Ok(&re),
            "strict re-encoding is not a fixed point"
        );
    }
    if let Ok((_, re)) = lenient {
        assert_eq!(
            (ops.lenient)(&re).map(|(_, r)| r).as_ref(),
            Ok(&re),
            "lenient re-encoding is not a fixed point"
        );
    }
});
