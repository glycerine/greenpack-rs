#!/usr/bin/env bash
# Run from any directory with all five repositories checked out as siblings.
set -euo pipefail
cd "$(dirname "$0")/.."
export GREENPACK_RS="$PWD"
root=$(cd .. && pwd)
export GREENPACK="$root/greenpack"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Check every port against the same map schemas, bytes and verdicts.
bash "$GREENPACK/testdata/maps/check.sh"
cmp "$GREENPACK/testdata/maps/types.go" compat/maps/types.go
cmp "$GREENPACK/testdata/maps/vectors.txt" compat/maps/vectors.txt
cmp compat/maps/types.go "$root/greenpack-js/_schemas/mapcases/types.go"
cmp compat/maps/vectors.txt "$root/greenpack-js/test/maps.txt"
for port in java swift; do
    cmp compat/maps/types.go "$root/greenpack-$port/test/schemas/mapcases/types.go"
    cmp compat/maps/vectors.txt "$root/greenpack-$port/test/maps.txt"
done
go -C "$GREENPACK" run . -js -file testdata/maps/types.go -js-import ../src/index.js -o "$tmp/go.js"
cargo run --locked -q -p greenpack-gen -- -js -file compat/maps/types.go -import ../src/index.js -o "$tmp/rs.js"
cmp "$tmp/go.js" "$tmp/rs.js"
cmp "$tmp/go.js" "$root/greenpack-js/generated/mapcases_gen.js"

# Use the sibling Go runtime without editing this module or its sums.
cp go.mod go.sum "$tmp/"
go mod edit -modfile="$tmp/go.mod" -replace="github.com/glycerine/greenpack=$GREENPACK"
go test -count=1 -modfile="$tmp/go.mod" ./gocompat/...
go run -modfile="$tmp/go.mod" ./gocompat/genvectors -out "$tmp/reference"
for file in golden lenient strict; do
    cmp "$tmp/reference/$file.txt" "test_vectors/greenpack/$file.txt"
done
cargo test --locked
node "$root/greenpack-js/test/run.js"
for port in java swift; do
    (
        cd "$root/greenpack-$port"
        sh test/vectors.sh >"$tmp/rows"
        gzip -dc test/vectors.gz | cmp - "$tmp/rows"
        make test
    )
done

# Exercise a second deterministic Go corpus without replacing anyone's fixtures.
go run -modfile="$tmp/go.mod" ./gocompat/genvectors -out "$tmp/test_vectors/greenpack" \
    -seed 314159 -structural-seed 314159 -mutations 160 -structural 100
cp -R Cargo.toml Cargo.lock compat greenpack greenpack-gen "$tmp/"
(
    cd "$tmp"
    cargo test --locked --test vectors
)
(
    cd "$root/greenpack-js"
    node --input-type=module - "$tmp/test_vectors/greenpack" <<'JS'
import {readFileSync} from "node:fs";
import {checkGolden, checkLenient, checkStrict} from "./test/lib.js";
const [g, l, s] = ["golden", "lenient", "strict"].map(
  name => readFileSync(process.argv[2] + "/" + name + ".txt", "utf8"));
console.log(checkGolden(g), checkLenient(l), checkStrict(g, l, s));
JS
)
cd "$tmp/test_vectors/greenpack"
cat golden.txt lenient.txt | paste -d '|' - strict.txt >"$tmp/rows"
count=$(wc -l <strict.txt)
java -cp "$root/greenpack-java/build" Test "$count" <"$tmp/rows"
"$root/greenpack-swift/.build/tests/run" "$count" <"$tmp/rows"
