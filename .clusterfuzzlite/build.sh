#!/bin/bash -eu
# Builds the fuzz tests in fuzz/ for ClusterFuzzLite (v1.3.2), with the sanitizer it asks for
cd "$SRC/archtoys"
cargo fuzz build -O
for target in hamr color search; do
  cp "fuzz/target/x86_64-unknown-linux-gnu/release/$target" "$OUT/"
done
