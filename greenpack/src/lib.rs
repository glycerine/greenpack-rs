//! greenpack for Rust.
//!
//! greenpack is msgpack2 in which every struct is a map whose keys name the
//! field, its zid (a stable field number) and a type clue:
//! `BankID_zid05_ary`. This crate encodes and decodes it byte-for-byte as
//! Go greenpack v0.544.0 does, without depending on Go.
//!
//! - [`encode`] writes the shortest form, fields in zid order, empty fields
//!   omitted.
//! - [`decode_strict`] is the security profile: exactly one accepted
//!   encoding per value (see the repository's PLAN.md §4.2).
//! - [`decode_lenient`] accepts what Go's decoders accept.
//!
//! Types come from the `greenpack-rs` code generator, which reads a Go
//! schema file and emits Rust structs implementing [`Msg`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

mod error;
mod key;
mod map;
pub use alloc::collections::BTreeMap;
pub use map::MapKey;
#[cfg(feature = "random")]
pub mod random;
mod read;
mod time;
mod write;

pub use alloc::{string::String, vec::Vec};
pub use error::{Error, ErrorKind};
pub use key::{Key, parse_key};
pub use read::{
    LENIENT_MAX_DEPTH, Reader, STRICT_MAX_DEPTH, Step, StructDecoder, StructSchema, check_critical,
};
pub use time::{GoDuration, GoTime};
pub use write::{
    DURATION_EXT, TIME_EXT, write_array_header, write_bin, write_bool, write_duration, write_map_header,
    write_str, write_str_bytes, write_time, write_uint,
};

/// A greenpack struct. Implemented by generated code.
pub trait Msg: Default {
    /// The struct's schema: its keys and placeholder fields.
    const SCHEMA: &'static StructSchema;

    /// Appends the encoding of `self` to `out`.
    fn encode(&self, out: &mut Vec<u8>);

    /// Decodes into `self`, as Go's `UnmarshalMsg` decodes into an
    /// existing value. Use [`decode_strict`] or [`decode_lenient`] instead,
    /// which start from a zero value (and, when lenient, call
    /// [`Reader::finish`]).
    fn decode_into(&mut self, r: &mut Reader<'_>) -> Result<(), Error>;
}

/// The encoding of `v`.
pub fn encode<T: Msg>(v: &T) -> Vec<u8> {
    let mut out = Vec::new();
    v.encode(&mut out);
    out
}

/// Decodes all of `input` under the strict profile: nothing may follow
/// the object.
pub fn decode_strict<T: Msg>(input: &[u8]) -> Result<T, Error> {
    let mut r = Reader::new(input, true);
    let mut v = T::default();
    v.decode_into(&mut r)?;
    if !r.rest().is_empty() {
        return Err(Error {
            kind: ErrorKind::Trailing,
            offset: r.position(),
        });
    }
    Ok(v)
}

/// Decodes one object from the front of `input` as Go greenpack v0.544.0
/// would, returning it and the bytes after it.
pub fn decode_lenient<T: Msg>(input: &[u8]) -> Result<(T, &[u8]), Error> {
    let mut r = Reader::new(input, false);
    let mut v = T::default();
    v.decode_into(&mut r)?;
    if let Err(err) = r.finish() {
        if !r.may_overwrite {
            return Err(err);
        }
        // Go tests the final value for UTF-8. A duplicate field or a shorter
        // slice can discard a malformed string. On this error path only,
        // decode with a different replacement. A surviving string necessarily
        // changes the encoding, even when it is nested in a slice.
        let mut probe = Reader::new(input, false);
        probe.replacement = "x";
        let mut other = T::default();
        other.decode_into(&mut probe)?;
        if encode(&v) != encode(&other) {
            return Err(err);
        }
    }
    Ok((v, r.rest()))
}
