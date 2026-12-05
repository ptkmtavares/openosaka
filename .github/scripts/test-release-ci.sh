#!/usr/bin/env bash
# Exercise the release gate without contacting GitHub.
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/release-ci.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export GITHUB_REPOSITORY=example/project
export TEST_SHA=0123456789abcdef0123456789abcdef01234567
export RESPONSE="$tmp/response.json"

cat >"$tmp/gh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
expected=(api "repos/${GITHUB_REPOSITORY}/actions/workflows/ci.yml/runs" --method GET --paginate --slurp
  -f "head_sha=$TEST_SHA" -f event=push -f branch=main -F per_page=100)
for argument in "${expected[@]}"; do
  [[ ${1-} == "$argument" ]] || exit 3
  shift
done
[[ $# == 0 ]] || exit 3
[[ ${GH_FAIL:-0} != 1 ]] || exit 1
cat "$RESPONSE"
EOF
chmod +x "$tmp/gh"
export PATH="$tmp:$PATH"

run() {
  jq -nc --arg sha "$1" --arg branch "$2" --arg event "$3" --arg status "$4" --arg conclusion "$5" --argjson number "$6" \
    '{id: $number, run_number: $number, head_sha: $sha, head_branch: $branch, event: $event,
      status: $status, conclusion: (if $conclusion == "null" then null else $conclusion end)}'
}
page() {
  jq -nc --argjson runs "$1" --argjson count "$2" '[{total_count: $count, workflow_runs: $runs}]'
}
check() {
  local name=$1 expected=$2 response=$3 status=0
  printf '%s\n' "$response" >"$RESPONSE"
  bash "$script" "$TEST_SHA" >"$tmp/out" 2>"$tmp/err" || status=$?
  if [[ ( $expected == pass && $status != 0 ) || ( $expected == fail && $status == 0 ) ]]; then
    echo "$name: expected $expected, got exit $status" >&2
    cat "$tmp/out" "$tmp/err" >&2
    exit 1
  fi
  if [[ $expected == fail ]] && ! grep -q '^::error::' "$tmp/err"; then
    echo "$name: failure did not report a GitHub Actions error" >&2
    cat "$tmp/err" >&2
    exit 1
  fi
}

success=$(run "$TEST_SHA" main push completed success 1)
failed=$(run "$TEST_SHA" main push completed failure 2)
pending=$(run "$TEST_SHA" main push in_progress null 3)
new_success=$(run "$TEST_SHA" main push completed success 4)
wrong_sha=$(run 1111111111111111111111111111111111111111 main push completed success 5)
wrong_branch=$(run "$TEST_SHA" other push completed success 6)
wrong_event=$(run "$TEST_SHA" main pull_request completed success 7)

check success pass "$(page "[$success]" 1)"
check newer_success pass "$(page "[$failed,$new_success]" 2)"
check latest_failure fail "$(page "[$success,$failed]" 2)"
check latest_pending fail "$(page "[$success,$pending]" 2)"
check missing fail "$(page '[]' 0)"
check wrong_sha fail "$(page "[$wrong_sha]" 1)"
check wrong_branch fail "$(page "[$wrong_branch]" 1)"
check wrong_event fail "$(page "[$wrong_event]" 1)"
check incomplete fail "$(page "[$success]" 2)"
check duplicate fail "$(page "[$success,$success]" 2)"
check malformed fail 'not-json'
check multiple_pages pass "$(jq -nc --argjson old "$failed" --argjson new "$new_success" \
  '[{total_count: 2, workflow_runs: [$old]}, {total_count: 2, workflow_runs: [$new]}]')"
check capped fail "$(jq -nc --argjson run "$success" \
  '[{total_count: 1000, workflow_runs: [range(0; 1000) as $i | $run + {id: ($i + 1), run_number: ($i + 1)}]}]')"
export GH_FAIL=1
check api_failure fail "$(page '[]' 0)"
unset GH_FAIL
printf 'release CI gate: 14 cases passed\n'
