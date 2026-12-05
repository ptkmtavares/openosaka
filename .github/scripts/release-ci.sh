#!/usr/bin/env bash
# Require the latest main-branch CI run for the release commit to have succeeded.
set -euo pipefail

sha=${1:?usage: release-ci.sh COMMIT_SHA}
: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}"

if ! pages=$(gh api "repos/${GITHUB_REPOSITORY}/actions/workflows/ci.yml/runs" \
    --method GET --paginate --slurp -f "head_sha=$sha" -f event=push -f branch=main -F per_page=100); then
  echo "::error::Cannot query Linux CI for release commit $sha" >&2
  exit 1
fi

if ! latest=$(jq -c --arg sha "$sha" '
  if type != "array" or length == 0 then error("missing API pages")
  elif any(.[]; (.workflow_runs | type) != "array" or (.total_count | type) != "number") then
    error("invalid API response")
  # The API caps filtered results at 1,000, so a capped response may be incomplete.
  elif .[0].total_count >= 1000 then error("API result limit reached")
  else
    [.[].workflow_runs[]] as $runs |
    if any($runs[]; (.id | type) != "number" or (.run_number | type) != "number") then
      error("invalid run identity")
    elif ($runs | unique_by(.id) | length) != ($runs | length) then error("duplicate API runs")
    elif ($runs | unique_by(.run_number) | length) != ($runs | length) then error("duplicate run numbers")
    elif ($runs | unique_by(.id) | length) < .[0].total_count then error("incomplete API response")
    else
      [$runs[] | select(.head_sha == $sha and .event == "push" and .head_branch == "main")]
      | max_by(.run_number)
    end
  end
' <<<"$pages"); then
  echo "::error::Cannot interpret Linux CI results for release commit $sha" >&2
  exit 1
fi
if [[ "$latest" == null ]]; then
  echo "::error::No main-branch Linux CI run found for release commit $sha" >&2
  exit 1
fi
if ! jq -e '.status == "completed" and .conclusion == "success"' <<<"$latest" >/dev/null; then
  echo "::error::The latest main-branch Linux CI run for $sha has not succeeded" >&2
  exit 1
fi
echo "Linux CI succeeded for release commit $sha"
