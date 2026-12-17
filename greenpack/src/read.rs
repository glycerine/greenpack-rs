//! The reader, in two modes.
//!
//! - **Lenient** reproduces what Go greenpack v0.544.0's generated
//!   decoders accept, and the values they produce (PLAN.md §4.1). The
//!   known differences are listed in PLAN.md §4.5.
//! - **Strict** is the security profile (PLAN.md §4.2): exactly one
//!   accepted encoding per value.

use crate::error::{Error, ErrorKind};
use crate::key::parse_key;
use crate::time::{GoDuration, GoTime};
use crate::write::{DURATION_EXT, TIME_EXT};
use crate::{String, Vec};

/// Strict rule 10: nesting limit.
pub const STRICT_MAX_DEPTH: u32 = 64;
/// Lenient nesting limit. Go has none (its stack grows); Rust needs one,
/// and only absurd inputs reach it.
pub const LENIENT_MAX_DEPTH: u32 = 512;

const NIL: u8 = 0xc0;

/// A cursor over the input, plus the decoding mode.
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    strict: bool,
    /// Go's `AlwaysNil`: while above zero, every read returns the zero
    /// value without consuming input. Used to zero missing fields.
    nil_depth: u32,
    depth: u32,
    /// Bytes of element storage slices may still allocate.
    budget: usize,
    /// Lenient mode: where the first invalid UTF-8 string was. Decoding
    /// goes on, as in Go, so that any other error is found first; the
    /// string is reported only if nothing else fails.
    bad_utf8: Option<usize>,
    pub(crate) may_overwrite: bool,
    pub(crate) replacement: &'static str,
}

impl<'a> Reader<'a> {
    /// A reader over `buf`. The allocation budget is 64 bytes of element
    /// storage per input byte, plus 1 MiB.
    pub fn new(buf: &'a [u8], strict: bool) -> Self {
        Reader {
            buf,
            pos: 0,
            strict,
            nil_depth: 0,
            depth: 0,
            budget: buf.len().saturating_mul(64).saturating_add(1 << 20),
            bad_utf8: None,
            may_overwrite: false,
            replacement: "",
        }
    }

    pub fn is_strict(&self) -> bool {
        self.strict
    }

    /// Bytes consumed so far.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// The unread input.
    pub fn rest(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }

    fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn err_at(&self, kind: ErrorKind, at: usize) -> Error {
        Error::new(kind, at)
    }

    fn err(&self, kind: ErrorKind) -> Error {
        Error::new(kind, self.pos)
    }

    fn peek(&self) -> Result<u8, Error> {
        self.buf.get(self.pos).copied().ok_or(self.err(ErrorKind::Short))
    }

    /// Consumes the lead byte and the `n` bytes after it; returns those.
    fn lead_and(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.remaining() < 1 + n {
            return Err(self.err(ErrorKind::Short));
        }
        let s = &self.buf[self.pos + 1..self.pos + 1 + n];
        self.pos += 1 + n;
        Ok(s)
    }

    fn take(&mut self, n: usize, start: usize) -> Result<&'a [u8], Error> {
        if self.remaining() < n {
            return Err(self.err_at(ErrorKind::Short, start));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    /// Handles `nil`: true if the value is nil (in nil mode, or a consumed
    /// 0xc0 byte in lenient mode). Strict mode rejects a 0xc0 byte.
    fn nil(&mut self) -> Result<bool, Error> {
        if self.nil_depth > 0 {
            return Ok(true);
        }
        if self.buf.get(self.pos) == Some(&NIL) {
            if self.strict {
                return Err(self.err(ErrorKind::Nil));
            }
            self.pos += 1;
            return Ok(true);
        }
        Ok(false)
    }

    fn noncanonical(&self, minimal: bool, start: usize) -> Result<(), Error> {
        if self.strict && !minimal {
            Err(self.err_at(ErrorKind::NonCanonical, start))
        } else {
            Ok(())
        }
    }

    /// Reads a length header. `fix` is (base, max) for the fix form, if
    /// any; `b8`, `b16`, `b32` are the sized forms' lead bytes. A form is
    /// the shortest (strict rule 11) when its length exceeds what the
    /// next smaller form can hold.
    fn len_header(
        &mut self,
        fix: Option<(u8, u8)>,
        b8: Option<u8>,
        b16: u8,
        b32: u8,
    ) -> Result<usize, Error> {
        let start = self.pos;
        let lead = self.peek()?;
        let fix_max = fix.map(|f| f.1 as usize);
        let (n, below) = match fix {
            Some((base, max)) if lead >= base && lead <= base + max => {
                self.pos += 1;
                ((lead - base) as usize, None)
            }
            _ if Some(lead) == b8 => (self.lead_and(1)?[0] as usize, fix_max),
            _ if lead == b16 => {
                let s = self.lead_and(2)?;
                let below = if b8.is_some() { Some(0xff) } else { fix_max };
                (u16::from_be_bytes([s[0], s[1]]) as usize, below)
            }
            _ if lead == b32 => {
                let s = self.lead_and(4)?;
                (
                    u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize,
                    Some(0xffff),
                )
            }
            _ => return Err(self.err_at(ErrorKind::Type, start)),
        };
        self.noncanonical(below.is_none_or(|b| n > b), start)?;
        Ok(n)
    }

    // ---- headers ----

    /// A map header (nil is 0 in lenient mode).
    pub fn read_map_header(&mut self) -> Result<u32, Error> {
        if self.nil()? {
            return Ok(0);
        }
        let start = self.pos;
        let n = self.len_header(Some((0x80, 0x0f)), None, 0xde, 0xdf)?;
        // Every entry takes at least two bytes; reject before looping.
        if n > self.remaining() / 2 {
            return Err(self.err_at(ErrorKind::Short, start));
        }
        Ok(n as u32)
    }

    /// An array header (nil is 0 in lenient mode).
    pub fn read_array_header(&mut self) -> Result<u32, Error> {
        if self.nil()? {
            return Ok(0);
        }
        let start = self.pos;
        let n = self.len_header(Some((0x90, 0x0f)), None, 0xdc, 0xdd)?;
        // Every element takes at least one byte.
        if n > self.remaining() {
            return Err(self.err_at(ErrorKind::Short, start));
        }
        Ok(n as u32)
    }

    // ---- scalars ----

    /// An unsigned integer of any width; nil is 0 in lenient mode.
    pub fn read_u64(&mut self) -> Result<u64, Error> {
        if self.nil()? {
            return Ok(0);
        }
        let start = self.pos;
        let lead = self.peek()?;
        let (v, minimal) = match lead {
            0x00..=0x7f => {
                self.pos += 1;
                (lead as u64, true)
            }
            0xcc => {
                let v = self.lead_and(1)?[0] as u64;
                (v, v > 0x7f)
            }
            0xcd => {
                let s = self.lead_and(2)?;
                let v = u16::from_be_bytes([s[0], s[1]]) as u64;
                (v, v > 0xff)
            }
            0xce => {
                let s = self.lead_and(4)?;
                let v = u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as u64;
                (v, v > 0xffff)
            }
            0xcf => {
                let s = self.lead_and(8)?;
                let mut b = [0u8; 8];
                b.copy_from_slice(s);
                let v = u64::from_be_bytes(b);
                (v, v > 0xffff_ffff)
            }
            _ => return Err(self.err_at(ErrorKind::Type, start)),
        };
        self.noncanonical(minimal, start)?;
        Ok(v)
    }

    fn read_uint_max(&mut self, max: u64) -> Result<u64, Error> {
        let start = self.pos;
        let v = self.read_u64()?;
        if v > max {
            return Err(self.err_at(ErrorKind::Overflow, start));
        }
        Ok(v)
    }

    pub fn read_u8(&mut self) -> Result<u8, Error> {
        Ok(self.read_uint_max(u8::MAX as u64)? as u8)
    }

    pub fn read_u16(&mut self) -> Result<u16, Error> {
        Ok(self.read_uint_max(u16::MAX as u64)? as u16)
    }

    pub fn read_u32(&mut self) -> Result<u32, Error> {
        Ok(self.read_uint_max(u32::MAX as u64)? as u32)
    }

    /// `true` or `false`; nil is false in lenient mode.
    pub fn read_bool(&mut self) -> Result<bool, Error> {
        if self.nil()? {
            return Ok(false);
        }
        match self.peek()? {
            0xc3 => {
                self.pos += 1;
                Ok(true)
            }
            0xc2 => {
                self.pos += 1;
                Ok(false)
            }
            _ => Err(self.err(ErrorKind::Type)),
        }
    }

    fn str_bytes(&mut self) -> Result<&'a [u8], Error> {
        let start = self.pos;
        let n = self.len_header(Some((0xa0, 0x1f)), Some(0xd9), 0xda, 0xdb)?;
        self.take(n, start)
    }

    /// A string; nil is "" in lenient mode. Invalid UTF-8 is an error in
    /// both modes (Go's lenient reader accepts it; see PLAN.md §4.5). In
    /// lenient mode it is reported by [`Reader::finish`], after the rest of
    /// the input decodes, so that every other verdict matches Go's.
    pub fn read_string(&mut self) -> Result<String, Error> {
        if self.nil()? {
            return Ok(String::new());
        }
        let start = self.pos;
        let b = self.str_bytes()?;
        match core::str::from_utf8(b) {
            Ok(s) => Ok(String::from(s)),
            Err(_) if self.strict => Err(self.err_at(ErrorKind::Utf8, start)),
            Err(_) => {
                self.bad_utf8.get_or_insert(start);
                Ok(String::from(self.replacement))
            }
        }
    }

    /// Ends a decode: reports a deferred invalid-UTF-8 error.
    pub fn finish(&self) -> Result<(), Error> {
        match self.bad_utf8 {
            Some(at) => Err(self.err_at(ErrorKind::Utf8, at)),
            None => Ok(()),
        }
    }

    fn bin_bytes(&mut self) -> Result<&'a [u8], Error> {
        let start = self.pos;
        let n = self.len_header(None, Some(0xc4), 0xc5, 0xc6)?;
        self.take(n, start)
    }

    /// Binary data borrowed from the input; nil is empty in lenient mode.
    pub fn read_bin_borrowed(&mut self) -> Result<&'a [u8], Error> {
        if self.nil()? {
            return Ok(&[]);
        }
        self.bin_bytes()
    }

    /// Binary data, copied; nil is empty in lenient mode.
    pub fn read_bin(&mut self) -> Result<Vec<u8>, Error> {
        Ok(Vec::from(self.read_bin_borrowed()?))
    }

    /// A `[N]byte` field: `bin` of exactly `into.len()` bytes; nil zeroes
    /// it in lenient mode.
    pub fn read_exact(&mut self, into: &mut [u8]) -> Result<(), Error> {
        if self.nil()? {
            into.fill(0);
            return Ok(());
        }
        let start = self.pos;
        let n = self.len_header(None, Some(0xc4), 0xc5, 0xc6)?;
        if n != into.len() {
            return Err(self.err_at(ErrorKind::ArrayLength, start));
        }
        into.copy_from_slice(self.take(n, start)?);
        Ok(())
    }

    /// A `time.Time` (ext 5); nil is Go's zero time in lenient mode.
    pub fn read_time(&mut self) -> Result<GoTime, Error> {
        if self.nil()? {
            return Ok(GoTime::ZERO);
        }
        let start = self.pos;
        // Go checks the length before the prefix.
        if self.remaining() < 15 {
            return Err(self.err(ErrorKind::Short));
        }
        let b = &self.buf[self.pos..self.pos + 15];
        if b[0] != 0xc7 || b[1] != 12 {
            return Err(self.err(ErrorKind::Type));
        }
        if b[2] != TIME_EXT {
            return Err(self.err(ErrorKind::Ext));
        }
        let mut s = [0u8; 8];
        s.copy_from_slice(&b[3..11]);
        let sec = i64::from_be_bytes(s);
        let raw = u32::from_be_bytes([b[11], b[12], b[13], b[14]]);
        self.pos += 15;
        if self.strict {
            return GoTime::new(sec, raw).ok_or(self.err_at(ErrorKind::NonCanonical, start));
        }
        Ok(GoTime::from_unix_normalized(sec, raw as i32 as i64))
    }

    /// A `time.Duration` (ext 7); nil is 0 in lenient mode.
    pub fn read_duration(&mut self) -> Result<GoDuration, Error> {
        if self.nil()? {
            return Ok(GoDuration(0));
        }
        let start = self.pos;
        if self.remaining() < 4 {
            return Err(self.err(ErrorKind::Short));
        }
        let b = &self.buf[self.pos..];
        if b[0] != 0xc7 {
            return Err(self.err(ErrorKind::Type));
        }
        let n = b[1] as usize;
        if n > 9 {
            return Err(self.err(ErrorKind::Type));
        }
        if b.len() < n + 3 {
            return Err(self.err(ErrorKind::Short));
        }
        if b[2] != DURATION_EXT {
            return Err(self.err(ErrorKind::Ext));
        }
        let payload = &b[3..3 + n];
        if self.strict && !(n == 9 && payload[0] == 0xd3) {
            return Err(self.err_at(ErrorKind::NonCanonical, start));
        }
        let v = read_int64_in(payload).map_err(|k| self.err_at(k, start + 3))?;
        self.pos += 3 + n;
        Ok(GoDuration(v))
    }

    // ---- composites ----

    pub(crate) fn signed_key<T: TryFrom<i64>>(&mut self) -> Result<T, Error> {
        let at = self.pos;
        let v = if self.nil()? {
            0
        } else {
            let lead = self.peek()?;
            let v = read_int64_in(&self.buf[at..]).map_err(|k| self.err_at(k, at))?;
            let width = if (0xd0..=0xd3).contains(&lead) {
                1 << (lead - 0xd0)
            } else {
                0
            };
            self.noncanonical(width == crate::map::signed_width(v), at)?;
            self.pos += width + 1;
            v
        };
        T::try_from(v).map_err(|_| self.err_at(ErrorKind::Overflow, at))
    }

    /// Decode fresh entries. In lenient mode a repeated key replaces its value.
    pub fn read_map<K: crate::MapKey, V>(
        &mut self,
        map: &mut crate::BTreeMap<K, V>,
        mut value: impl FnMut(&mut Self) -> Result<V, Error>,
    ) -> Result<(), Error> {
        let at = self.pos;
        if self.depth
            >= if self.strict {
                STRICT_MAX_DEPTH
            } else {
                LENIENT_MAX_DEPTH
            }
        {
            return Err(self.err(ErrorKind::Depth));
        }
        let n = self.read_map_header()? as usize;
        let charge = n.saturating_mul(core::mem::size_of::<(K, V)>() + 16);
        self.budget = self
            .budget
            .checked_sub(charge)
            .ok_or(self.err_at(ErrorKind::TooLarge, at))?;
        self.depth += 1;
        map.clear();
        for _ in 0..n {
            let at = self.pos;
            let key = K::read_key(self)?;
            if self.strict && map.last_key_value().is_some_and(|(prev, _)| prev >= &key) {
                return Err(self.err_at(ErrorKind::NonCanonical, at));
            }
            let item = value(self)?;
            if map.insert(key, item).is_some() && self.bad_utf8.is_some() {
                self.may_overwrite = true;
            }
        }
        self.depth -= 1;
        Ok(())
    }

    /// A slice. Elements are decoded in place: like Go, a slice that is
    /// not longer than before keeps (and decodes into) its first elements;
    /// a longer one starts from fresh zero values.
    pub fn read_slice<T: Default>(
        &mut self,
        v: &mut Vec<T>,
        mut elem: impl FnMut(&mut Self, &mut T) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let start = self.pos;
        let n = self.read_array_header()? as usize;
        if n <= v.len() {
            v.truncate(n);
        } else {
            let bytes = n.saturating_mul(core::mem::size_of::<T>().max(1));
            if bytes > self.budget {
                return Err(self.err_at(ErrorKind::TooLarge, start));
            }
            self.budget -= bytes;
            v.clear();
            v.resize_with(n, T::default);
        }
        for e in v.iter_mut() {
            elem(self, e)?;
        }
        Ok(())
    }

    /// Starts decoding a struct (a map). The generated `decode_into`
    /// calls this, then [`StructDecoder::next`] until it returns
    /// [`Step::Done`].
    pub fn begin_struct(&mut self, schema: &'static StructSchema) -> Result<StructDecoder, Error> {
        let limit = if self.strict {
            STRICT_MAX_DEPTH
        } else {
            LENIENT_MAX_DEPTH
        };
        if self.depth >= limit {
            return Err(self.err(ErrorKind::Depth));
        }
        self.depth += 1;
        let total = self.read_map_header()?;
        let n = schema.keys.len() as u32;
        Ok(StructDecoder {
            schema,
            encoded_left: total,
            // Go: maxFields - totalEncodedFields, in uint32 (it wraps).
            missing_left: n.wrapping_sub(total),
            next_miss: None,
            found: [0; 4],
            last_zid: None,
            key_at: 0,
        })
    }

    /// Reads a map key: the raw key bytes. Lenient: nil is the empty key;
    /// a `bin` key fails as it does in Go. Strict: `str` only.
    fn read_key(&mut self) -> Result<&'a [u8], Error> {
        if !self.strict && self.buf.get(self.pos) == Some(&NIL) {
            self.pos += 1;
            return Ok(&[]);
        }
        let start = self.pos;
        match self.peek()? {
            0xa0..=0xbf | 0xd9..=0xdb => self.str_bytes(),
            0xc4..=0xc6 if !self.strict => {
                // Go retries as bin on its exhausted remainder: always short.
                Err(self.err_at(ErrorKind::Short, start))
            }
            _ if self.strict => Err(self.err_at(ErrorKind::BadKey, start)),
            _ => Err(self.err_at(ErrorKind::Type, start)),
        }
    }

    // ---- skipping unknown values ----

    /// Skips one value: Go's `msgp.Skip` in lenient mode, the strict
    /// rules (applied to everything inside it) in strict mode.
    pub fn skip(&mut self) -> Result<(), Error> {
        if self.strict {
            self.skip_strict(false)
        } else {
            self.skip_lenient()
        }
    }

    fn skip_lenient(&mut self) -> Result<(), Error> {
        // Iterative: `pending` counts values still to skip.
        let mut pending: u64 = 1;
        while pending > 0 {
            pending -= 1;
            let start = self.pos;
            let lead = self.peek()?;
            let b = &self.buf[self.pos..];
            let be = |n: usize| -> Result<u64, Error> {
                if b.len() < 1 + n {
                    return Err(Error::new(ErrorKind::Short, start));
                }
                let mut v = 0u64;
                for &x in &b[1..1 + n] {
                    v = v << 8 | x as u64;
                }
                Ok(v)
            };
            let (size, children): (u64, u64) = match lead {
                0x00..=0x7f | 0xe0..=0xff | 0xc0 | 0xc2 | 0xc3 => (1, 0),
                0x80..=0x8f => (1, 2 * (lead & 0x0f) as u64),
                0x90..=0x9f => (1, (lead & 0x0f) as u64),
                0xa0..=0xbf => (1 + (lead & 0x1f) as u64, 0),
                0xc1 => return Err(self.err(ErrorKind::InvalidPrefix)),
                0xc4 | 0xd9 => (2 + be(1)?, 0),
                0xc5 | 0xda => (3 + be(2)?, 0),
                0xc6 | 0xdb => (5 + be(4)?, 0),
                0xc7 => (3 + be(1)?, 0),
                0xc8 => (4 + be(2)?, 0),
                0xc9 => (6 + be(4)?, 0),
                0xca => (5, 0),
                0xcb => (9, 0),
                0xcc | 0xd0 => (2, 0),
                0xcd | 0xd1 => (3, 0),
                0xce | 0xd2 => (5, 0),
                0xcf | 0xd3 => (9, 0),
                0xd4 => (3, 0),
                0xd5 => (4, 0),
                0xd6 => (6, 0),
                0xd7 => (10, 0),
                0xd8 => (18, 0),
                0xdc => (3, be(2)?),
                0xdd => (5, be(4)?),
                0xde => (3, 2 * be(2)?),
                0xdf => (5, 2 * be(4)?),
            };
            if (self.remaining() as u64) < size {
                return Err(self.err(ErrorKind::Short));
            }
            self.pos += size as usize;
            pending += children;
        }
        Ok(())
    }

    fn skip_strict(&mut self, ordinary: bool) -> Result<(), Error> {
        if self.depth >= STRICT_MAX_DEPTH {
            return Err(self.err(ErrorKind::Depth));
        }
        let start = self.pos;
        match self.peek()? {
            NIL => Err(self.err(ErrorKind::Nil)),
            0x00..=0x7f | 0xcc..=0xcf => self.read_u64().map(|_| ()),
            0xc2 | 0xc3 => self.read_bool().map(|_| ()),
            0xa0..=0xbf | 0xd9..=0xdb => {
                let b = self.str_bytes()?;
                core::str::from_utf8(b)
                    .map(|_| ())
                    .map_err(|_| self.err_at(ErrorKind::Utf8, start))
            }
            0xc4..=0xc6 => self.bin_bytes().map(|_| ()),
            0x90..=0x9f | 0xdc | 0xdd => {
                let n = self.read_array_header()?;
                self.depth += 1;
                for _ in 0..n {
                    self.skip_strict(false)?;
                }
                self.depth -= 1;
                Ok(())
            }
            0x80..=0x8f | 0xde | 0xdf => {
                let n = self.read_map_header()?;
                self.depth += 1;
                let mut text: Option<&[u8]> = None;
                let mut zid: Option<u64> = None;
                let mut number: Option<i128> = None;
                let mut signed = None;
                for i in 0..n {
                    let at = self.pos;
                    let lead = self.peek()?;
                    let mut clue = false;
                    if matches!(lead,0xa0..=0xbf|0xd9..=0xdb) {
                        if number.is_some() {
                            return Err(self.err(ErrorKind::Type));
                        }
                        let raw = self.str_bytes()?;
                        core::str::from_utf8(raw).map_err(|_| self.err_at(ErrorKind::Utf8, at))?;
                        let id = parse_key(raw).and_then(|k| k.zid);
                        if zid.is_some() || (i == 0 && !ordinary && id.is_some()) {
                            let z = id.ok_or(self.err_at(ErrorKind::BadKey, at))?;
                            self.noncanonical(zid.is_none_or(|p| z > p), at)?;
                            zid = Some(z);
                            clue = raw.ends_with(b"_map");
                        } else {
                            self.noncanonical(text.is_none_or(|p| raw > p), at)?;
                            text = Some(raw);
                        }
                    } else {
                        if text.is_some() || zid.is_some() {
                            return Err(self.err(ErrorKind::Type));
                        }
                        let key = match lead {
                            0xd0..=0xd3 | 0xe0..=0xff => {
                                if signed == Some(false) {
                                    return Err(self.err(ErrorKind::Type));
                                }
                                signed = Some(true);
                                self.signed_key::<i64>()? as i128
                            }
                            0xcc..=0xcf => {
                                if signed == Some(true) {
                                    return Err(self.err(ErrorKind::Type));
                                }
                                signed = Some(false);
                                self.read_u64()? as i128
                            }
                            _ => self.read_u64()? as i128,
                        };
                        self.noncanonical(number.is_none_or(|p| key > p), at)?;
                        number = Some(key);
                    }
                    self.skip_strict(clue)?;
                }
                self.depth -= 1;
                Ok(())
            }
            0xc7 => {
                let b = &self.buf[self.pos..];
                if b.len() >= 3 && b[1] == 12 && b[2] == TIME_EXT {
                    self.read_time().map(|_| ())
                } else if b.len() >= 3 && b[1] == 9 && b[2] == DURATION_EXT {
                    self.read_duration().map(|_| ())
                } else {
                    Err(self.err(ErrorKind::Ext))
                }
            }
            0xc1 => Err(self.err(ErrorKind::InvalidPrefix)),
            0xc8 | 0xc9 | 0xd4..=0xd8 => Err(self.err(ErrorKind::Ext)),
            _ => Err(self.err(ErrorKind::Type)), // signed ints, floats
        }
    }
}

/// Go's `ReadInt64Bytes` over a duration's payload (lenient): positive or
/// negative fixint, int8..int64, or nil (0).
fn read_int64_in(b: &[u8]) -> Result<i64, ErrorKind> {
    let lead = *b.first().ok_or(ErrorKind::Short)?;
    let need = |n: usize| {
        if b.len() < 1 + n {
            Err(ErrorKind::Short)
        } else {
            Ok(&b[1..1 + n])
        }
    };
    Ok(match lead {
        NIL => 0,
        0x00..=0x7f => lead as i64,
        0xe0..=0xff => lead as i8 as i64,
        0xd0 => need(1)?[0] as i8 as i64,
        0xd1 => {
            let s = need(2)?;
            i16::from_be_bytes([s[0], s[1]]) as i64
        }
        0xd2 => {
            let s = need(4)?;
            i32::from_be_bytes([s[0], s[1], s[2], s[3]]) as i64
        }
        0xd3 => {
            let s = need(8)?;
            let mut a = [0u8; 8];
            a.copy_from_slice(s);
            i64::from_be_bytes(a)
        }
        _ => return Err(ErrorKind::Type),
    })
}

/// What the generated code tells the reader about one struct type.
pub struct StructSchema {
    /// The Go type name, for diagnostics.
    pub name: &'static str,
    /// Go's field table: each field's key (without the msgpack header).
    /// Fields with zids come first, at index = zid; then fields excluded
    /// with `msg:"-"` or a negative zid. Without zids, source order.
    pub keys: &'static [&'static [u8]],
    /// Placeholders (`struct{}`, `msg:"-"`, negative zid): key "", never
    /// written, skipped when read. They still count in Go's missing-field
    /// arithmetic, so they are kept.
    pub skip: &'static [bool],
    /// Whether the struct's fields carry zids. Without zids, keys are
    /// `Name__clue` and strict mode accepts no unknown keys.
    pub has_zids: bool,
    /// The number of zids: fields `0..num_zids` are addressed by zid.
    pub num_zids: usize,
}

impl StructSchema {
    fn lookup(&self, key: &[u8]) -> Option<usize> {
        self.keys.iter().position(|k| *k == key)
    }
}

/// One step of decoding a struct.
pub enum Step {
    /// Field `i` is in the input: decode it.
    Field(usize),
    /// Field `i` is missing: decode it anyway; the reader is in nil mode,
    /// so it becomes its zero value.
    Missing(usize),
    /// The struct is complete.
    Done,
}

/// The per-struct decoding loop. It follows Go's generated
/// `UnmarshalMsg`: first the encoded fields, then each missing field read
/// as nil, with the same counting.
pub struct StructDecoder {
    schema: &'static StructSchema,
    encoded_left: u32,
    missing_left: u32,
    next_miss: Option<usize>,
    found: [u64; 4],
    last_zid: Option<u64>,
    /// Where the key of the field last returned starts.
    key_at: usize,
}

impl StructDecoder {
    fn found(&self, i: usize) -> bool {
        self.found[i / 64] >> (i % 64) & 1 == 1
    }

    fn set_found(&mut self, i: usize) {
        self.found[i / 64] |= 1 << (i % 64);
    }

    /// The next step. Unknown keys (and placeholder fields) are skipped
    /// here.
    pub fn next(&mut self, r: &mut Reader<'_>) -> Result<Step, Error> {
        let schema = self.schema;
        let n = schema.keys.len();
        loop {
            if self.encoded_left == 0 && self.missing_left == 0 {
                return Ok(self.done(r));
            }
            if self.encoded_left > 0 {
                self.encoded_left -= 1;
                let kstart = r.pos;
                let key = r.read_key()?;
                let idx = if r.strict {
                    self.strict_key(r, key, kstart)?
                } else {
                    schema.lookup(key)
                };
                match idx {
                    Some(i) if !schema.skip[i] => {
                        if r.bad_utf8.is_some() && self.found(i) {
                            r.may_overwrite = true;
                        }
                        self.set_found(i);
                        self.key_at = kstart;
                        return Ok(Step::Field(i));
                    }
                    _ if r.strict => r.skip_strict(key.ends_with(b"_map"))?,
                    _ => r.skip_lenient()?,
                }
            } else {
                let mut m = match self.next_miss {
                    Some(m) => m,
                    None => {
                        r.nil_depth += 1;
                        0
                    }
                };
                while m < n && (self.found(m) || schema.skip[m]) {
                    m += 1;
                }
                self.next_miss = Some(m);
                if m == n {
                    return Ok(self.done(r));
                }
                self.missing_left -= 1;
                self.set_found(m);
                return Ok(Step::Missing(m));
            }
        }
    }

    fn done(&mut self, r: &mut Reader<'_>) -> Step {
        if self.next_miss.is_some() {
            r.nil_depth -= 1;
            self.next_miss = None;
        }
        self.encoded_left = 0;
        self.missing_left = 0;
        r.depth -= 1;
        Step::Done
    }

    /// Strict rules 2, 3 and 4. Returns the field index, or None for an
    /// unknown zid (to be skipped).
    fn strict_key(&mut self, r: &Reader<'_>, key: &[u8], at: usize) -> Result<Option<usize>, Error> {
        let schema = self.schema;
        let zid = if schema.has_zids {
            parse_key(key)
                .and_then(|k| k.zid)
                .ok_or(r.err_at(ErrorKind::BadKey, at))?
        } else {
            // Without zids there is no evolution: keys must be known, and
            // their order is the field order.
            parse_key(key).ok_or(r.err_at(ErrorKind::BadKey, at))?;
            schema.lookup(key).ok_or(r.err_at(ErrorKind::BadKey, at))? as u64
        };
        if self.last_zid.is_some_and(|l| zid <= l) {
            return Err(r.err_at(ErrorKind::NonCanonical, at));
        }
        self.last_zid = Some(zid);
        let known = if schema.has_zids {
            schema.num_zids
        } else {
            schema.keys.len()
        };
        if zid >= known as u64 {
            return Ok(None);
        }
        let i = zid as usize;
        if !schema.skip[i] && schema.keys[i] != key {
            return Err(r.err_at(ErrorKind::KeyMismatch, at));
        }
        Ok(Some(i))
    }

    /// Strict rule 13: called after decoding a present field, with whether
    /// its value is one the writer omits. The error is at the field's key.
    pub fn check_present(&self, r: &Reader<'_>, empty: bool) -> Result<(), Error> {
        if r.strict && empty {
            Err(r.err_at(ErrorKind::NonCanonical, self.key_at))
        } else {
            Ok(())
        }
    }
}

/// The deleg3 `Critical` rule: a listed zid this reader does not know
/// (at or above `num_zids`) is a version error. Strict mode only.
pub fn check_critical(r: &Reader<'_>, critical: &[u16], num_zids: usize) -> Result<(), Error> {
    if r.strict && critical.iter().any(|&z| z as usize >= num_zids) {
        Err(r.err(ErrorKind::Version))
    } else {
        Ok(())
    }
}
