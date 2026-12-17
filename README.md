# greenpack-rs

[greenpack](https://github.com/glycerine/greenpack) for Rust. greenpack is
msgpack2 in which every struct is a map whose keys carry the field name, a
stable field number (zid) and a type clue: `BankID_zid05_ary`. Fields can
be added over time without breaking old readers.

greenpack-rs stands alone: it needs no Go to build, generate code or run
its tests. It writes **the same bytes** as Go greenpack v0.545.0, and reads
in two modes:

- **strict**: the security profile. Exactly one encoding of each value is
  accepted, so a message cannot be re-encoded into a different byte string
  with the same meaning ([PLAN.md](PLAN.md) §4.2). Go has the same
  decoder: `greenpack -strict` generates `UnmarshalMsgStrict`.
- **lenient**: accepts what Go greenpack's decoders accept, with the values
  they produce (§4.1; the few deliberate differences are in §4.5).

## Layout

| Path | What |
|---|---|
| `greenpack/` | The runtime crate: `no_std` + `alloc`, `forbid(unsafe_code)`, no dependencies. |
| `greenpack-gen/` | The code generator, binary `greenpack-rs`: reads a Go schema file, writes Rust. |
| `compat/` | Generated test types and the compatibility tests. |
| `gocompat/` | The Go reference: the test schemas, and `genvectors`, which records what Go does. Optional. |
| `test_vectors/greenpack/` | The recorded vectors. |
| `fuzz/` | A `cargo fuzz` target. |

## Use

Write the schema as Go structs with `zid` tags, as for Go greenpack:

```go
package wire

import "time"

type Hello struct {
	Critical []uint16  `zid:"0"`
	Name     string    `zid:"1"`
	Nonce    [32]byte  `zid:"2"`
	Sent     time.Time `zid:"3"`
}
```

Generate Rust:

```sh
cargo install --path greenpack-gen
greenpack-rs -file wire.go -o src/wire_gen.rs
```

and use it:

```rust
use greenpack::{decode_strict, encode};

let h = Hello { name: "x".into(), ..Default::default() };
let bytes = encode(&h);
let back: Hello = decode_strict(&bytes)?;
```

Field types supported: `uint8`–`uint64`, `byte`, `bool`, `string`,
`[]byte`, `[N]byte`, `time.Time`, `time.Duration`, structs of the schema,
named types of these, slices and maps. `struct{}` keeps a retired
field's zid. Other field values (signed integers, floats, pointers) are refused
with an error naming the field.

A `Critical []uint16` field at zid 0 lists zids a reader must know. Under
the strict profile only, decoding fails with `ErrorKind::Version` if one is
beyond the struct's fields. Lenient decoding, like Go greenpack, reads
`Critical` as an ordinary field and does not enforce it.

## Maps and canonical encoding

Map fields are supported, including nested maps and maps in slices.
Keys may be strings, `byte`, or signed or unsigned integers of 8, 16,
32 or 64 bits. The ports treat `int` and `uint` as 64-bit keys.
Use explicit widths for portable schemas.

The generator uses `BTreeMap`. For example, `map[string]uint64` becomes
`BTreeMap<String, u64>`. The tree maintains sorted order as entries are
inserted, so `encode(&value)` already writes the canonical representation
required by strict mode without sorting or copying keys during encoding.

Strict mode requires a canonical representation at every nesting level.
String keys sort lexicographically by UTF-8 bytes and integer keys sort
numerically. Strict readers reject duplicate and out-of-order keys.
Lenient readers accept any order and keep the last value for a repeated
key. Empty map fields are omitted. Zero values inside maps are preserved.

For matching Go output, generate the Go codec with `greenpack -strict`.
Ordinary Go generation keeps native map iteration order and avoids sorting.

## Test

For five-language compatibility, check out greenpack, greenpack-rs,
greenpack-js, greenpack-java and greenpack-swift as siblings and run
`bash compat/all-languages.sh`. It uses the local Go runtime, checks
the recorded Go, Rust and JavaScript fixtures and compares a second
Go corpus generated in a temporary directory. This command requires Go,
Cargo, Node.js 18+, Java 17+, Swift 5.3+, make and gzip.

```sh
cargo test                       # everything, no Go needed
go test ./gocompat/...           # Go reads Rust's vectors (Rust -> Go)
```

Compatibility is tested both ways, for encoding and for both decoders.
Go → Rust: Go's encodings, and Go's lenient and strict verdicts on mutated
inputs, in `golden.txt`, `lenient.txt` and `strict.txt`. Rust → Go: Rust's
encodings of its own random values, and its verdicts on mutations of them,
in `rust_golden.txt`, `rust_lenient.txt` and `rust_strict.txt`. Regenerate the Rust ones
after changing the Rust (a test fails if they are stale):

```sh
cargo run -p greenpack-compat --example rust_vectors
```

Regenerate the Go vectors (needs Go; the code `greenpack -strict` v0.545.0
generated is committed in `gocompat/`):

```sh
go run ./gocompat/genvectors -out test_vectors/greenpack
```

Regenerate the compat crate's Rust after changing a schema (a test fails
if it is stale):

```sh
cargo run -p greenpack-gen -- -random -file gocompat/types.go -o compat/src/gocompat_gen.rs
cargo run -p greenpack-gen -- -random -file gocompat/deleg3/delegate3_schema.go -o compat/src/deleg3_gen.rs
```

Fuzz:

```sh
./fuzz/seed.sh && (cd fuzz && cargo +nightly fuzz run decode)
```

Under wasm (wasmtime):

```sh
R=$(pwd -P)
CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime run --dir=$R::$R" \
  cargo test -p greenpack -p greenpack-compat --target wasm32-wasip1 --tests
```

----------
Copyright (C) 2026 Jason E. Aten, Ph.D.

License: MIT (see the LICENSE file).
