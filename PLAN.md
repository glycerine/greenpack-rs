# greenpack-rs: plan for a Rust port of greenpack

Status, 2026-12-16: milestones 1 to 4 are implemented (section 8): Go
greenpack v0.545.0 has the strict profile (`greenpack -strict`), and Go
and Rust are compared in both directions, in both modes. crusty's
integration remains. The README covers usage.

## 1. Why

deleg3 moved from hand-written TLS-style layouts to greenpack
(DELEGATE3.md draft 3 §1.1). The wire schema is
`crusty/deleg3/delegate3_schema.go` in rpc_hybrid; a copy for testing is in
`gocompat/deleg3/`. The bank side is Go and uses greenpack
directly. The client core, `crusty` (Rust, `no_std` + `alloc`,
`forbid(unsafe_code)`, compiled to wasm32), needs a Rust implementation that:

- produces **the same bytes** as the Go encoder for the same values;
- under the strict profile, **accepts and rejects exactly the same inputs**
  as the Go decoder, with the same meaning.

Any difference between the two decoders is a security bug: a parser
differential.

**Reference implementation:** greenpack **v0.545.0** (commit `0f4a604`).
Its writer and lenient decoder are v0.544.0's, which this plan cites
below; v0.545.0 adds the strict profile (`greenpack -strict`,
`msgp/strict.go`). All compatibility tests pin this version, and the
version is bumped deliberately.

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

**Settled by test.** rpc_hybrid's `crusty/deleg3/lenient_go_test.go`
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
2. a key that is not a `str`, or not of the form `<Name>_zid<NN>_<clue>`:
   the key is parsed from the right; the clue is three of `[a-z0-9]`; NN is
   decimal with no sign and no leading zeros beyond the two-digit minimum;
   the name is non-empty ASCII `[A-Za-z0-9_]`. (A struct without zids
   uses `<Name>__<clue>` keys and accepts only its own.)
3. keys whose zids are not strictly increasing. This rejects two keys with
   the same zid (whatever their names or clues) and any order but the
   writer's;
4. a key with a known zid whose name or clue differs from the schema's;
5. `nil` anywhere;
6. a `[N]byte` field of the wrong length, or whose bytes run past the end;
7. an integer that does not fit the field's declared type, or any signed
   msgpack form;
8. a `str` value that is not valid UTF-8;
9. `ext`, except the exact form that rule 12 allows; `float`; a msgpack
   standard timestamp; or a `map` where a scalar is expected;
10. nesting deeper than 64 levels, or a declared length (map, array, string or binary) larger than the
    remaining input. The last check must happen before any allocation.
    Slices are also charged against an allocation budget (both modes): 64
    bytes of element storage per input byte, plus 1 MiB; a slice whose
    elements would exceed it fails with `TooLarge` before allocating. So
    memory use stays proportional to the input, and there is no limit on
    the input's size.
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
13. a field present with the value the writer omits: an integer 0, `false`,
    an empty string, `[]byte` or slice, Go's zero time. Fields the writer
    always writes (`[N]byte`, nested structs, durations) may hold zero.

With rules 3, 11, 12 and 13, a strict reader accepts exactly the writer's
bytes, except for whole fields left out (an older writer) or added (a
newer one). `compat/tests/vectors.rs` checks this on every vector.

Then the deleg3 layer applies:
- **`Critical`:** if any listed zid is greater than the highest zid the
  reader knows for that struct, reject with `version`. The generated code
  does this for any struct whose zid-0 field is `Critical []uint16`.
- **`Kind`:** it must equal the expected type code, or the error is
  `version`. This is the application's check (crusty's).

Unknown zids that are not listed in `Critical` are skipped. That is how the
schema evolves.

### 4.3 Borrowed decoding

**Not in v1.** Generated structs own their data (`Vec<u8>`, `String`). An
owned `Vec<u8>` holds exactly the input bytes, so `TBS` and `Body` fields
can still be verified and hashed as received; the cost is one copy.
`Reader::read_bin_borrowed` exists for hand-written code. Borrowed struct
forms can be added to the generator if profiling shows the copies matter.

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

### 4.5 Where Rust's lenient reader differs from Go's

The lenient reader matches Go on every vector in `lenient.txt`. It
differs, deliberately, in these cases only:

1. **Invalid UTF-8 in a string:** Go accepts it; Rust rejects it (`Utf8`),
   since a Rust `String` cannot hold it. Rust notes the string and keeps
   decoding, reporting `Utf8` only if the rest succeeds, so on every other
   input its verdict is Go's. The vectors mark these inputs `utf8`.
2. **Resource limits:** Rust rejects nesting deeper than 512 and slices
   past the allocation budget (rule 10). Go has neither limit; it may run
   out of memory instead.
3. **A slice key repeated, shorter then longer:** on the third occurrence
   Go reuses elements it hid when the slice shrank (`s[:n]` within
   capacity); Rust starts from zero values. Only inputs with duplicate
   keys reach this, and only struct elements with missing fields show it.

## 5. Code generation

**Decision: the generator is Rust, and needs no Go.** `greenpack-gen`
(binary `greenpack-rs`) parses the Go schema file itself: a lexer with Go's
semicolon rules, and a parser for package, imports, `type` and `const`
declarations (`var` and `func` are skipped). It applies greenpack's rules:
- keys `fmt.Sprintf("%s_zid%02d_%s")`, or `%s__%s` without zids;
- clues as in greenpack's `prim2clue` (`byte` is `byt`; named types and
  structs are `rct`);
- zids start at 0 with no gaps; either every field has one or none does;
- `msg:"name"` renames; `msg:"-"` and negative zids exclude a field;
  `struct{}` holds a zid. Excluded fields stay in Go's field table as
  placeholders, at the end (or in place without zids), because Go's
  missing-field arithmetic counts them;
- unexported fields are ignored;
- array lengths may be constant expressions (`iota`, `<<`, ...).

It refuses anything outside section 2 with an error naming the field: for
example `[]uint8` (greenpack writes it as an array of integers; `[]byte` is
binary), pointers, maps, signed integers, floats, embedded fields.

    greenpack-rs -file schema.go -o schema_gen.rs

**Generated Rust per struct:**
- a struct with owned fields, `Clone, Debug, PartialEq, Eq` and `Default`
  (derived, or written out when a field is `[u8; N]` with N > 32);
- an implementation of `greenpack::Msg`: `encode`, `decode_into`, and a
  `StructSchema` constant with the keys;
- `NUM_ZIDS`;
- exported unsigned constants (`KIND_CLIENT_HELLO`) and named types
  (`pub type Kind = u8;`).

**The runtime crate** (`greenpack/`):
- the writer: shortest forms, as Go's `Append*`;
- `Reader`, with both modes, and `StructDecoder`, the per-struct loop
  that mirrors Go's generated `UnmarshalMsg`;
- `decode_strict`, `decode_lenient`, `encode`;
- key parsing, `GoTime`, `GoDuration`, errors.

Its constraints, all met:
- `no_std` + `alloc`, `#![forbid(unsafe_code)]`;
- no panics on any input (fuzzed);
- bounded recursion;
- no dependencies. It is written from greenpack's Go source and the
  msgpack spec; no other msgpack implementation was used or consulted.

## 6. Changes needed in Go greenpack

The bank side is Go, so Go needs the strict profile too.

1. **Strict profile** (done in v0.545.0). `greenpack -strict` generates
   `UnmarshalMsgStrict` (and `UnmarshalMsgStrictState`, for nesting) per
   struct, beside the unchanged lenient `UnmarshalMsg`. The runtime is
   `msgp/strict.go`, a port of this crate's strict reader: same rules,
   same error kinds and offsets. Present-but-empty fields are tested with
   the writer's own emptiness test.
2. **The `Critical` check** (done in v0.545.0): the generated strict
   decoder checks a struct's `Critical []uint16` at zid 0 against its
   zid count.
3. ~~The Rust emitter~~: not needed; the generator is in Rust (section 5).
4. **Truncation fix** (done in v0.544.0). Keep `TestReadExactBytesTruncated`
   in `msgp/`.
5. Audit the other `Read*Bytes` functions in `msgp/read_bytes.go` for the
   same missing-length pattern. `crusty/deleg3/truncation_test.go` covers
   the schema's types end to end, but other users' types may use other
   readers.

## 7. Tests

`cargo test` runs everything without Go. The Go side only regenerates the
vectors.

**Vectors** (`test_vectors/greenpack/`, written by
`go run ./gocompat/genvectors`):
- `golden.txt`: Go's encoding of a zero, a fully populated and several
  random values of every type in `gocompat/types.go` (every supported
  field shape, named types, `struct{}`, `msg:"-"`, 101 fields for
  three-digit zids, no-zid structs, time extremes) and of every deleg3
  type.
- `lenient.txt`: about 11,600 mutations of those, each with Go's verdict
  and, if accepted, its trailing count and re-encoding. Byte mutations
  (bit flips, interesting bytes, truncations, deletions, insertions,
  splices), and structural ones (`genvectors/structmut.go`: parse the
  msgpack tree, then widen an integer or length, swap, repeat or delete
  a field, empty it, nil it, or add an unknown key), which make
  well-formed inputs that only the strict rules reject.
- `strict.txt`: Go's strict verdict on each input of `golden.txt` then
  `lenient.txt`, one line each: `ok =` (re-encodes to the input), `ok
  <hex>` (to that), or `err <kind> <offset>`.

**Tests** (`compat/tests/`):
- `vectors.rs`:
  - golden vectors decode (both modes) and re-encode identically;
  - the lenient reader gives Go's verdict, trailing count and
    re-encoding on every mutation;
  - strict acceptance implies Go's acceptance, no trailing bytes, and a
    canonical encoding (the input is the re-encoding minus or plus whole
    fields, at any depth), and the re-encoding is a fixed point;
  - the strict reader gives Go's strict verdict (`strict.txt`) on every
    input: the same value, or the same error kind at the same offset;
  - every prefix of every golden vector is rejected in both modes;
  - the type registry covers the vectors.
- `strict_rules.rs`: hand-built cases for each strict rule, with Go's
  lenient verdict where it differs.
- `budget.rs`: the allocation budget.
- `regenerate.rs`: the committed generated code is current.
- The `gocompat` Go tests pin time and duration bytes (`ext_test.go`).

**Rust → Go:** Rust builds its own values (runtime feature `random`;
generated with `greenpack-rs -random`) and writes
`test_vectors/greenpack/rust_golden.txt`, `rust_lenient.txt` and
`rust_strict.txt` (same formats: Rust's encodings, and Rust's lenient and
strict verdicts on its own byte and structural mutations,
`compat/src/structmut.rs`), via `cargo run -p greenpack-compat --example
rust_vectors`. `compat/tests/rust_vectors.rs` fails if they are stale, and
`gocompat/registry/reverse_test.go` (`go test ./gocompat/...`) checks that
Go decodes every Rust encoding and re-encodes the same bytes, gives Rust's
lenient verdict, trailing count and value on every mutation, and gives
Rust's strict verdict (value, or error kind and offset) on every input.
It also checks that `strict.txt` is current. This found
that Rust's lenient reader stopped at invalid UTF-8 where Go read on to a
later error (§4.5, item 1, now fixed).

**Fuzzing:** `fuzz/` (`cargo +nightly fuzz run decode`, seeded by
`fuzz/seed.sh`) decodes as any type in both modes and checks no panics,
strict ⇒ lenient with the same value, and fixed points.

**wasm:** the tests also pass on `wasm32-wasip1` under wasmtime (README).

**Still to do:**
- port each row of rpc_hybrid's `TestGoLenientDecoding` as a vector.

## 8. Milestones

1. **The runtime crate:** done.
2. **Go greenpack strict profile:** done in v0.545.0 (section 6).
3. **The generator:** done, in Rust (section 5).
4. **Vectors and differential tests:** done in both directions, for
   encoding and for lenient and strict decoding (section 7).
5. **Integration:**
   - crusty depends on this crate and generates `wire3` from the schema;
   - the old `wire.rs` (cryptobyte) is deleted. There is no back-compat
     (deleg2 is gone).

## 9. Decisions (formerly open questions)

1. **Signed forms in unsigned fields:** Go rejects them; settled by
   `TestGoLenientDecoding` (section 4.1). Rust's lenient mode rejects them
   too.
2. **`Critical` stays per struct.** A new field inside a nested struct is
   listed in that nested struct's own `Critical`, which every reader checks
   when decoding it. No path syntax is needed.
3. **Generated code is committed,** both Rust and Go. In this repository,
   `compat/tests/regenerate.rs` fails if the Rust is stale; crusty should
   do the same.
4. **User-registered extensions wait for a Go generator fix.** Section 3,
   item 12 has the details. Time and duration are in v1.
5. **Field names may contain underscores.** Keys are parsed from the right
   (the clue, then `zid` and digits), which is unambiguous, so no schema
   convention is needed.
6. **Strict mode requires the writer's field order** (rule 3) and rejects
   present-but-empty fields (rule 13). Both make the strict encoding
   canonical. DELEGATE3.md §1.1 should list them too.
7. **The lenient reader is always compiled,** not behind a feature: the
   mode is a runtime flag, so it costs no generated code.
