#!/usr/bin/env bash
# The startup budget (v1.2.1): starting this build may read and keep only a little more than the
# release before. v1.2.0 read and copied its whole 2.2 MB color index at every start and no check
# failed: timings vary too much to fail on. These two barely move (a few KB between runs): the
# bytes the app reads itself (rchar, cached or not) and the memory no other process shares, when
# the window shows. Both builds start on the same machine, so its fonts and libraries cancel out.
#
#   xvfb-run -a bash .github/scripts/startup-budget.sh NEW RELEASE_BEFORE
#
# A start that really needs more: raise READ_EXTRA_KB / OWN_EXTRA_KB in ci.yml, saying why.
set -uo pipefail
NEW=${1:?usage: startup-budget.sh NEW RELEASE_BEFORE}
OLD=${2:?usage: startup-budget.sh NEW RELEASE_BEFORE}
READ_EXTRA_KB=${READ_EXTRA_KB:-512}
OWN_EXTRA_KB=${OWN_EXTRA_KB:-1024}

measure() { # BIN HOME: prints read_kb own_kb of one start
  local pid i
  HOME=$2 XDG_CONFIG_HOME=$2/.config XDG_CACHE_HOME=$2/.cache XDG_DATA_HOME=$2/.local/share \
    env -u WAYLAND_DISPLAY "$1" >"$2/app.log" 2>&1 &
  pid=$!
  for i in $(seq 1 1000); do  # up to 10 s
    xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && break
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.01
  done
  if ! xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1; then
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
    echo "::error title=Startup budget::the window of $1 didn't show within 10 s:" >&2; cat "$2/app.log" >&2
    return 1
  fi
  awk '$1 == "rchar:" { printf "%d ", $2 / 1024 }' "/proc/$pid/io"
  awk '$1 == "Private_Clean:" || $1 == "Private_Dirty:" { s += $2 } END { print s + 0 }' "/proc/$pid/smaps_rollup"
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
  return 0  # wait gives the kill's status
}

# 3 starts each in one home folder, the builds taking turns: the first start makes the settings
# (and v1.2.0 its cache), the later ones are the everyday start. The middle value of the 3.
declare -A HOMES=([new]=$(mktemp -d) [old]=$(mktemp -d)) BIN=([new]=$NEW [old]=$OLD) READS OWNS
for n in 1 2 3; do
  for key in new old; do
    out=$(measure "${BIN[$key]}" "${HOMES[$key]}") || exit 1
    read -r r o <<<"$out"
    echo "${BIN[$key]}, start $n: read $r KB, own memory $o KB"
    READS[$key]+="$r " OWNS[$key]+="$o "
  done
done
mid() { tr ' ' '\n' <<<"$1" | grep . | sort -n | sed -n 2p; }

failed=0
check() { # name new old extra what-to-look-for
  local more=$(($2 - $3))
  if [ "$more" -gt "$4" ]; then
    echo "::error title=Startup budget::$1 at startup: $2 KB, $more KB more than the release before ($3 KB, $4 KB allowed). $5"
    failed=1
  else
    local by="$more KB more"
    [ "$more" -lt 0 ] && by="$((-more)) KB less"
    echo "$1 at startup: $2 KB, the release before $3 KB ($by, $4 KB more allowed): OK"
  fi
}
check "Read" "$(mid "${READS[new]}")" "$(mid "${READS[old]}")" "$READ_EXTRA_KB" \
  "Something now reads a file at every start: load it when first used."
check "Own memory" "$(mid "${OWNS[new]}")" "$(mid "${OWNS[old]}")" "$OWN_EXTRA_KB" \
  "Something now loads or copies data at every start: load it when first used, or read it where it is."
rm -rf "${HOMES[new]}" "${HOMES[old]}"
exit "$failed"
