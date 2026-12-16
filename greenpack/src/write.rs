//! The writer. Every function emits the shortest form, exactly as Go
//! greenpack v0.544.0's `msgp.Append*` functions do.

use crate::Vec;
use crate::time::{GoDuration, GoTime};

/// msgpack ext type for `time.Time` in greenpack.
pub const TIME_EXT: u8 = 5;
/// msgpack ext type for `time.Duration` in greenpack.
pub const DURATION_EXT: u8 = 7;

fn header(out: &mut Vec<u8>, n: usize, fix: u8, fix_max: usize, b8: Option<u8>, b16: u8, b32: u8) {
    if n <= fix_max {
        out.push(fix | n as u8);
    } else if let (Some(b8), true) = (b8, n <= 0xff) {
        out.push(b8);
        out.push(n as u8);
    } else if n <= 0xffff {
        out.push(b16);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        out.push(b32);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    }
}

/// A map header for `n` entries: fixmap, map16 or map32.
pub fn write_map_header(out: &mut Vec<u8>, n: u32) {
    header(out, n as usize, 0x80, 15, None, 0xde, 0xdf);
}

/// An array header for `n` elements: fixarray, array16 or array32.
pub fn write_array_header(out: &mut Vec<u8>, n: u32) {
    header(out, n as usize, 0x90, 15, None, 0xdc, 0xdd);
}

/// An unsigned integer: positive fixint, uint8, uint16, uint32 or uint64.
pub fn write_uint(out: &mut Vec<u8>, v: u64) {
    if v <= 0x7f {
        out.push(v as u8);
    } else if v <= 0xff {
        out.push(0xcc);
        out.push(v as u8);
    } else if v <= 0xffff {
        out.push(0xcd);
        out.extend_from_slice(&(v as u16).to_be_bytes());
    } else if v <= 0xffff_ffff {
        out.push(0xce);
        out.extend_from_slice(&(v as u32).to_be_bytes());
    } else {
        out.push(0xcf);
        out.extend_from_slice(&v.to_be_bytes());
    }
}

/// `true` or `false`.
pub fn write_bool(out: &mut Vec<u8>, v: bool) {
    out.push(if v { 0xc3 } else { 0xc2 });
}

/// A string: fixstr, str8, str16 or str32.
pub fn write_str(out: &mut Vec<u8>, s: &str) {
    write_str_bytes(out, s.as_bytes());
}

/// A `str` from raw bytes (used for keys, which are ASCII).
pub fn write_str_bytes(out: &mut Vec<u8>, s: &[u8]) {
    header(out, s.len(), 0xa0, 31, Some(0xd9), 0xda, 0xdb);
    out.extend_from_slice(s);
}

/// Binary data: bin8, bin16 or bin32 (never `str`). Used for `[]byte`
/// and `[N]byte`.
pub fn write_bin(out: &mut Vec<u8>, b: &[u8]) {
    let n = b.len();
    if n <= 0xff {
        out.push(0xc4);
        out.push(n as u8);
    } else if n <= 0xffff {
        out.push(0xc5);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        out.push(0xc6);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    }
    out.extend_from_slice(b);
}

/// A `time.Time`: `c7 0c 05`, i64 seconds, i32 nanoseconds, big-endian.
pub fn write_time(out: &mut Vec<u8>, t: GoTime) {
    out.extend_from_slice(&[0xc7, 12, TIME_EXT]);
    out.extend_from_slice(&t.unix_secs().to_be_bytes());
    out.extend_from_slice(&t.nanos().to_be_bytes());
}

/// A `time.Duration`: `c7 09 07 d3`, then i64 nanoseconds, big-endian.
pub fn write_duration(out: &mut Vec<u8>, d: GoDuration) {
    out.extend_from_slice(&[0xc7, 9, DURATION_EXT, 0xd3]);
    out.extend_from_slice(&d.0.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn w(f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut v = Vec::new();
        f(&mut v);
        v
    }

    #[test]
    fn shortest_forms() {
        assert_eq!(w(|o| write_uint(o, 127)), vec![0x7f]);
        assert_eq!(w(|o| write_uint(o, 128)), vec![0xcc, 0x80]);
        assert_eq!(w(|o| write_uint(o, 256)), vec![0xcd, 1, 0]);
        assert_eq!(w(|o| write_uint(o, 65536)), vec![0xce, 0, 1, 0, 0]);
        assert_eq!(w(|o| write_uint(o, 1 << 32))[0], 0xcf);
        assert_eq!(w(|o| write_map_header(o, 15)), vec![0x8f]);
        assert_eq!(w(|o| write_map_header(o, 16)), vec![0xde, 0, 16]);
        assert_eq!(w(|o| write_array_header(o, 70000)), vec![0xdd, 0, 1, 0x11, 0x70]);
        assert_eq!(w(|o| write_str(o, "")), vec![0xa0]);
        assert_eq!(w(|o| write_str(o, &"x".repeat(32)))[..2], [0xd9, 32]);
        assert_eq!(w(|o| write_bin(o, &[])), vec![0xc4, 0]);
        assert_eq!(w(|o| write_bin(o, &[0; 256]))[..3], [0xc5, 1, 0]);
    }
}
