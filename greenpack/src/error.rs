//! Decoding errors.

use core::fmt;

/// What went wrong. The lenient reader produces the classes Go greenpack
/// v0.544.0 does (`Short`, `Type`, `Overflow`, `ArrayLength`,
/// `InvalidPrefix`, `Ext`); the strict profile adds the rest.
///
/// The class is informative: when Rust and Go readers are compared, only
/// the verdict (accept or reject) must agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The input ends inside a value, or a declared length runs past it.
    Short,
    /// A value of the wrong msgpack type for the field.
    Type,
    /// An integer too large for the field's width.
    Overflow,
    /// A `[N]byte` field whose declared length is not N.
    ArrayLength,
    /// A lead byte msgpack does not define (0xc1).
    InvalidPrefix,
    /// An extension of the wrong type, or (strict) not in its one
    /// accepted form.
    Ext,
    /// Strict rule 5: `nil`.
    Nil,
    /// Strict rules 3, 11, 12, 13: keys out of zid order (or repeated), a
    /// non-shortest encoding, or a field present with its empty value.
    NonCanonical,
    /// Strict rule 2: a key that is not a `str` of the form
    /// `Name_zidNN_clue`.
    BadKey,
    /// Strict rule 4: a known zid whose key differs from the schema's.
    KeyMismatch,
    /// A `str` that is not valid UTF-8 (strict rule 8; the Rust lenient
    /// reader rejects it too, unlike Go's).
    Utf8,
    /// Nesting deeper than the limit (strict rule 10).
    Depth,
    /// Strict rule 10: input over 1 MiB; or, in either mode, slices whose
    /// elements would need more memory than the allocation budget.
    TooLarge,
    /// Strict rule 1: bytes after the top-level object.
    Trailing,
    /// A `Critical` zid this reader does not know.
    Version,
}

/// A decoding error: its class and the input offset where it was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Error {
    pub kind: ErrorKind,
    pub offset: usize,
}

impl Error {
    pub(crate) const fn new(kind: ErrorKind, offset: usize) -> Self {
        Error { kind, offset }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.kind {
            ErrorKind::Short => "input too short",
            ErrorKind::Type => "wrong msgpack type",
            ErrorKind::Overflow => "integer overflows field",
            ErrorKind::ArrayLength => "fixed-size array length mismatch",
            ErrorKind::InvalidPrefix => "invalid msgpack prefix byte",
            ErrorKind::Ext => "unexpected or malformed extension",
            ErrorKind::Nil => "nil not allowed",
            ErrorKind::NonCanonical => "non-canonical encoding",
            ErrorKind::BadKey => "malformed field key",
            ErrorKind::KeyMismatch => "key does not match the schema for its zid",
            ErrorKind::Utf8 => "invalid UTF-8",
            ErrorKind::Depth => "nesting too deep",
            ErrorKind::TooLarge => "input or allocation too large",
            ErrorKind::Trailing => "trailing bytes",
            ErrorKind::Version => "critical field unknown to this reader",
        };
        write!(f, "greenpack: {} at offset {}", what, self.offset)
    }
}

impl core::error::Error for Error {}
