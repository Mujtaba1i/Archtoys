#!/usr/bin/env bash
# Measures Archtoys: binary size, time until the window shows, CPU used to
# start (in nanoseconds), what it reads from disk, idle CPU and wakeups,
# memory and threads, a color pick (`--pick`: time until the picker shows,
# memory during and after), Text Extractor reading a fixed image and the font
# finder on it
# (`--extract-file`: time, memory). Both builds first start once untimed (a
# fresh machine's font cache and desktop services: before v0.7.3 the build
# measured first paid for them alone, and v0.7.2's cold start showed 81-107%
# slower while every later start matched), then take turns for the cold
# starts (the disk cache dropped before each where sudo works without a
# password, as in CI). Given two binaries, it compares them and warns when the
# new one is clearly worse, and when it uses more than 100 MB. It never fails:
# it reports.
#
#   bash .github/scripts/bench.sh               # ./target/release/archtoys vs /usr/bin/archtoys
#   bash .github/scripts/bench.sh NEW OLD       # any two binaries (OLD is optional)
#   RUNS=5 bash .github/scripts/bench.sh        # runs per binary (default 3)
#   SEARCH=1 bash .github/scripts/bench.sh      # also the search speed (archtoys --search-speed on the new build)
#   LEAK=50 bash .github/scripts/bench.sh       # the leak test: 50 picks, text captures and measures in one run (0: off)
#   FOURK=1 bash .github/scripts/bench.sh       # the Screen Ruler on a 3840 x 2160 virtual screen too (needs Xvfb)
#   SAVE=DIR bash .github/scripts/bench.sh NEW OLD    # also keeps every run's numbers in DIR
#   FROM=DIR1:DIR2 bash .github/scripts/bench.sh NEW OLD   # measures nothing: the runs saved by
#                                                  # SAVE on two machines, put together, outliers dropped
#
# v0.9.4: after a release, package-check.yml measures on two machines, one
# after the other (SAVE), and a last step puts both together (FROM): a busy
# machine in one run is evened out by the other. An outlier is a run whose time
# is far from the others of the same build (outside 1.5 times the middle half's
# spread, with 4 runs or more): it's dropped and listed under the table.
#
# package-check.yml runs it on Xvfb after the package tests, on the published
# binary of each release against the previous release's; there the table and
# the warnings go to the run's summary page.
# Needs xdotool. Quit Archtoys first: only one copy can run at a time.

set -u
NEW=${1:-./target/release/archtoys}
OLD=${2:-/usr/bin/archtoys}
NEW_LABEL=${NEW_LABEL:-this build}
OLD_LABEL=${OLD_LABEL:-installed}
RUNS=${RUNS:-3}
SEARCH=${SEARCH:-0}
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT

die() { echo "bench: $*" >&2; exit 1; }
[ -n "${FROM:-}" ] || [ -x "$NEW" ] || die "no binary at $NEW (run cargo build --release --locked)"
FROM=${FROM:-}
SAVE=${SAVE:-}
if [ -z "$FROM" ]; then  # measuring (putting saved runs together needs none of this)
  command -v xdotool >/dev/null || die "install xdotool first (sudo dnf install xdotool)"
  ps -C archtoys -o stat= | grep -qv '^Z' && die "Archtoys is running. Quit it (tray icon > Quit) first."
  [ -n "${DISPLAY:-}" ] || die "no X display (in CI, run it with xvfb-run)"
fi

now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
# CPU time in nanoseconds, all of the app's threads (/proc/PID/task/*/schedstat).
# Before v0.7.3 this was counted in 10 ms ticks, too coarse to compare starts of
# 30 ms. Threads that already ended aren't counted; both builds alike.
cpu_ns() { cat /proc/"$1"/task/*/schedstat 2>/dev/null | awk '{ s += $1 } END { printf "%d", s }'; }
# How often the app woke up: all threads' context switches.
switches() { cat /proc/"$1"/task/*/status 2>/dev/null | awk '/^(non)?voluntary_ctxt_switches:/ { s += $2 } END { print s + 0 }'; }
kb() { awk -v k="$2" '$1 == k":" {print $2}' "/proc/$1/$3" 2>/dev/null; }

# One run. Prints: window_ms startup_cpu_ms idle_cpu(tenths of %) rss_kb pss_kb
# threads own_kb disk_read_kb peak_kb wakeups_per_s
# (-1 for what couldn't be measured; all -1 when the app quit or crashed). The
# app's own output goes to $OUT/app.log, so a failure can say why.
# mode x11: the window opens through X11 (XWayland on a Wayland desktop) so it
# can be timed; mode wayland: the normal way, untimed (Wayland hides windows
# from other apps).
FAILED_RUN="-1 -1 -1 -1 -1 -1 -1 -1 -1 -1"
run_once() {
  local bin=$1 mode=$2 pid t0 window=-1 i c_start c0 c1 w0 w1 read
  t0=$(now_ms)
  if [ "$mode" = x11 ]; then env -u WAYLAND_DISPLAY "$bin" >"$OUT/app.log" 2>&1 &
  else "$bin" >"$OUT/app.log" 2>&1 &
  fi
  pid=$!
  if [ "$mode" = x11 ]; then
    for i in $(seq 1 500); do  # up to 5 s
      xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && { window=$(( $(now_ms) - t0 )); break; }
      kill -0 "$pid" 2>/dev/null || break  # it quit: no need to wait 5 s
      sleep 0.01
    done
  else
    sleep 1.5
  fi
  if ! kill -0 "$pid" 2>/dev/null; then  # it quit or crashed
    wait "$pid" 2>/dev/null
    echo "$FAILED_RUN"; return
  fi
  c_start=$(cpu_ns "$pid")
  read=$(awk '$1 == "read_bytes:" { print int($2 / 1024) }' "/proc/$pid/io" 2>/dev/null)
  sleep 2; c0=$(cpu_ns "$pid"); w0=$(switches "$pid"); sleep 5; c1=$(cpu_ns "$pid"); w1=$(switches "$pid")
  local rss pss threads own peak
  rss=$(kb "$pid" VmRSS status) pss=$(kb "$pid" Pss smaps_rollup) threads=$(kb "$pid" Threads status) peak=$(kb "$pid" VmHWM status)
  # own: memory no other process shares (the app's heap, not the libraries)
  own=$(awk '$1 == "Private_Clean:" || $1 == "Private_Dirty:" {s += $2} END {print s + 0}' "/proc/$pid/smaps_rollup" 2>/dev/null)
  echo "$window $(( c_start / 1000000 )) $(( (c1 - c0) / 5000000 )) ${rss:--1} ${pss:--1} ${threads:--1} ${own:--1} ${read:--1} ${peak:--1} $(( (w1 - w0) / 5 ))"
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
}

# A fresh machine's first app start builds the font cache (and loads every
# shared library from disk), and the first app to start also starts desktop
# services (the portal, D-Bus activation) that stay up for the next: all paid
# here, untimed, by both builds, before anything is measured. (v0.7.2 showed
# its cold start 81% and then 107% slower than v0.7.1 while every later start
# matched: the build measured first paid these alone.)
warm_system() {
  fc-list >/dev/null 2>&1
  local bin lib
  for bin in "$NEW" "$OLD"; do
    [ -x "$bin" ] || continue
    for lib in $(ldd "$bin" 2>/dev/null | awk '/=> \// {print $3}'); do cat "$lib" >/dev/null 2>&1; done
    run_once "$bin" x11 >/dev/null
  done
}
# Each cold start: drop the disk cache first (needs sudo without a password,
# as on CI runners). Elsewhere the libraries stay warm for both builds.
drop_disk_cache() {
  sync
  if sudo -n sh -c 'echo 3 > /proc/sys/vm/drop_caches' 2>/dev/null; then
    echo "   (disk cache dropped: this start is cold)" >&2
  fi
}

median() { sort -n | awk '{ v[NR] = $1 } END { print NR ? v[int((NR + 1) / 2)] : -1 }'; }
# the average, leaving out what couldn't be measured (-1 if nothing could)
average() { awk '$1 >= 0 { s += $1; n++ } END { print n ? int(s / n + 0.5) : -1 }'; }

# cold KEYS...: COLD cold starts of each build, taking turns (new, old, then
# old, new, ...) so neither is always first; the median of each build's cold
# starts goes to KEY.window_first, KEY.startup_first and KEY.read_first.
COLD=${COLD:-3}
cold() {
  local round key keys=("$@") order
  for round in $(seq 1 "$COLD"); do
    if [ $((round % 2)) = 1 ]; then order=("${keys[@]}"); else order=(); for key in "${keys[@]}"; do order=("$key" "${order[@]}"); done; fi
    for key in "${order[@]}"; do
      echo "   $key, cold start $round of $COLD (about 10 s)" >&2
      drop_disk_cache
      run_once "${BIN[$key]}" x11 >> "$OUT/$key.cold"
      cp "$OUT/app.log" "$OUT/$key.log"
    done
  done
}

# in_turns ROUND KEYS...: the keys in this round's order (new, old, then old,
# new, ...). Every phase takes turns like this: before v0.7.4 the warm runs, the
# picks and the text reads ran all of one build, then all of the other, and the
# build measured first always looked 20-30% slower to start (swapping which
# binary was "new" moved the slowdown with it).
in_turns() {
  local round=$1 key out=(); shift
  if [ $((round % 2)) = 1 ]; then echo "$@"; else for key in "$@"; do out=("$key" "${out[@]}"); done; echo "${out[@]}"; fi
}

# measure MODE KEYS...: RUNS warm runs of each build, taking turns
measure() {
  local mode=$1 r key; shift
  for key in "$@"; do : > "$OUT/$key.runs"; done
  for r in $(seq 1 "$RUNS"); do
    for key in $(in_turns "$r" "$@"); do
      echo "   $key, run $r of $RUNS ($mode, about 10 s)" >&2
      run_once "${BIN[$key]}" "$mode" >> "$OUT/$key.runs"
      cp "$OUT/app.log" "$OUT/$key.log"
    done
  done
  for key in "$@"; do du -k "${BIN[$key]}" | cut -f1 > "$OUT/$key.size"; done
}

# pick KEYS...: `archtoys --pick` with no copy running starts in the tray and
# picks: the time until the picker shows (X11: its overlay window), the peak
# memory, and the memory 1.5 s after Esc closed it. PICKS runs each, taking
# turns, medians.
PICKS=${PICKS:-3}
pick() {
  local r key bin pid t0 shown i
  for key in "$@"; do : > "$OUT/$key.picks"; done
  for r in $(seq 1 "$PICKS"); do
    for key in $(in_turns "$r" "$@"); do
      bin=${BIN[$key]}
      echo "   $key, pick $r of $PICKS" >&2
      t0=$(now_ms); shown=-1
      env -u WAYLAND_DISPLAY "$bin" --pick >"$OUT/app.log" 2>&1 & pid=$!
      for i in $(seq 1 500); do
        xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 && { shown=$(( $(now_ms) - t0 )); break; }
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.01
      done
      sleep 0.5; xdotool key Escape; sleep 1.5
      echo "$shown $(kb "$pid" VmHWM status || echo -1) $(kb "$pid" VmRSS status || echo -1)" >> "$OUT/$key.picks"
      kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
    done
  done
}

# text KEYS...: Text Extractor reading a fixed image (`--extract-file`, the
# same engine as a capture): the time and the peak memory of the app itself
# (Tesseract runs as its own program), 3 reads each, taking turns. Needs
# Tesseract and GNU time; "—" without.
TEXT_IMAGE=${TEXT_IMAGE:-$(dirname "$0")/bench-text.png}
text() {
  local r key bin t0 ms out
  if ! command -v tesseract >/dev/null || [ ! -x /usr/bin/time ] || [ ! -f "$TEXT_IMAGE" ]; then
    return
  fi
  for key in "$@"; do
    # a build without Text Extractor (before v0.7.0) would just start the app: "—"
    grep -aq -- '--extract-file' "${BIN[$key]}" || continue
    : > "$OUT/$key.texts"
    "${BIN[$key]}" --extract-file "$TEXT_IMAGE" >/dev/null 2>&1  # untimed: the first read sets up the language data
  done
  for r in 1 2 3; do
    for key in $(in_turns "$r" "$@"); do
      [ -f "$OUT/$key.texts" ] || continue
      bin=${BIN[$key]}
      t0=$(now_ms)
      /usr/bin/time -f "%M" -o "$OUT/time" "$bin" --extract-file "$TEXT_IMAGE" >/dev/null 2>&1
      ms=$(( $(now_ms) - t0 ))
      out=$(tail -1 "$OUT/time" 2>/dev/null)
      echo "$ms ${out:--1}" >> "$OUT/$key.texts"
    done
  done
}
# font KEYS...: the font finder on the same image (`--find-font`, the fonts on
# this computer only, so no download is timed): time and peak memory, 3 runs
# each, taking turns. A build without the font finder (before v0.7.5) shows
# "—" (without the flag it would just start the app).
font() {
  local r key bin t0 ms out
  for key in "$@"; do
    if ! command -v tesseract >/dev/null || [ ! -x /usr/bin/time ] || [ ! -f "$TEXT_IMAGE" ] || ! grep -aq -- '--find-font' "${BIN[$key]}"; then
      continue
    fi
    : > "$OUT/$key.fonts"
    ARCHTOYS_FONTS_OFFLINE=1 "${BIN[$key]}" --find-font "$TEXT_IMAGE" >/dev/null 2>&1  # untimed: the font cache warms up
  done
  for r in 1 2 3; do
    for key in $(in_turns "$r" "$@"); do
      [ -f "$OUT/$key.fonts" ] || continue
      bin=${BIN[$key]}
      t0=$(now_ms)
      ARCHTOYS_FONTS_OFFLINE=1 /usr/bin/time -f "%M" -o "$OUT/time" "$bin" --find-font "$TEXT_IMAGE" >/dev/null 2>&1
      ms=$(( $(now_ms) - t0 ))
      out=$(tail -1 "$OUT/time" 2>/dev/null)
      echo "$ms ${out:--1}" >> "$OUT/$key.fonts"
    done
  done
}

# every run's numbers, kept (SAVE) or put together from two machines (FROM)
RAW=(cold runs picks texts fonts size leak fourks rulers)
# drop_outliers FILE LABEL: the runs (lines) whose time (the first number) is
# outside 1.5 times the middle half's spread are taken out and listed
drop_outliers() {
  local file=$1 label=$2
  [ -f "$file" ] || return 0
  awk -v label="$label" '
    { line[NR] = $0; v[NR] = $1 }
    END {
      n = 0; for (i = 1; i <= NR; i++) if (v[i] >= 0) s[++n] = v[i]
      for (i = 1; i <= n; i++) for (j = i + 1; j <= n; j++) if (s[j] < s[i]) { t = s[i]; s[i] = s[j]; s[j] = t }
      lo = -1; hi = -1
      if (n >= 4) { q1 = s[int((n + 3) / 4)]; q3 = s[int((3 * n + 1) / 4)]; lo = q1 - 1.5 * (q3 - q1); hi = q3 + 1.5 * (q3 - q1) }
      for (i = 1; i <= NR; i++) {
        if (n >= 4 && v[i] >= 0 && (v[i] < lo || v[i] > hi)) print label ": " v[i] " ms" > "/dev/stderr"
        else print line[i]
      }
    }' "$file" > "$file.kept" 2>> "$OUT/outliers"
  mv "$file.kept" "$file"
}

# the numbers each row shows: medians of the runs, except the warm start (window, startup): the average
summarize() {
  local key col names=(window startup idle rss pss threads own read peak wakeups)
  for key in "$@"; do
    if [ -f "$OUT/$key.cold" ]; then
      awk '{ print $1 }' "$OUT/$key.cold" | median > "$OUT/$key.window_first"
      awk '{ print $2 }' "$OUT/$key.cold" | median > "$OUT/$key.startup_first"
      awk '{ print $8 }' "$OUT/$key.cold" | median > "$OUT/$key.read_first"
    fi
    if [ -f "$OUT/$key.runs" ]; then
      for col in $(seq 1 10); do
        awk -v c=$col '{ print $c }' "$OUT/$key.runs" | median > "$OUT/$key.${names[col - 1]}"
      done
      for col in 1 2; do
        awk -v c=$col '{ print $c }' "$OUT/$key.runs" | average > "$OUT/$key.${names[col - 1]}"
      done
    fi
    if [ -f "$OUT/$key.picks" ]; then
      awk '{ print ($1 == "" ? -1 : $1) }' "$OUT/$key.picks" | median > "$OUT/$key.pick"
      awk '{ print ($2 == "" ? -1 : $2) }' "$OUT/$key.picks" | median > "$OUT/$key.pick_peak"
      awk '{ print ($3 == "" ? -1 : $3) }' "$OUT/$key.picks" | median > "$OUT/$key.pick_after"
    fi
    if [ -s "$OUT/$key.leak" ]; then
      # the growth after the picks, then after the captures and the measures as well (KB)
      awk '{ print ($2 >= 0 && $1 >= 0) ? $2 - $1 : -1 }' "$OUT/$key.leak" | median > "$OUT/$key.leak_pick"
      awk '{ print ($3 >= 0 && $1 >= 0) ? $3 - $1 : -1 }' "$OUT/$key.leak" | median > "$OUT/$key.leak_text"
      awk '{ print ($4 >= 0 && $1 >= 0) ? $4 - $1 : -1 }' "$OUT/$key.leak" | median > "$OUT/$key.leak_all"
    else
      for m in leak_pick leak_text leak_all; do echo -1 > "$OUT/$key.$m"; done
    fi
    if [ -s "$OUT/$key.fourks" ]; then
      awk '{ print $1 }' "$OUT/$key.fourks" | median > "$OUT/$key.fourk"
      awk '{ print $2 }' "$OUT/$key.fourks" | median > "$OUT/$key.fourk_peak"
      awk '{ print $3 }' "$OUT/$key.fourks" | median > "$OUT/$key.fourk_after"
    else
      for m in fourk fourk_peak fourk_after; do echo -1 > "$OUT/$key.$m"; done
    fi
    # in microseconds (it takes a few: only the row and column through the point are read)
    if [ -s "$OUT/$key.rulers" ]; then median < "$OUT/$key.rulers" > "$OUT/$key.ruler"; else echo -1 > "$OUT/$key.ruler"; fi
    for t in text font; do
      if [ -s "$OUT/$key.${t}s" ]; then
        awk '{ print $1 }' "$OUT/$key.${t}s" | median > "$OUT/$key.$t"
        awk '{ print $2 }' "$OUT/$key.${t}s" | median > "$OUT/$key.${t}_peak"
      else
        echo -1 > "$OUT/$key.$t"; echo -1 > "$OUT/$key.${t}_peak"
      fi
    done
  done
}
# leak KEYS...: one run of each build, then LEAK picks, LEAK text captures
# and LEAK measures in a row, each closed with Esc (v1.0.0). The memory at the
# start and after each kind: a buffer that's never freed grows with each one,
# which a single pick can't show. Text Extractor is switched on in a profile
# of its own (HOME), so the capture opens instead of its Turn on card.
LEAK=${LEAK:-0}
# at_least BIN VERSION: the build is that version or newer (archtoys --version,
# since v0.7.2; an older build gets 5 s, then counts as old). Short options
# like --measure can't be looked for in the file: the compiler turns them into
# plain numbers.
at_least() {
  local v
  v=$(timeout 5 "$1" --version 2>/dev/null | awk '{ print $2 }')
  [ -n "$v" ] && [ "$(printf '%s\n%s\n' "$2" "$v" | sort -V | head -1)" = "$2" ]
}
leak_one() {  # BIN FLAG: starts FLAG on the running copy, waits for the frozen screen, Esc
  local i
  "$1" "$2" >/dev/null 2>&1
  for i in $(seq 1 300); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 && break; sleep 0.01; done
  sleep 0.3; xdotool key Escape
  for i in $(seq 1 300); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 || break; sleep 0.01; done
  sleep 0.2
}
leak() {
  local key bin pid i n flag line home
  for key in "$@"; do
    bin=${BIN[$key]}
    home="$OUT/leak-home-$key"
    mkdir -p "$home/.config/archtoys-color-picker"
    echo '{"text_enabled": true, "last_page": 1}' > "$home/.config/archtoys-color-picker/config.json"
    echo "   $key, leak test: $LEAK picks, text captures and measures (a few minutes)" >&2
    env -u WAYLAND_DISPLAY HOME="$home" "$bin" >"$OUT/app.log" 2>&1 & pid=$!
    for i in $(seq 1 500); do xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && break; sleep 0.01; done
    sleep 3
    line="$(kb "$pid" VmRSS status || echo -1)"
    for flag in --pick --extract --measure; do
      if at_least "$bin" 0.7.4 && kill -0 "$pid" 2>/dev/null; then
        for n in $(seq 1 "$LEAK"); do HOME="$home" leak_one "$bin" "$flag"; done
        sleep 2
        line="$line $(kb "$pid" VmRSS status || echo -1)"
      else
        line="$line -1"
      fi
    done
    # the count last, for the table: the step that puts the runs together has no LEAK (v1.0.1: it said "after 0 picks")
    echo "$line $LEAK" >> "$OUT/$key.leak"
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
  done
}

# fourk KEYS...: the Screen Ruler on a 3840 x 2160 virtual screen (v1.0.0):
# its frozen screen holds 4 times the pixels of 1920 x 1080 (about 33 MB), so
# time or memory that grows with the screen shows. PICKS runs each, taking
# turns: the time until it shows, the peak memory and the memory after Esc.
FOURK=${FOURK:-0}
fourk() {
  local r key bin pid t0 shown i xvfb display=:97
  Xvfb "$display" -screen 0 3840x2160x24 -nolisten tcp >/dev/null 2>&1 & xvfb=$!
  sleep 2
  for key in "$@"; do : > "$OUT/$key.fourks"; done
  for r in $(seq 1 "$PICKS"); do
    for key in $(in_turns "$r" "$@"); do
      bin=${BIN[$key]}
      at_least "$bin" 0.7.4 || continue  # the Screen Ruler
      echo "   $key, 4K measure $r of $PICKS" >&2
      t0=$(now_ms); shown=-1
      env -u WAYLAND_DISPLAY DISPLAY="$display" "$bin" --measure >"$OUT/app.log" 2>&1 & pid=$!
      for i in $(seq 1 1000); do
        DISPLAY="$display" xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 && { shown=$(( $(now_ms) - t0 )); break; }
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.01
      done
      sleep 0.5; DISPLAY="$display" xdotool key Escape; sleep 1.5
      echo "$shown $(kb "$pid" VmHWM status || echo -1) $(kb "$pid" VmRSS status || echo -1)" >> "$OUT/$key.fourks"
      kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
    done
  done
  kill "$xvfb" 2>/dev/null
}

# ruler_speed KEYS...: archtoys --ruler-speed, finding the edges on a 4K
# screen (built into the app since v1.0.0; "—" before)
ruler_speed() {
  local key
  for key in "$@"; do
    # tried (a build without it would open its window: 5 s, then it's stopped)
    env -u WAYLAND_DISPLAY timeout 5 "${BIN[$key]}" --ruler-speed 2>/dev/null | awk '/^worst:/ { printf "%d\n", $2 * 1000 }' >> "$OUT/$key.rulers"
  done
}
get() { cat "$OUT/$1.$2"; }

declare -A BIN=([new]="$NEW" [old]="$OLD" [new-wl]="$NEW" [old-wl]="$OLD")
if [ -n "$FROM" ]; then
  IFS=: read -r -a DIRS <<< "$FROM"
  for d in "${DIRS[@]}"; do [ -d "$d" ] || die "no saved runs in $d"; done
  HAVE_OLD=0; [ -f "${DIRS[0]}/old.runs" ] && HAVE_OLD=1
  KEYS=(new); [ "$HAVE_OLD" = 1 ] && KEYS=(new old)
  : > "$OUT/outliers"
  for key in "${KEYS[@]}" new-wl old-wl; do
    for f in "${RAW[@]}"; do
      [ "$f" = size ] && { [ -f "${DIRS[0]}/$key.size" ] && cp "${DIRS[0]}/$key.size" "$OUT/$key.size"; continue; }
      for d in "${DIRS[@]}"; do [ -f "$d/$key.$f" ] && cat "$d/$key.$f" >> "$OUT/$key.$f"; done
    done
    label=$NEW_LABEL; case $key in old*) label=$OLD_LABEL ;; esac
    drop_outliers "$OUT/$key.cold" "$label, cold start"
    drop_outliers "$OUT/$key.runs" "$label, warm start"
    drop_outliers "$OUT/$key.picks" "$label, pick"
  done
  COLD="$(cat "$OUT/new.cold" 2>/dev/null | wc -l | tr -d ' ')"
  RUNS="$(cat "$OUT/new.runs" 2>/dev/null | wc -l | tr -d ' ')"
  [ -f "$OUT/new-wl.runs" ] || unset WAYLAND_DISPLAY
  [ -f "$OUT/new-wl.runs" ] && export WAYLAND_DISPLAY=saved
else
  HAVE_OLD=0
  if [ -x "$OLD" ] && [ "$(readlink -f "$OLD")" != "$(readlink -f "$NEW")" ]; then HAVE_OLD=1; fi
  KEYS=(new); [ "$HAVE_OLD" = 1 ] && KEYS=(new old)
  warm_system
  cold "${KEYS[@]}"
  measure x11 "${KEYS[@]}"
  pick "${KEYS[@]}"
  text "${KEYS[@]}"
  font "${KEYS[@]}"
  ruler_speed "${KEYS[@]}"
  [ "$LEAK" -gt 0 ] && leak "${KEYS[@]}"
  [ "$FOURK" = 1 ] && fourk "${KEYS[@]}"
  if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    if [ "$HAVE_OLD" = 1 ]; then measure wayland new-wl old-wl; else measure wayland new-wl; fi
  fi
  if [ -n "$SAVE" ]; then
    mkdir -p "$SAVE"
    for key in "${KEYS[@]}" new-wl old-wl; do
      for f in "${RAW[@]}"; do [ -f "$OUT/$key.$f" ] && cp "$OUT/$key.$f" "$SAVE/"; done
    done
  fi
fi
summarize "${KEYS[@]}"
[ -f "$OUT/new-wl.runs" ] && summarize new-wl
[ -f "$OUT/old-wl.runs" ] && summarize old-wl

mb() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else printf "%.1f MB", v / 1024 }'; }
ms() { [ "$1" -lt 0 ] && echo "—" || echo "$1 ms"; }
cpu() { [ "$1" -lt 0 ] && echo "—" || echo "$1 ms"; }
us() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else printf "%d µs", v }'; }
grow() { awk -v v="$1" 'BEGIN { if (v == -1) print "—"; else printf "%+.1f MB", v / 1024 }'; }
pct() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else printf "%.1f %%", v / 10 }'; }
num() { [ "$1" -lt 0 ] && echo "—" || echo "$1"; }
change() { awk -v n="$1" -v o="$2" 'BEGIN { if (o <= 0 || n < 0) print "—"; else printf "%+.0f%%", (n - o) * 100 / o }'; }

WARNINGS=()
# warn NAME NEW OLD PERCENT MINIMUM: when NEW is above OLD by more than PERCENT
# and by more than MINIMUM (so small noisy numbers don't warn)
warn_if_worse() {
  awk -v n="$2" -v o="$3" -v p="$4" -v m="$5" 'BEGIN { exit !(o >= 0 && n > o * (1 + p / 100) && n - o > m) }' \
    && WARNINGS+=("$1 went from $6 to $7 ($(change "$2" "$3"))")
}

row() { # name formatter metric [key-suffix]
  local s=${4:-} n o
  n=$(get "new$s" "$3")
  if [ "$HAVE_OLD" = 1 ]; then o=$(get "old$s" "$3"); echo "| $1 | $($2 "$n") | $($2 "$o") | $(change "$n" "$o") |"
  else echo "| $1 | $($2 "$n") |"
  fi
}

{
  if [ "$HAVE_OLD" = 1 ]; then
    echo "| $COLD cold starts, $RUNS warm runs | $NEW_LABEL | $OLD_LABEL | change |"; echo "|---|---|---|---|"
  else
    echo "| $COLD cold starts, $RUNS warm runs | $NEW_LABEL |"; echo "|---|---|"
  fi
  row "Binary size" mb size
  row "Window shown after: cold start (median)" ms window_first
  row "Window shown after: warm start (average)" ms window
  row "CPU used to start: cold start (median)" cpu startup_first
  row "CPU used to start: warm start (average)" cpu startup
  row "Read from disk to start: cold start (median)" mb read_first
  row "Idle CPU (5 s)" pct idle
  row "Idle wakeups per second" num wakeups
  row "Memory (RSS)" mb rss
  row "Memory (PSS: shared libraries split between the apps using them)" mb pss
  row "Memory (own: used by nothing else)" mb own
  row "Peak memory while starting" mb peak
  row "Threads" num threads
  row "Pick: picker shown after (archtoys --pick)" ms pick
  row "Pick: peak memory" mb pick_peak
  row "Pick: memory after closing the picker" mb pick_after
  row "Text Extractor: reading a test image" ms text
  row "Text Extractor: peak memory (the app, not Tesseract)" mb text_peak
  row "Font finder: reading and finding the font of a test image (fonts on the computer)" ms font
  row "Font finder: peak memory" mb font_peak
  row "Screen Ruler: finding the edges on a 4K screen (slowest point)" us ruler
  if [ "$LEAK" -gt 0 ] || [ -s "$OUT/new.leak" ]; then
    row "Leak test: memory growth after $(awk 'NF > 4 { print $5; exit }' "$OUT/new.leak" 2>/dev/null | grep . || echo "$LEAK") picks" grow leak_pick
    row "Leak test: and after as many text captures" grow leak_text
    row "Leak test: and after as many measures (all three)" grow leak_all
  fi
  if [ "$FOURK" = 1 ] || [ -s "$OUT/new.fourks" ]; then
    row "4K screen: Screen Ruler shown after (archtoys --measure)" ms fourk
    row "4K screen: Screen Ruler peak memory" mb fourk_peak
    row "4K screen: memory after closing it" mb fourk_after
  fi
  if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    row "Wayland: idle CPU" pct idle -wl
    row "Wayland: memory (RSS)" mb rss -wl
  fi
} > "$OUT/table.md"

# A build whose window never showed: say what it printed (missing library, no
# font, crash), here and in the summary.
FAILED=()
for key in new old; do
  [ -f "$OUT/$key.window" ] && [ "$(get "$key" window_first)" -lt 0 ] && [ "$(get "$key" window)" -lt 0 ] || continue
  label=$NEW_LABEL; [ "$key" = old ] && label=$OLD_LABEL
  if [ "$(get "$key" rss)" -lt 0 ]; then
    WARNINGS+=("$label quit at startup instead of opening its window")
  else
    WARNINGS+=("the window of $label didn't show within 5 s")
  fi
  FAILED+=("$key")
done
if [ "$HAVE_OLD" = 1 ]; then
  n_size=$(get new size) o_size=$(get old size)
  warn_if_worse "Binary size" "$n_size" "$o_size" 5 256 "$(mb "$o_size")" "$(mb "$n_size")"
  warn_if_worse "Window shown after" "$(get new window)" "$(get old window)" 30 40 "$(get old window) ms" "$(get new window) ms"
  warn_if_worse "CPU used to start" "$(get new startup)" "$(get old startup)" 30 40 "$(get old startup) ms" "$(get new startup) ms"
  warn_if_worse "Idle CPU" "$(get new idle)" "$(get old idle)" 0 10 "$(pct "$(get old idle)")" "$(pct "$(get new idle)")"
  warn_if_worse "Memory (RSS)" "$(get new rss)" "$(get old rss)" 10 10240 "$(mb "$(get old rss)")" "$(mb "$(get new rss)")"
  warn_if_worse "Picker shown after" "$(get new pick)" "$(get old pick)" 30 40 "$(get old pick) ms" "$(get new pick) ms"
  warn_if_worse "Memory after a pick" "$(get new pick_after)" "$(get old pick_after)" 10 10240 "$(mb "$(get old pick_after)")" "$(mb "$(get new pick_after)")"
  warn_if_worse "Reading a test image" "$(get new text)" "$(get old text)" 30 150 "$(get old text) ms" "$(get new text) ms"
  # the leak test: more than 20 MB more growth than the build before
  if [ "$(get new leak_all)" != -1 ] && [ "$(get old leak_all)" != -1 ]; then
    warn_if_worse "Memory growth in the leak test" "$(get new leak_all)" "$(get old leak_all)" 0 20480 "$(grow "$(get old leak_all)")" "$(grow "$(get new leak_all)")"
  fi
  warn_if_worse "4K Screen Ruler peak memory" "$(get new fourk_peak)" "$(get old fourk_peak)" 10 20480 "$(mb "$(get old fourk_peak)")" "$(mb "$(get new fourk_peak)")"
fi
# the goal since v0.6.2: under 100 MB while idle
if [ "$(get new rss)" -gt 102400 ]; then
  WARNINGS+=("Memory (RSS) of $NEW_LABEL is $(mb "$(get new rss)"), above the 100 MB goal")
fi

echo
cat "$OUT/table.md"
echo
if [ ${#WARNINGS[@]} -eq 0 ]; then
  [ "$HAVE_OLD" = 1 ] && echo "No big changes."
else
  printf 'WARNING: %s\n' "${WARNINGS[@]}"
fi
for key in "${FAILED[@]}"; do
  [ -f "$OUT/$key.log" ] || continue
  echo; echo "Output of the last $key run:"; tail -n 20 "$OUT/$key.log"
done
if [ -s "$OUT/outliers" ]; then
  echo; echo "Left out (far from the other runs):"; sed 's/^/  /' "$OUT/outliers"
fi
# the warnings, for an email (package-check.yml)
[ -n "${WARN_FILE:-}" ] && printf '%s\n' "${WARNINGS[@]}" > "$WARN_FILE"

if [ "$SEARCH" = 1 ]; then
  echo; echo "Search speed (each keystroke must take under 5 ms, in this build):"
  search=$("$NEW" --search-speed 2>/dev/null)
  grep -P '^\s*[0-9.]+ ms ' <<<"$search" | sort -rn | head -5
  grep '^worst' <<<"$search" || echo "   the speed test didn't run"
fi

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    # no warnings: one line, the table folded under it
    if [ ${#WARNINGS[@]} -eq 0 ]; then
      echo "<details><summary>✅ Benchmark: $NEW_LABEL vs $OLD_LABEL, no big changes (click to see the numbers)</summary>"
      echo; cat "$OUT/table.md"; echo; echo "</details>"
    else
      echo "### ⚠️ Benchmark: $NEW_LABEL vs $OLD_LABEL"
      echo; cat "$OUT/table.md"; echo
    fi
    for w in "${WARNINGS[@]}"; do echo "- ⚠️ $w"; done
    if [ -s "$OUT/outliers" ]; then
      n=$(wc -l < "$OUT/outliers" | tr -d ' '); [ "$n" = 1 ] && n="1 run" || n="$n runs"
      echo; echo "<details><summary>$n left out, far from the others (click to see them)</summary>"; echo
      sed 's/^/- /' "$OUT/outliers"; echo; echo "</details>"
    fi
    for key in "${FAILED[@]}"; do
      [ -f "$OUT/$key.log" ] || continue
      echo; echo "<details><summary>Output of the last $key run</summary>"; echo
      echo '```'; tail -n 20 "$OUT/$key.log"; echo '```'; echo "</details>"
    done
    [ -n "$FROM" ] && echo && echo "_Measured on ${#DIRS[@]} machines, one after the other, and put together._"
    echo; echo "_Both builds start once untimed first (font cache, desktop services), then take turns for the cold starts (disk cache dropped before each). Medians, except the warm start: the average of the warm runs. CPU is counted in nanoseconds. Warns when the new build is clearly worse: size +5%, warm start time or CPU +30% (and +40 ms), idle CPU +1 point, memory or memory after a pick +10% (and +10 MB), picker +30% (and +40 ms), reading the test image +30% (and +150 ms); and when it uses more than 100 MB (RSS). Shared runners are noisy: re-run the job before worrying._"
  } >> "$GITHUB_STEP_SUMMARY"
  for w in "${WARNINGS[@]}"; do echo "::warning title=Benchmark::$w"; done
fi
exit 0
