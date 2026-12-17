//! Map keys are ordered by mathematical value or by raw UTF-8 bytes.
use crate::{Error, Reader, String, Vec, write_str, write_uint};

pub trait MapKey: Ord + Sized {
    fn read_key(r: &mut Reader<'_>) -> Result<Self, Error>;
    fn write_key(&self, out: &mut Vec<u8>);
}

impl MapKey for String {
    fn read_key(r: &mut Reader<'_>) -> Result<Self, Error> {
        r.read_string()
    }
    fn write_key(&self, out: &mut Vec<u8>) {
        write_str(out, self);
    }
}

macro_rules! unsigned {
    ($t:ty, $read:ident) => {
        impl MapKey for $t {
            fn read_key(r: &mut Reader<'_>) -> Result<Self, Error> {
                r.$read()
            }
            fn write_key(&self, out: &mut Vec<u8>) {
                write_uint(out, *self as u64);
            }
        }
    };
}
unsigned!(u8, read_u8);
unsigned!(u16, read_u16);
unsigned!(u32, read_u32);
unsigned!(u64, read_u64);

pub(crate) fn signed_width(v: i64) -> usize {
    match v {
        -32..=127 => 0,
        -128..=-33 => 1,
        -32768..=32767 => 2,
        -2147483648..=2147483647 => 4,
        _ => 8,
    }
}

macro_rules! signed {
    ($t:ty) => {
        impl MapKey for $t {
            fn read_key(r: &mut Reader<'_>) -> Result<Self, Error> {
                r.signed_key()
            }
            fn write_key(&self, out: &mut Vec<u8>) {
                let v = *self as i64;
                let width = signed_width(v);
                if width == 0 {
                    out.push(v as u8);
                } else {
                    out.push(0xd0 + width.trailing_zeros() as u8);
                    out.extend_from_slice(&v.to_be_bytes()[8 - width..]);
                }
            }
        }
    };
}
signed!(i8);
signed!(i16);
signed!(i32);
signed!(i64);
