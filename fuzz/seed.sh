#!/bin/sh
# Seeds fuzz/corpus/decode from the golden and lenient vectors: each
# input prefixed with its type's index in the registry.
set -e
cd "$(dirname "$0")/.."
mkdir -p fuzz/corpus/decode
cargo run -q -p greenpack-compat --example seed_corpus -- fuzz/corpus/decode
