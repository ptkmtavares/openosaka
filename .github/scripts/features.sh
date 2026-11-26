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
tests -p openosaka-app --no-default-features --test it compiled_out::
clippy -p openosaka-runtime --no-default-features
tests -p openosaka-runtime --no-default-features --lib
clippy -p openosaka-wallpaper --no-default-features
clippy -p openosaka-import --no-default-features

# openosaka-app: the default set minus one feature at a time (and what depends on it).
app=(-p openosaka-app --no-default-features --features)
clippy "${app[@]}" window,import,mods,wallpaper,debug,wizard                        # minus audio
clippy "${app[@]}" audio,import,mods,wallpaper,debug,wizard                         # minus window
clippy "${app[@]}" audio,window,wallpaper,debug                                     # minus import (and mods, wizard)
clippy "${app[@]}" audio,window,import,wallpaper,debug,wizard                       # minus mods
clippy "${app[@]}" audio,window,import,mods,debug,wizard                            # minus wallpaper
clippy "${app[@]}" audio,window,import,mods,wallpaper,wizard                        # minus debug
clippy "${app[@]}" audio,window,import,mods,wallpaper,debug                         # minus wizard
