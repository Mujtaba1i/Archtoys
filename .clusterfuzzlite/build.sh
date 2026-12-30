#!/bin/bash -eu
# Builds the fuzz tests in fuzz/ for ClusterFuzzLite (v1.3.2), with the sanitizer it asks for
cd "$SRC/archtoys"
cargo fuzz build -O
# every target in fuzz_targets/ (v1.3.3: a list here missed new ones)
for target in $(ls fuzz/fuzz_targets/*.rs | xargs -n1 basename | sed 's/\.rs$//'); do
  cp "fuzz/target/x86_64-unknown-linux-gnu/release/$target" "$OUT/"
done
