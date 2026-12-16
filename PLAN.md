# greenpack-rs: plan for a Rust port of greenpack

Status: plan, 2026-12-16. Nothing is implemented yet.

## 1. Why

deleg3 moved from hand-written TLS-style layouts to greenpack
(DELEGATE3.md draft 3 §1.1). The wire schema is
`crusty/deleg3/delegate3_schema.go`. The bank side is Go and uses greenpack
directly. The client core, `crusty` (Rust, `no_std` + `alloc`,
`forbid(unsafe_code)`, compiled to wasm32), needs a Rust implementation that:

- produces **the same bytes** as the Go encoder for the same values;
- under the strict profile, **accepts and rejects exactly the same inputs**
  as the Go decoder, with the same meaning.

Any difference between the two decoders is a security bug: a parser
differential.

**Reference implementation:** greenpack **v0.544.0** (commit `4bbf5a9`).
It includes the fix for truncated fixed-size arrays. All compatibility
tests pin this version, and the version is bumped deliberately.

## 2. Scope

**In scope:** the subset of greenpack that the deleg3 schema uses, plus
greenpack's built-in time and duration extensions (used throughout
rpc_hybrid), plus the strict profile:

| Go type in schema | Clue | msgpack encoding |
|---|---|---|
| `uint8`, `uint16`, `uint32`, `uint64` | `u08` `u16` `u32` `u64` | shortest of positive fixint, uint8/16/32/64 |
| `bool` | `boo` | `true` / `false` |
| `string` | `str` | `str8/16/32`, fixstr |
| `[]byte` | `bin` | `bin8/16/32` |
| `[N]byte` | `ary` | `bin` of exactly N bytes |
| `[]T` (T: unsigned integer, `[]byte`, struct) | `slc` | array header + elements |
| nested struct | `rct` | map |
| named type (`type T uint8`, `type S string`, …) | `rct` | as its underlying type |
| `time.Time` | `tim` | `ext8`, type 5, 12-byte payload (section 3, item 10) |
| `time.Duration` | `dur` | `ext8`, type 7, 9-byte payload (section 3, item 11) |

**Out of scope for v1:**
- floats, complex numbers (ext 3 and 4), signed integers, `int`/`uint`;
- greenpack's dedup extension (ext 6);
- user-registered extensions (`//msgp:extension`): see section 3, item 12;
- interfaces, maps, pointers;
- greenpack's "nil bits" stack;
- msgpack1 raw strings;
- the generator's SQL helpers.

The schema uses none of these. A schema that tries to is rejected by the
generator (section 5).

## 3. Wire format, as Go v0.544.0 writes it

These rules were read from the generator's output and `msgp/write_bytes.go`.
Each becomes a golden-vector test (section 7).

1. **A struct is a msgpack map.** The header is the shortest form for the
   number of fields written: fixmap up to 15, then map16, then map32.
2. **Keys** are msgpack `str` values of the form `fmt.Sprintf("%s_zid%02d_%s",
   Name, zid, clue)`, for example `BankID_zid05_ary` or
   `Capabilities_zid12_slc`. zids of 100 and up have three digits.
3. **Fields are written in zid order.**
4. **Empty fields are omitted:**
   - an integer that is 0;
   - `false`;
   - an empty string, `[]byte` or slice.

   **Always written:** fixed-size arrays, even all-zero ones, and nested
   structs, even empty ones.
5. **Integers** use the shortest unsigned form: positive fixint up to 127,
   then uint8, uint16, uint32, uint64. Signed forms are never written.
6. **`[]byte` and `[N]byte`** are written as `bin8` up to 255 bytes, then
   `bin16`, then `bin32`. Never as `str`.
7. **Strings** use the shortest of fixstr, `str8`, `str16`, `str32`.
8. **Slices** use the shortest array header, then their elements.
9. **Named types get the clue `rct`.** A field of a named type, such as
   `Kind` declared as `type Kind uint8`, is keyed `Kind_zid01_rct`, whatever
   the type stands for. The value is still encoded as its underlying type, a
   uint8 here. This is intended: the key stays the same if the named type's
   underlying type later changes. greenpack-rs must reproduce it exactly.
   - **Writer:** a field declared with a named type gets `rct`. A field
     declared directly as `uint8` gets `u08`.
   - **Reader:** it matches on the full key and decodes the value by the
     schema's underlying type, so for `rct` keys the clue says nothing
     about the value's encoding.
   - **The deleg3 schema** declares its `Kind` fields as plain `uint8`, so
     that every key states its value's type. It may use named types
     elsewhere if that flexibility is wanted.
10. **`time.Time` is ext type 5, always 15 bytes:**
    `c7 0c 05 ‖ i64 seconds since 1970 (big-endian) ‖ i32 nanoseconds (big-endian)`.
    - The writer converts to UTC first, so the time zone is lost: the same
      instant in any zone encodes identically. The reader returns local
      time; only the instant matters.
    - **Empty means Go's zero time,** 0001-01-01 00:00:00 UTC, which is
      Unix second −62135596800 with 0 ns. That field is omitted. The Unix
      epoch is *not* empty and is written.
    - A missing field, or `nil`, decodes to Go's zero time. So the Rust
      type's default must be Go's zero time, never the Unix epoch.
    - The msgpack standard timestamp (ext −1) is not used and is rejected.
11. **`time.Duration` is ext type 7, always 12 bytes:**
    `c7 09 07 d3 ‖ i64 nanoseconds (big-endian)`. The payload is a complete
    msgpack `int64` value, always in the 9-byte `d3` form.
    - **A zero duration is still written:** greenpack never treats a
      `Duration` as empty, unlike every other integer.
12. **User-registered extensions are not ported in v1.** They are types
    implementing `msgp.Extension` and named in `//msgp:extension`. In
    v0.544.0 the generated code for a struct field of such a type does not
    compile, as either a value or a pointer: the `nil` path assigns
    `msgp.RawExtension` to the field. Nothing in rpc_hybrid or deleg3 uses
    them. If they are needed:
    - fix the Go generator first;
    - then add a Rust trait mirroring `msgp.Extension`: `EXT_TYPE: i8`,
      `len`, `write_to`, `read_from`;
    - give the strict profile a rule for them like rule 12.

## 4. Decoding

### 4.1 What Go v0.544.0 accepts (lenient mode)

**Settled by test.** `crusty/deleg3/lenient_go_test.go`
(`TestGoLenientDecoding`) runs each case below against the generated Go
decoders. It fails if a greenpack upgrade changes any verdict. The Rust
lenient mode must give the same verdict and value on every row. It is used
only for differential testing and for non-security data.

| Input | Go v0.544.0 | Strict rule that rejects it |
|---|---|---|
| unsigned field, positive fixint | accept | — |
| unsigned field, non-shortest form (`0xcc 05`, `0xcd 0005`) | accept, value 5 | 11 |
| unsigned field, any signed form (`0xd0 05`, negative fixint, `0xd3 …5`) | reject | 7 |
| unsigned field, value too large for its width | reject | 7 |
| `nil` in an integer, bool or `[N]byte` field | accept, zero value | 5 |
| `nil` as the whole top-level object | accept, zero struct | 5 |
| bool, float in an integer field; int in a bool field | reject | 9 |
| `str` in a `bin` or `[N]byte` field; `bin` in a `str` field | reject | 9 |
| `str` that is not valid UTF-8 | accept | 8 |
| `[N]byte` with the wrong declared length | reject | 6 |
| `[N]byte` whose bytes run past the input (fixed in v0.544.0) | reject | 6 |
| key encoded as `bin` | reject (by accident: the fallback hits a short read) | 2 |
| known name with the wrong clue (`Purpose_zid04_u16`) | **skipped**, field stays zero | 4 |
| unknown zid, any value | skipped | — |
| duplicate key | accept, last value wins | 3 |
| map count larger than the entries present | reject | 10 |
| huge declared map, `bin` or `str` length with short input | reject, no allocation | 10 |
| trailing bytes after the object | returned to the caller, not rejected | 1 |

**`time.Time` and `time.Duration`.** These are pinned by
`gocompat/ext_test.go`: `TestExtWrite` pins the bytes written and
`TestExtLenientRead` pins what is read.

| Input | Go v0.544.0 | Strict rule |
|---|---|---|
| time, nanoseconds ≥ 10⁹ (e.g. exactly 10⁹) | accept, normalized (+1 s) | 12 |
| time, nanoseconds with the sign bit set (`ffffffff`) | accept as −1 ns, borrowing a second | 12 |
| time or duration `nil` | accept, zero value | 5 |
| time as `fixext8`, or as msgpack standard timestamp (ext −1) | reject | 9 |
| ext type 6 in a time field, ext type 5 in a duration field | reject | 9 |
| time, `ext8` length other than 12 | reject | 9 |
| duration payload in a shorter signed form (`c7 01 07 05`, `c7 02 07 d0 05`) | accept | 12 |
| duration length 9, fixint payload followed by 8 ignored bytes | **accept**, the 8 bytes are ignored | 12 |
| duration payload as `uint64` (`cf`) | reject | 9 |
| duration `ext8` length over 9, or as `fixext8` | reject | 9 |
| duration declared length past the end of input | reject | 10 |

Notes for the port:
- **Matching is by the full key string.** That is why a wrong clue is
  skipped rather than rejected.
- **Missing fields are zeroed.**

### 4.2 Strict profile (deleg3 security decoding)

Both Rust and Go implement this profile. Go needs it too: see section 6.
These are the rules in DELEGATE3.md §1.1, repeated here as implementation
requirements. Each violation is an error, never a skip:

1. trailing bytes after the top-level object;
2. a key that is not a `str`, or not of the form `<Name>_zid<NN>_<clue>`
   (the name is ASCII `[A-Za-z0-9]+`, and NN is decimal with no sign and no
   leading zeros beyond the two-digit minimum);
3. two keys with the same zid, even with different names or clues;
4. a key with a known zid whose name or clue differs from the schema's;
5. `nil` anywhere;
6. a `[N]byte` field of the wrong length, or whose bytes run past the end;
7. an integer that does not fit the field's declared type, or any signed
   msgpack form;
8. a `str` value that is not valid UTF-8;
9. `ext`, except the exact form that rule 12 allows; `float`; a msgpack
   standard timestamp; or a `map` where a scalar is expected;
10. nesting deeper than 64 levels, a top-level object over 1 MiB, or a
    declared length (map, array, string or binary) larger than the
    remaining input. The last check must happen before any allocation.
11. a non-shortest encoding of an integer, or of a map, array, `str` or
    `bin` length. The writer always uses the shortest form (section 3), so
    every value has exactly one accepted encoding.
12. a `tim` or `dur` field in any form but the one the writer produces:
    - **tim:** exactly `c7 0c 05`, eight bytes of seconds (any `i64`), then
      four bytes of nanoseconds, which must be below 10⁹ when read as
      unsigned;
    - **dur:** exactly `c7 09 07 d3`, then eight bytes (any `i64`).

    Then each instant and each duration has exactly one accepted encoding,
    as rule 11 gives for integers. Go's normalization of out-of-range
    nanoseconds, and its loose duration payloads, both stay in lenient
    mode.

Then the deleg3 layer applies:
- **`Critical`:** if any listed zid is greater than the highest zid the
  reader knows for that struct, reject with `version`.
- **`Kind`:** it must equal the expected type code, or the error is
  `version`.

Unknown zids that are not listed in `Critical` are skipped. That is how the
schema evolves.

### 4.3 Borrowed decoding

- `TBS`, `Body`, `Entry` and other opaque `[]byte` fields decode to
  `&'a [u8]` slices borrowed from the input. There is no copy, and the
  exact bytes remain available for signature checks and hashing.
- Owned variants (`Vec<u8>`) exist for state the app stores.

### 4.4 Rust types for time and duration

`no_std` has no clock or calendar, and `core::time::Duration` is unsigned.
So the runtime crate defines its own two types:

```rust
/// A Go time.Time instant: seconds since 1970-01-01 UTC, plus nanoseconds.
/// Default is Go's zero time, not the Unix epoch.
pub struct GoTime { pub unix_secs: i64, pub nanos: u32 }  // nanos < 1_000_000_000
impl GoTime {
    pub const ZERO: GoTime = GoTime { unix_secs: -62_135_596_800, nanos: 0 };
    pub fn is_zero(&self) -> bool { *self == Self::ZERO }  // omitted when written
}
impl Default for GoTime { fn default() -> Self { Self::ZERO } }

/// A Go time.Duration: signed nanoseconds.
pub struct GoDuration(pub i64);
```

- Constructors enforce `nanos < 10⁹`, so the writer can only emit what
  strict rule 12 accepts.
- **Conversions to other crate types** live behind optional features, so
  that the core crate keeps no dependencies:
  - `GoDuration` ↔ `core::time::Duration`, failing on negative values;
  - `GoTime` ↔ `std::time::SystemTime`, under a `std` feature;
  - `GoTime` ↔ `js_sys::Date` for wasm.
- **The lenient reader** reproduces Go's normalization of out-of-range
  nanoseconds:
  - read the 4-byte field as a signed `i32`;
  - fold the whole seconds into `unix_secs` with floor division;
  - keep the remainder as the nanoseconds.

  `TestExtLenientRead` gives the expected results.

## 5. Code generation

**Decision: extend the Go generator to emit Rust.** The alternative is a
Rust derive macro over hand-written Rust structs.

- The Go file stays the only schema: there are no mirror structs to keep in
  sync.
- `greenpack -file delegate3_schema.go -rust ../src/wire3/gen.rs` reuses
  greenpack's existing Go parser, zid checks and clue logic.
- The emitter lives in a new `gen/rust/` package in the greenpack repo.
  It refuses types outside section 2's table, with a clear error.

**Generated Rust per struct:**
- a struct with borrowed (`'a`) and owned forms;
- `encode(&self, out: &mut Vec<u8>)`;
- `decode_strict(input: &'a [u8]) -> Result<(Self, &'a [u8])>` and a
  top-level `decode_strict_all` that rejects trailing bytes;
- `decode_lenient`, for tests only, behind a feature flag;
- `const MAX_ZID: u16` and the exact key strings as `&'static [u8]`
  constants;
- a `match` on the key bytes, with no hashing and no allocation per key.

**The runtime crate** (`crusty/greenpack-rs`, crate name `greenpack`):
- msgpack primitives: read and write headers, unsigned integers, bool,
  str, bin, and the `ext8` forms of `GoTime` and `GoDuration` (section 4.4);
- key parsing and the strict-profile checks;
- a skip function that skips an unknown value with the same bounds checks;
- error types.

Its constraints:
- `no_std` + `alloc`, `#![forbid(unsafe_code)]`;
- no panics on any input (fuzzed);
- no recursion deeper than the limit;
- no dependencies beyond `core` and `alloc`. In particular no `rmp`
  (msgpack for Rust), whose acceptance rules we do not control.

## 6. Changes needed in Go greenpack

1. **Strict profile.** Generate an `UnmarshalMsgStrict` per type, or add a
   `RuntimeConfig.Strict` flag honored by the generated code. It enforces
   section 4.2:
   - duplicate zids, `nil`, `bin` keys;
   - a known zid with a different key;
   - signed forms and non-shortest forms;
   - UTF-8 validation, size limits and trailing bytes. It must not change the lenient path that other users rely on.
2. **Expose each struct's highest zid** (`MaxZid() int`) and its key
   strings, for the `Critical` check.
3. **The Rust emitter** (section 5).
4. **Truncation fix** (done in v0.544.0). Keep `TestReadExactBytesTruncated`
   in `msgp/`.
5. Audit the other `Read*Bytes` functions in `msgp/read_bytes.go` for the
   same missing-length pattern. `crusty/deleg3/truncation_test.go` covers
   the schema's types end to end, but other users' types may use other
   readers.

## 7. Tests

**Golden vectors (Go → Rust):**
- A Go program under `crusty/deleg3/genvectors` builds, from a
  deterministic seed, populated values of **every** schema type:
  - one minimal (all empty);
  - one maximal (every field set, long slices, 3-digit zids where present);
  - several random.
- It writes `crusty/test_vectors/greenpack/<Type>.json`, holding the
  hex-encoded bytes and a JSON rendering of the values.
- Rust decodes each one and compares the values field by field, then
  re-encodes and compares the bytes. Both must be identical.

Besides the schema's types, the vectors cover `gocompat.Times`:
- zero time;
- the Unix epoch;
- pre-1970 instants;
- `i64` extremes of seconds;
- the largest allowed nanoseconds, 999999999;
- negative, zero and extreme durations.

**Reverse vectors (Rust → Go):**
- Rust writes the same structure of vectors from its own values.
- A Go test decodes them with v0.544.0 and re-encodes, requiring identical
  bytes.

**Negative vectors:** one hand-built case per strict rule in section 4.2,
plus:
- every truncated prefix of each golden vector;
- a duplicate zid with a different name;
- `nil` in each field kind;
- a `bin` key;
- a signed integer form;
- invalid UTF-8;
- an over-long declared length;
- a non-shortest integer, and a non-shortest map, array, `str` and `bin`
  length;
- every row of `TestGoLenientDecoding` (section 4.1), whose last column
  gives the expected strict verdict.

Go strict and Rust strict must give the same verdict and the same error
class on every one.

**Differential fuzzing:**
- A `cargo fuzz` target decodes arbitrary bytes as each top-level type and
  writes `(input, verdict, canonical re-encoding)` for interesting inputs
  into a corpus directory.
- A Go test replays that corpus with the Go strict decoder and fails on any
  disagreement.
- Go's native fuzzer runs the reverse direction. Its corpus stays in
  `testdata/`, which the Go fuzzer owns; committed corpus seeds go in
  `crusty/test_vectors/`.

**Round-trip property:** for any value, `decode_strict(encode(v)) == v`.
For any accepted input, `encode(decode_strict(b)) == b` holds only when `b`
contains no unknown zids; with unknown zids, re-encoding drops them.

**wasm:** run the vector tests under `wasm32-unknown-unknown` with
wasmtime, as crusty does today.

## 8. Milestones

1. **The runtime crate:**
   - primitives, strict and lenient readers, skip, and writer;
   - `GoTime` and `GoDuration`;
   - unit tests against hand-written byte strings for every rule in
     sections 3 and 4.
2. **Go greenpack changes:**
   - the strict profile, `MaxZid` and key constants;
   - tests in the greenpack repo;
   - a new tag, which the user cuts.
3. **The Rust emitter in greenpack:**
   - generate `crusty/src/wire3/gen.rs` from the schema;
   - compile-check it under `no_std`.
4. **Vectors and differential tests:**
   - golden, reverse and negative vectors;
   - the differential fuzz loop;
   - both directions green against v0.544.0, or its successor.
5. **Integration:**
   - crusty's deleg3 code uses `wire3`;
   - the old `wire.rs` (cryptobyte) is deleted. There is no back-compat
     (deleg2 is gone).

## 9. Decisions (formerly open questions)

1. **Signed forms in unsigned fields:** Go rejects them; settled by
   `TestGoLenientDecoding` (section 4.1). Rust's lenient mode rejects them
   too.
2. **`Critical` stays per struct.** A new field inside a nested struct is
   listed in that nested struct's own `Critical`, which every reader checks
   when decoding it. No path syntax is needed.
3. **Generated code is committed,** both the Rust `gen.rs` and the Go
   `delegate3_schema_gen.go`. A CI check, to be added in milestone 3,
   regenerates both from the schema and fails if either changes.
4. **User-registered extensions wait for a Go generator fix.** Section 3,
   item 12 has the details. Time and duration are in v1.
5. **Field names in the deleg3 schema are `[A-Za-z0-9]+`,** with no
   underscores. Strict rule 2 can then parse any key, including unknown
   future ones, by splitting on its last two underscores. Go greenpack
   allows underscores in names, so this is a schema convention, enforced by
   the generator's deleg3 mode.
