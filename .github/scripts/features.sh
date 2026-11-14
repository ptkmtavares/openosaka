#!/usr/bin/env bash
# Every optional feature compiles off (AGENTS.md): Clippy on each feature set below, in one process tree so the
# dependencies are compiled once and reused, and the compiled-out tests where a set has them.
# Run from the workspace root; CI runs it in the `features` job of ci.yml, and it runs the same way locally.
set -euo pipefail

clippy() {
  echo "::group::clippy $*"
  cargo clippy "$@" --locked -- -D warnings
  echo "::endgroup::"
}

tests() {
  echo "::group::test $*"
  cargo test "$@" --locked
  echo "::endgroup::"
}

# Whole crates without their default features.
clippy -p openosaka-app --no-default-features
tests -p openosaka-app --no-default-features --test compiled_out
clippy -p openosaka-runtime --no-default-features
tests -p openosaka-runtime --no-default-features --lib
clippy -p openosaka-runtime --features audit
clippy -p openosaka-runtime --no-default-features --features audio,audit
clippy -p openosaka-scene --no-default-features
clippy -p openosaka-wallpaper --no-default-features
clippy -p openosaka-import --no-default-features

# openosaka-app: the default set minus one feature at a time (and what depends on it).
app=(-p openosaka-app --no-default-features --features)
clippy "${app[@]}" window,import,mods,reference,wallpaper,debug,report              # minus audio
clippy "${app[@]}" audio,import,mods,wallpaper,debug,report                         # minus window (and reference)
clippy "${app[@]}" audio,window,reference,wallpaper,debug,report                    # minus import (and mods)
clippy "${app[@]}" audio,window,import,reference,wallpaper,debug,report             # minus mods
clippy "${app[@]}" audio,window,import,mods,wallpaper,debug,report                  # minus reference
clippy "${app[@]}" audio,window,import,mods,reference,debug,report                  # minus wallpaper
clippy "${app[@]}" audio,window,import,mods,reference,wallpaper,report              # minus debug
# `debug` includes `report`: the set without `report` leaves `debug` out too.
clippy "${app[@]}" audio,window,import,mods,reference,wallpaper                     # minus report
