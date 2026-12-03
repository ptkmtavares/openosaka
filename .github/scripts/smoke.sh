#!/usr/bin/env bash
# Smoke test of a built `openosaka` binary, with no imported content, no original game and no GPU or audio device.
# Usage: smoke.sh PATH_TO_OPENOSAKA [EXPECTED_VERSION]
# It proves the binary starts, answers `--version`, prints a completion script and that `doctor --json` reports the
# missing content as JSON (exit status 1) instead of crashing or asking questions.
set -euo pipefail

bin=${1:?usage: smoke.sh PATH_TO_OPENOSAKA [EXPECTED_VERSION]}
expected=${2:-}

# An empty profile: the run must not read or write the runner's real settings.
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME="$home" XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" APPDATA="$home/appdata" LOCALAPPDATA="$home/localappdata"

version=$("$bin" --version </dev/null)
echo "$version"
if [[ -n "$expected" && "$version" != *"$expected"* ]]; then
  echo "::error::--version does not mention $expected" >&2
  exit 1
fi

completions=$("$bin" completions bash </dev/null)
if [[ -z "$completions" ]]; then
  echo "::error::completions bash printed nothing" >&2
  exit 1
fi

# `doctor` exits with 1 when a check fails, which is the expected answer without content; any other status is a crash.
status=0
report=$("$bin" doctor --json --no-gpu </dev/null) || status=$?
if [[ "$status" -gt 1 ]]; then
  echo "::error::doctor --json exited with status $status" >&2
  exit 1
fi
echo "$report" | jq -e . >/dev/null
echo "doctor --json: status $status, valid JSON"
