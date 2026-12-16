//! Random values for property tests (feature `random`). Generated code
//! made with `greenpack-rs -random` implements [`Random`] for each struct.
//!
//! The generator is deterministic (seeded) and has no dependencies. Values
//! lean toward encoding boundaries: fixint/uint8/uint16 limits, fixstr/str8
//! and bin8/bin16 lengths, Go's zero time.

use crate::time::{GoDuration, GoTime};
use crate::{String, Vec};

/// A small deterministic generator (SplitMix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (n > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    pub fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len())]
    }
}

/// How to build a value.
#[derive(Clone, Copy)]
pub struct Shape {
    /// Nesting depth so far; slices are empty past depth 3.
    pub depth: u32,
    /// Make every field non-empty, so every key is written.
    pub full: bool,
}

impl Shape {
    pub fn deeper(self) -> Shape {
        Shape {
            depth: self.depth + 1,
            full: self.full && self.depth < 2,
        }
    }
}

/// A type that can make random values of itself.
pub trait Random: Sized {
    fn random(rng: &mut Rng, shape: Shape) -> Self;
}

const UINTS: [u64; 11] = [
    0,
    1,
    127,
    128,
    255,
    256,
    65535,
    65536,
    0xffff_ffff,
    0x1_0000_0000,
    u64::MAX,
];

fn uint(rng: &mut Rng, shape: Shape, max: u64) -> u64 {
    let mut x = if rng.below(2) == 0 {
        rng.pick(&UINTS)
    } else {
        rng.next_u64()
    };
    x &= max;
    if shape.full && x == 0 {
        x = 1;
    }
    x
}

macro_rules! uints {
    ($($t:ty),*) => {$(
        impl Random for $t {
            fn random(rng: &mut Rng, shape: Shape) -> Self {
                uint(rng, shape, <$t>::MAX as u64) as $t
            }
        }
    )*};
}
uints!(u8, u16, u32, u64);

impl Random for bool {
    fn random(rng: &mut Rng, shape: Shape) -> Self {
        shape.full || rng.below(2) == 0
    }
}

impl Random for String {
    fn random(rng: &mut Rng, shape: Shape) -> Self {
        let mut n = rng.pick(&[0usize, 1, 5, 31, 32, 255, 256]);
        if shape.full && n == 0 {
            n = 3;
        }
        let alphabet = [
            'a', 'b', 'c', 'X', 'Y', 'Z', '0', '1', '9', '_', ' ', '-', 'é', '€', '😀',
        ];
        let mut s = String::new();
        while s.len() < n {
            s.push(rng.pick(&alphabet));
        }
        s
    }
}

impl Random for Vec<u8> {
    fn random(rng: &mut Rng, shape: Shape) -> Self {
        let mut n = rng.pick(&[0usize, 1, 5, 31, 32, 255, 256, 300]);
        if shape.full && n == 0 {
            n = 1;
        }
        (0..n).map(|_| rng.next_u64() as u8).collect()
    }
}

impl<const N: usize> Random for [u8; N] {
    fn random(rng: &mut Rng, _: Shape) -> Self {
        let mut a = [0u8; N];
        for b in a.iter_mut() {
            *b = rng.next_u64() as u8;
        }
        a
    }
}

impl Random for GoTime {
    fn random(rng: &mut Rng, shape: Shape) -> Self {
        if !shape.full && rng.below(4) == 0 {
            return GoTime::ZERO;
        }
        let r = rng.next_u64() as i64;
        let secs = rng.pick(&[
            0i64,
            -1,
            1,
            1 << 40,
            GoTime::ZERO.unix_secs(),
            i64::MAX,
            i64::MIN,
            r,
        ]);
        let mut nanos = rng.below(1_000_000_000) as u32;
        if shape.full && secs == GoTime::ZERO.unix_secs() && nanos == 0 {
            nanos = 1;
        }
        GoTime::new(secs, nanos).unwrap()
    }
}

impl Random for GoDuration {
    fn random(rng: &mut Rng, _: Shape) -> Self {
        let r = rng.next_u64() as i64;
        GoDuration(rng.pick(&[0, 1, -1, i64::MAX, i64::MIN, r]))
    }
}

/// Slices of anything but bytes (`Vec<u8>` is `[]byte`, above).
pub fn random_vec<T>(rng: &mut Rng, shape: Shape, mut elem: impl FnMut(&mut Rng, Shape) -> T) -> Vec<T> {
    let mut n = rng.below(4);
    if shape.depth > 3 {
        n = 0;
    }
    if shape.full && n == 0 {
        n = 1;
    }
    (0..n).map(|_| elem(rng, shape.deeper())).collect()
}

/// A `Critical` list: only zids below `num_zids`, which strict readers
/// accept.
pub fn random_critical(rng: &mut Rng, shape: Shape, num_zids: usize) -> Vec<u16> {
    (0..num_zids)
        .filter(|&z| rng.below(4) == 0 || (shape.full && z == 0))
        .map(|z| z as u16)
        .collect()
}
