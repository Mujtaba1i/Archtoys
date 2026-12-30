#!/usr/bin/env bash
# Runs each fuzz test (fuzz/fuzz_targets/*.rs, built by ClusterFuzzLite into BUILD) and reports
# what it did (v1.3.3): each target's time, inputs tried, coverage, kept inputs and crashes, also
# when there are none. ClusterFuzzLite's own runner put that only in the log.
#
#   bash .github/scripts/fuzz-run.sh BUILD SECONDS CORPUS CRASHES [SARIF]
#
# SECONDS is shared by the targets. CORPUS/<target> keeps the inputs that found new code, for the
# next run. A crash's input goes to CRASHES (<target>-crash-...), its error to the report, and to
# SARIF for the Security tab when given. Fails on a crash or a target that didn't run.
set -u
build=$1 seconds=$2 corpus=$3 crashes=$4 sarif=${5:-}
summary=${GITHUB_STEP_SUMMARY:-/dev/stdout}
targets=($(ls fuzz/fuzz_targets/*.rs | xargs -n1 basename | sed 's/\.rs$//'))
[ ${#targets[@]} -gt 0 ] || { echo "no fuzz targets in fuzz/fuzz_targets" >&2; exit 1; }
each=$((seconds / ${#targets[@]}))
mkdir -p "$crashes"
rows=() errors=() failed=0 crashed=0 results=()

# 1234567 -> 1,234,567
commas() { local n=$1 out=""; while [ ${#n} -gt 3 ]; do out=",${n: -3}$out"; n=${n:0:${#n}-3}; done; echo "$n$out"; }
duration() { [ "$1" -ge 120 ] && echo "$(($1 / 60)) min" || echo "$1 s"; }

for t in "${targets[@]}"; do
  log=$(mktemp)
  mkdir -p "$corpus/$t"
  before=$(find "$corpus/$t" -type f | wc -l | tr -d ' ')
  if [ ! -x "$build/$t" ]; then
    rows+=("| $t | didn't run: not built | | | | |"); failed=1; continue
  fi
  echo "::group::$t ($(duration "$each"))"
  start=$(date +%s)
  # as ClusterFuzzLite runs them: 25 s at most per input, 2.5 GB of memory
  "$build/$t" -max_total_time="$each" -timeout=25 -rss_limit_mb=2560 -print_final_stats=1 \
    -artifact_prefix="$crashes/$t-" "$corpus/$t" > "$log" 2>&1
  code=$?
  ran=$(($(date +%s) - start))
  tail -n 40 "$log"; echo "::endgroup::"
  runs=$(sed -n 's/^stat::number_of_executed_units: *//p' "$log" | tail -1)
  # "#220010 DONE cov: 3456 ft: 9876 corp: 2583/91Kb ..." (the last such line), out of the
  # "Loaded 1 modules (5536 inline 8-bit counters)" edges
  cov=$(grep -aoE '^#[0-9]+.*cov: [0-9]+' "$log" | tail -1 | sed 's/.*cov: //')
  edges=$(grep -aoE 'Loaded 1 modules +\([0-9]+ inline 8-bit counters' "$log" | grep -oE '[0-9]+ inline' | grep -oE '[0-9]+')
  after=$(find "$corpus/$t" -type f | wc -l | tr -d ' ')
  found=$(find "$crashes" -name "$t-*" -type f | wc -l | tr -d ' ')
  coverage="—"
  [ -n "$cov" ] && [ -n "$edges" ] && coverage="$(commas "$cov") of $(commas "$edges") edges ($(awk -v c="$cov" -v e="$edges" 'BEGIN { printf "%.1f", 100 * c / e }')%)"
  if [ -z "$runs" ] && [ "$found" = 0 ]; then
    rows+=("| $t | didn't run (exit $code) | | | | |"); failed=1
    errors+=("$t" "$(tail -n 15 "$log")")
  else
    [ "$code" = 0 ] || [ "$found" -gt 0 ] || found=1   # stopped with an error, but saved no input
    rows+=("| $t | $(duration "$ran") | $(commas "${runs:-0}") | $coverage | $(commas "$after") (+$((after - before))) | $found |")
    if [ "$found" -gt 0 ]; then
      crashed=$((crashed + found))
      # the panic or sanitizer report, without libFuzzer's stack of its own frames
      error=$(grep -aE -A8 "panicked at|^==[0-9]+==ERROR|^SUMMARY:|ALARM: working on the last Unit|out-of-memory" "$log" | grep -av '^    #' | head -n 20)
      errors+=("$t" "${error:-$(tail -n 15 "$log")}")
      results+=("$t: $(echo "$error" | head -n 3 | tr '\n' ' ')")
    fi
  fi
  rm -f "$log"
done

{
  echo "## Fuzzing: ${#targets[@]} targets, $(duration "$seconds") in all"
  echo
  echo "| Target | Ran for | Inputs tried | Coverage | Inputs kept (new) | Crashes |"
  echo "|---|---|---|---|---|---|"
  printf '%s\n' "${rows[@]}"
  echo
  if [ "$crashed" = 0 ] && [ "$failed" = 0 ]; then
    echo "**0 crashes.** Every target ran."
  else
    if [ "$crashed" -gt 0 ]; then
      [ "$crashed" = 1 ] && what="**1 crash.** Its input is" || what="**$crashed crashes.** Their inputs are"
      echo "$what in this run's fuzz-crashes artifact: run the target on it to see it again (\`cargo fuzz run TARGET FILE\` in fuzz/)."
    fi
    [ "$failed" = 0 ] || { echo; echo "**A target didn't run.**"; }
    for ((i = 0; i < ${#errors[@]}; i += 2)); do
      echo; echo "### ${errors[i]}"; echo; echo '```'; echo "${errors[i + 1]}"; echo '```'
    done
  fi
} >> "$summary"

# the Security tab: one result per crashing target
if [ -n "$sarif" ] && [ ${#results[@]} -gt 0 ]; then
  python3 - "$sarif" "${results[@]}" <<'PY'
import json, sys
path, found = sys.argv[1], sys.argv[2:]
results = [{"ruleId": "fuzz-crash", "level": "error", "message": {"text": text},
            "locations": [{"physicalLocation": {"artifactLocation": {"uri": f"fuzz/fuzz_targets/{text.split(':')[0]}.rs"},
                                                "region": {"startLine": 1}}}]} for text in found]
json.dump({"version": "2.1.0", "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
           "runs": [{"tool": {"driver": {"name": "libFuzzer", "rules": [{"id": "fuzz-crash",
                     "shortDescription": {"text": "A fuzz test crashed"}}]}}, "results": results}]},
          open(path, "w"), indent=1)
PY
fi

[ "$crashed" = 0 ] && [ "$failed" = 0 ]
