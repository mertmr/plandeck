#!/usr/bin/env bash
# Checks that a PlanDeck release binary runs on this machine: it opens the sample project, saves it as
# Project XML, and opens that again with the same tasks, dates, links and people.
#
# Usage: packaging/smoke-test.sh <path to plandeck binary>
set -euo pipefail
bin="$1"
fixture="$(cd "$(dirname "$0")/.." && pwd)/tests/fixtures/sample.xml"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

"$bin" --dump "$fixture" > "$work/a.txt"
grep -q '^Project: Office Relocation' "$work/a.txt" || { echo "sample didn't open:"; cat "$work/a.txt"; exit 1; }
rows="$(grep -c ' uid=' "$work/a.txt")"
[[ "$rows" -eq 20 ]] || { echo "expected 20 rows (16 tasks, 4 summaries), got $rows"; exit 1; }

"$bin" --export-xml "$fixture" "$work/out.xml"
"$bin" --dump "$work/out.xml" > "$work/b.txt"
# The first line names the source file; everything after it has to match.
if ! diff <(tail -n +2 "$work/a.txt") <(tail -n +2 "$work/b.txt"); then
  echo "Project XML round trip changed the project"; exit 1
fi
echo "OK: $bin opened, saved and reopened the sample project ($rows rows)"
