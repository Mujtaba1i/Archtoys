#!/usr/bin/env bash
# Benchmarks Archtoys builds side by side (start, idle, memory, each toy) and warns when the
# new one is clearly worse or above 100 MB. It fails only when a measurement that should work didn't.
#
#   bash .github/scripts/bench.sh               # ./target/release/archtoys vs /usr/bin/archtoys
#   bash .github/scripts/bench.sh NEW OLD       # any two binaries (OLD is optional)
#   bash .github/scripts/bench.sh NEW OLD OLDER # three: this release and the two before it
#   bash .github/scripts/bench.sh NEW OLD OLDER OLDEST  # four: and the three before it (v1.2.1)
#   RUNS=5 bash .github/scripts/bench.sh        # runs per binary (default 3)
#   SEARCH=1 bash .github/scripts/bench.sh      # also the search speed (archtoys --search-speed on the new build)
#   LEAK=50 bash .github/scripts/bench.sh       # the leak test: 50 picks, text captures and measures in one run (0: off)
#   FOURK=1 bash .github/scripts/bench.sh       # the Screen Ruler on a 3840 x 2160 virtual screen too (needs Xvfb)
#   SAVE=DIR bash .github/scripts/bench.sh NEW OLD    # also keeps every run's numbers in DIR
#   FROM=DIR1:DIR2 bash .github/scripts/bench.sh NEW OLD   # measures nothing: the runs saved by
#                                                  # SAVE on two machines, put together, outliers dropped
#
# package-check.yml SAVEs runs on several machines and puts them together (FROM), so one busy
# machine is evened out by the others.
# Needs xdotool and a session bus (dbus-run-session). Quit Archtoys first: only one copy can run at a time.

set -u
NEW=${1:-./target/release/archtoys}
OLD=${2:-/usr/bin/archtoys}
OLDER=${3:-}
OLDEST=${4:-}
NEW_LABEL=${NEW_LABEL:-this build}
OLD_LABEL=${OLD_LABEL:-installed}
OLDER_LABEL=${OLDER_LABEL:-older}
OLDEST_LABEL=${OLDEST_LABEL:-oldest}
# DESKTOP names a Wayland desktop's runs (kde, gnome). ONLY_WAYLAND=1 measures only those
# (bench_desktop.py, headless KWin or GNOME Shell): the X11 machines do the rest.
DESKTOP=${DESKTOP:-wl}
ONLY_WAYLAND=${ONLY_WAYLAND:-0}
RUNS=${RUNS:-3}
SEARCH=${SEARCH:-0}
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT

die() { echo "bench: $*" >&2; exit 1; }
[ -n "${FROM:-}" ] || [ -x "$NEW" ] || die "no binary at $NEW (run cargo build --release --locked)"
# `archtoys --pick` and `--extract` reach the running copy over the session bus: without one they
# quit, and the text capture row and the leak test measured nothing (until v1.3.0 hotfix 3)
[ -n "${FROM:-}" ] || [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] || die "no session bus: run it under dbus-run-session"
FROM=${FROM:-}
SAVE=${SAVE:-}
# each run's HOME holds its own settings and histories. GitHub's machines set XDG_CONFIG_HOME
# (/home/runner/.config), which Archtoys follows before HOME: every run shared one config, Text
# Extractor stayed off so the text capture row was empty, and each version left settings for the
# next in the leak test (v1.3.3)
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME
if [ -z "$FROM" ] && [ "${ONLY_WAYLAND:-0}" != 1 ]; then  # FROM and Wayland-only runs need no X11
  command -v xdotool >/dev/null || die "install xdotool first (sudo dnf install xdotool)"
  ps -C archtoys -o stat= | grep -qv '^Z' && die "Archtoys is running. Quit it (tray icon > Quit) first."
  [ -n "${DISPLAY:-}" ] || die "no X display (in CI, run it with xvfb-run)"
fi

now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
# CPU time in ns, all threads: 10 ms ticks were too coarse for 30 ms starts.
# Ended threads aren't counted, for both builds alike.
cpu_ns() { cat /proc/"$1"/task/*/schedstat 2>/dev/null | awk '{ s += $1 } END { printf "%d", s }'; }
# wakeups: all threads' context switches
switches() { cat /proc/"$1"/task/*/status 2>/dev/null | awk '/^(non)?voluntary_ctxt_switches:/ { s += $2 } END { print s + 0 }'; }
# per thread, "tid name count", to name the one that wakes most at idle
thread_switches() {
  local t
  for t in /proc/"$1"/task/*; do
    printf '%s %s %s\n' "${t##*/}" "$(tr ' ' _ < "$t/comm" 2>/dev/null)" \
      "$(awk '/^(non)?voluntary_ctxt_switches:/ { s += $2 } END { print s + 0 }' "$t/status" 2>/dev/null)"
  done
}
kb() { awk -v k="$2" '$1 == k":" {print $2}' "/proc/$1/$3" 2>/dev/null; }

# each build its own cache folder: v1.2.1 deletes the color index v1.2.0 unpacked there, so
# with one shared folder v1.2.0 unpacked it again at every start and measured slower than it is
cache_of() { echo "$OUT/cache-$(printf %s "$1" | cksum | cut -d" " -f1)"; }

# One run. Prints: window_ms startup_cpu_ms idle_cpu(tenths of %) rss_kb pss_kb threads own_kb
# disk_read_kb peak_kb wakeups_per_s busiest_thread_wakeups_per_s busiest_thread (-1: not measured)
# mode wayland is untimed: Wayland hides windows from other apps, so x11 (or XWayland) is timed.
FAILED_RUN="-1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -"
run_once() {
  local bin=$1 mode=$2 pid t0 window=-1 i c_start c0 c1 w0 w1 read t_0 t_1 busiest
  t0=$(now_ms)
  if [ "$mode" = x11 ]; then env -u WAYLAND_DISPLAY XDG_CACHE_HOME="$(cache_of "$bin")" "$bin" >"$OUT/app.log" 2>&1 &
  else XDG_CACHE_HOME="$(cache_of "$bin")" "$bin" >"$OUT/app.log" 2>&1 &
  fi
  pid=$!
  if [ "$mode" = x11 ]; then
    for i in $(seq 1 500); do  # up to 5 s
      xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && { window=$(( $(now_ms) - t0 )); break; }
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.01
    done
  else
    sleep 1.5
  fi
  if ! kill -0 "$pid" 2>/dev/null; then
    wait "$pid" 2>/dev/null
    echo "$FAILED_RUN"; return
  fi
  c_start=$(cpu_ns "$pid")
  read=$(awk '$1 == "read_bytes:" { print int($2 / 1024) }' "/proc/$pid/io" 2>/dev/null)
  # idle from 8 s on: after the one-off work (memory given back at 3 s, update check at 5 s)
  sleep 8; c0=$(cpu_ns "$pid"); w0=$(switches "$pid"); t_0=$(thread_switches "$pid")
  sleep 5; c1=$(cpu_ns "$pid"); w1=$(switches "$pid"); t_1=$(thread_switches "$pid")
  # the thread that woke most in those 5 s: wakeups a second and its name
  busiest=$(awk 'NR == FNR { a[$1] = $3; next } ($1 in a) { r = ($3 - a[$1]) / 5; if (r > m) { m = r; n = $2 } }
                 END { printf "%d %s", m, (n == "" ? "-" : n) }' <(printf '%s\n' "$t_0") <(printf '%s\n' "$t_1"))
  local rss pss threads own peak
  rss=$(kb "$pid" VmRSS status) pss=$(kb "$pid" Pss smaps_rollup) threads=$(kb "$pid" Threads status) peak=$(kb "$pid" VmHWM status)
  # own: memory no other process shares (the app's heap, not the libraries)
  own=$(awk '$1 == "Private_Clean:" || $1 == "Private_Dirty:" {s += $2} END {print s + 0}' "/proc/$pid/smaps_rollup" 2>/dev/null)
  echo "$window $(( c_start / 1000000 )) $(( (c1 - c0) / 5000000 )) ${rss:--1} ${pss:--1} ${threads:--1} ${own:--1} ${read:--1} ${peak:--1} $(( (w1 - w0) / 5 )) $busiest"
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
}

# A first start builds the font cache, loads the libraries and starts desktop services: paid here
# untimed, else the build measured first pays alone (v0.7.2 looked 81-107% slower).
warm_system() {
  fc-list >/dev/null 2>&1
  local bin lib
  for bin in "$NEW" "$OLD"; do
    [ -x "$bin" ] || continue
    for lib in $(ldd "$bin" 2>/dev/null | awk '/=> \// {print $3}'); do cat "$lib" >/dev/null 2>&1; done
    run_once "$bin" x11 >/dev/null
  done
}
# needs sudo without a password (CI), elsewhere the libraries stay warm for both builds
drop_disk_cache() {
  sync
  if sudo -n sh -c 'echo 3 > /proc/sys/vm/drop_caches' 2>/dev/null; then
    echo "   (disk cache dropped: this start is cold)" >&2
  fi
}

median() { sort -n | awk '{ v[NR] = $1 } END { print NR ? v[int((NR + 1) / 2)] : -1 }'; }
# skips -1 (not measured)
average() { awk '$1 >= 0 { s += $1; n++ } END { print n ? int(s / n + 0.5) : -1 }'; }

# cold KEYS...: COLD cold starts of each build, taking turns so neither is always first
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

# in_turns ROUND KEYS...: this round's order (new, old, then old, new). Every phase takes turns:
# running all of one build first made it look 20-30% slower.
in_turns() {
  local round=$1 key out=(); shift
  if [ $((round % 2)) = 1 ]; then echo "$@"; else for key in "$@"; do out=("$key" "${out[@]}"); done; echo "${out[@]}"; fi
}

# measure MODE KEYS...: RUNS warm runs of each build
measure() {
  local mode=$1 r key; shift
  for key in "$@"; do : > "$OUT/$key.runs"; done
  for r in $(seq 1 "$RUNS"); do
    for key in $(in_turns "$r" "$@"); do
      echo "   $key, run $r of $RUNS ($mode, about 10 s)" >&2
      run_once "${BIN[${key%%-*}]}" "$mode" >> "$OUT/$key.runs"
      cp "$OUT/app.log" "$OUT/$key.log"
    done
  done
  for key in "$@"; do du -k "${BIN[${key%%-*}]}" | cut -f1 > "$OUT/$key.size"; done
}

# pick KEYS...: `archtoys --pick` with no copy running: time until the picker shows, peak memory
# and memory 1.5 s after Esc. PICKS runs each.
PICKS=${PICKS:-3}
pick() {
  local r key bin pid t0 shown i
  for key in "$@"; do : > "$OUT/$key.picks"; done
  for r in $(seq 1 "$PICKS"); do
    for key in $(in_turns "$r" "$@"); do
      bin=${BIN[$key]}
      echo "   $key, pick $r of $PICKS" >&2
      t0=$(now_ms); shown=-1
      env -u WAYLAND_DISPLAY XDG_CACHE_HOME="$(cache_of "$bin")" "$bin" --pick >"$OUT/app.log" 2>&1 & pid=$!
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

# text KEYS...: `--extract-file` on a fixed image: time and the app's own peak memory
# (Tesseract is its own process). Needs Tesseract and GNU time.
TEXT_IMAGE=${TEXT_IMAGE:-$(dirname "$0")/bench-text.png}
text() {
  local r key bin t0 ms out
  if ! command -v tesseract >/dev/null || [ ! -x /usr/bin/time ] || [ ! -f "$TEXT_IMAGE" ]; then
    return
  fi
  for key in "$@"; do
    # a build without Text Extractor would just start the app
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
# font KEYS...: `--find-font` on the same image, local fonts only so no download is timed.
# A build without the flag would just start the app.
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

# resize_batch KEYS...: `--resize r50` on RESIZE_FILES 1920 x 1080 PNGs, timed until every
# NAME-resized.png exists (written under a hidden name then renamed, so it's whole). Needs ImageMagick.
RESIZE_FILES=${RESIZE_FILES:-20}
resize_batch() {
  local r key bin pid t0 ms i done_n magick dir="$OUT/resize" files=()
  magick=$(command -v magick || command -v convert) || return
  mkdir -p "$dir"
  for i in $(seq 1 "$RESIZE_FILES"); do
    # fixed seed: the same pictures every run, with detail so PNG can't shrink them to nothing
    "$magick" -size 1920x1080 -seed "$i" plasma:fractal "$dir/picture-$i.png" || return
    files+=("$dir/picture-$i.png")
  done
  for key in "$@"; do
    grep -aq -- '--resize' "${BIN[$key]}" && : > "$OUT/$key.resizes"
  done
  for r in 1 2 3; do
    for key in $(in_turns "$r" "$@"); do
      [ -f "$OUT/$key.resizes" ] || continue
      bin=${BIN[$key]}
      rm -f "$dir"/*-resized.png
      echo "   $key, Image Resizer on $RESIZE_FILES pictures, $r of 3" >&2
      t0=$(now_ms); ms=-1
      env -u WAYLAND_DISPLAY XDG_CACHE_HOME="$(cache_of "$bin")" "$bin" --resize r50 "${files[@]}" >"$OUT/app.log" 2>&1 & pid=$!
      for i in $(seq 1 12000); do  # up to 2 minutes
        done_n=$(find "$dir" -maxdepth 1 -name '*-resized.png' | wc -l)
        [ "$done_n" -ge "$RESIZE_FILES" ] && { ms=$(( $(now_ms) - t0 )); break; }
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.01
      done
      echo "$ms $(kb "$pid" VmHWM status || echo -1)" >> "$OUT/$key.resizes"
      kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
    done
  done
  rm -rf "$dir"
}

# the raw files SAVE keeps and FROM puts together
RAW=(cold runs picks texts fonts size leak fourks rulers used zones idle2 renames resizes qrs problems)
# drop_outliers FILE LABEL: drops and lists runs whose time is outside 1.5 times the middle half's spread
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
      # and clearly far from the median too (v1.0.2): with the runs bunched
      # tightly the fences above were narrow, and a normal cold start 12% off
      # the median (219 and 266 ms against 249) was dropped
      med = n % 2 ? s[(n + 1) / 2] : (s[n / 2] + s[n / 2 + 1]) / 2
      far = med * 0.25; if (far < 20) far = 20
      for (i = 1; i <= NR; i++) {
        d = v[i] - med; if (d < 0) d = -d
        if (n >= 4 && v[i] >= 0 && (v[i] < lo || v[i] > hi) && d > far) print label ": " v[i] " ms" > "/dev/stderr"
        else print line[i]
      }
    }' "$file" > "$file.kept" 2>> "$OUT/outliers"
  mv "$file.kept" "$file"
}

# the numbers each row shows: medians of the runs, except the warm start (window, startup): the average
summarize() {
  local key col names=(window startup idle rss pss threads own read peak wakeups busiest)
  for key in "$@"; do
    if [ -f "$OUT/$key.cold" ]; then
      awk '{ print $1 }' "$OUT/$key.cold" | median > "$OUT/$key.window_first"
      awk '{ print $2 }' "$OUT/$key.cold" | median > "$OUT/$key.startup_first"
      awk '{ print $8 }' "$OUT/$key.cold" | median > "$OUT/$key.read_first"
    fi
    if [ -f "$OUT/$key.runs" ]; then
      for col in $(seq 1 11); do
        awk -v c=$col '{ print ($c == "" ? -1 : $c) }' "$OUT/$key.runs" | median > "$OUT/$key.${names[col - 1]}"
      done
      # the busiest thread's name: the one most runs found
      awk '$12 != "" && $12 != "-" { print $12 }' "$OUT/$key.runs" | sort | uniq -c | sort -rn | awk 'NR == 1 { print $2 }' > "$OUT/$key.busiest_name"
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
      # growth after the picks, then also after the captures and measures (KB)
      awk '{ print ($2 >= 0 && $1 >= 0) ? $2 - $1 : -1 }' "$OUT/$key.leak" | median > "$OUT/$key.leak_pick"
      awk '{ print ($3 >= 0 && $1 >= 0) ? $3 - $1 : -1 }' "$OUT/$key.leak" | median > "$OUT/$key.leak_text"
      awk '{ print ($4 >= 0 && $1 >= 0) ? $4 - $1 : -1 }' "$OUT/$key.leak" | median > "$OUT/$key.leak_all"
    else
      for m in leak_pick leak_text leak_all; do echo -1 > "$OUT/$key.$m"; done
    fi
    local c m name
    c=1; for m in capture capture_after capture_written hotkey hist_window hist_rss; do
      if [ -s "$OUT/$key.used" ]; then awk -v c=$c '{ print ($c == "" ? -1 : $c) }' "$OUT/$key.used" | median > "$OUT/$key.$m"; else echo -1 > "$OUT/$key.$m"; fi
      c=$((c + 1))
    done
    # PowerRename: times in microseconds, then peak memory (KB)
    c=1; for m in rn_p100 rn_r100 rn_p1000 rn_r1000 rn_p10000 rn_r10000 rn_deep rn_spr_deep rn_spr_many rn_peak; do
      if [ -s "$OUT/$key.renames" ]; then awk -v c=$c '{ print ($c == "" ? -1 : $c) }' "$OUT/$key.renames" | median > "$OUT/$key.$m"; else echo -1 > "$OUT/$key.$m"; fi
      c=$((c + 1))
    done
    # QRunner (v1.3.2): times in microseconds
    c=1; for m in qr_first qr_make qr_codes qr_plain; do
      if [ -s "$OUT/$key.qrs" ]; then awk -v c=$c '{ print ($c == "" ? -1 : $c) }' "$OUT/$key.qrs" | median > "$OUT/$key.$m"; else echo -1 > "$OUT/$key.$m"; fi
      c=$((c + 1))
    done
    for m in "3 zones_idle" "10 zones_wakeups" "11 zones_busiest"; do
      read -r c name <<< "$m"
      if [ -s "$OUT/$key.zones" ]; then awk -v c="$c" '{ print ($c == "" ? -1 : $c) }' "$OUT/$key.zones" | median > "$OUT/$key.$name"; else echo -1 > "$OUT/$key.$name"; fi
    done
    if [ -s "$OUT/$key.idle2" ]; then
      awk '{ print $1 }' "$OUT/$key.idle2" | median > "$OUT/$key.idle2_rss"
      awk '{ print $2 }' "$OUT/$key.idle2" | median > "$OUT/$key.idle2_written"
    else
      echo -1 > "$OUT/$key.idle2_rss"; echo -1 > "$OUT/$key.idle2_written"
    fi
    if [ -s "$OUT/$key.leak" ]; then
      awk '{ print (NF > 5 && $6 >= 0 && $1 >= 0) ? $6 - $1 : -1 }' "$OUT/$key.leak" | median > "$OUT/$key.leak_shows"
    else
      echo -1 > "$OUT/$key.leak_shows"
    fi
    if [ -s "$OUT/$key.fourks" ]; then
      awk '{ print $1 }' "$OUT/$key.fourks" | median > "$OUT/$key.fourk"
      awk '{ print $2 }' "$OUT/$key.fourks" | median > "$OUT/$key.fourk_peak"
      awk '{ print $3 }' "$OUT/$key.fourks" | median > "$OUT/$key.fourk_after"
    else
      for m in fourk fourk_peak fourk_after; do echo -1 > "$OUT/$key.$m"; done
    fi
    # in microseconds: only the row and column through the point are read
    if [ -s "$OUT/$key.rulers" ]; then median < "$OUT/$key.rulers" > "$OUT/$key.ruler"; else echo -1 > "$OUT/$key.ruler"; fi
    if [ -s "$OUT/$key.resizes" ]; then
      awk '{ print $1 }' "$OUT/$key.resizes" | median > "$OUT/$key.resize"
      awk '{ print $2 }' "$OUT/$key.resizes" | median > "$OUT/$key.resize_peak"
    else
      echo -1 > "$OUT/$key.resize"; echo -1 > "$OUT/$key.resize_peak"
    fi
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
# leak KEYS...: memory after LEAK picks, text captures and measures on one running copy (a leak a
# single pick can't show). Text Extractor is on in its own HOME so the capture opens, not its Turn on card.
LEAK=${LEAK:-0}
# at_least BIN VERSION: from --version (an older build without it counts as old after 5 s).
# Short flags like --measure can't be grepped in the binary: they compile to plain numbers.
at_least() {
  local v
  v=$(timeout 5 "$1" --version 2>/dev/null | awk '{ print $2 }')
  [ -n "$v" ] && [ "$(printf '%s\n%s\n' "$2" "$v" | sort -V | head -1)" = "$2" ]
}
# hand_over BIN [ARGS]: a second start passes ARGS to the running copy and quits. With no copy
# running it never quits (the bench hung for hours), so 10 s at most.
hand_over() { timeout -k 2 10 "$@" >/dev/null 2>&1; }
# problem KEY TEXT: a measurement that should have worked and didn't. The report lists it and the run fails.
problem() { echo "   $1: $2" >&2; echo "$(label_of "$1"): $2" >> "$OUT/$1.problems"; }
leak_one() {  # BIN FLAG: FLAG on the running copy, then Esc. Fails when nothing opened.
  local i shown=1
  hand_over "$1" "$2"
  for i in $(seq 1 300); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 && { shown=0; break; }; sleep 0.01; done
  sleep 0.3; xdotool key Escape
  for i in $(seq 1 300); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 || break; sleep 0.01; done
  sleep 0.2
  return "$shown"
}
leak() {
  local key bin pid i n flag line home missed
  for key in "$@"; do
    bin=${BIN[$key]}
    home="$OUT/leak-home-$key"
    mkdir -p "$home/.config/archtoys-color-picker"
    echo '{"text_enabled": true, "last_page": 1}' > "$home/.config/archtoys-color-picker/config.json"
    echo "   $key, leak test: $LEAK picks, text captures and measures (a few minutes)" >&2
    env -u WAYLAND_DISPLAY XDG_CACHE_HOME="$(cache_of "$bin")" HOME="$home" "$bin" >"$OUT/app.log" 2>&1 & pid=$!
    for i in $(seq 1 500); do xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && break; sleep 0.01; done
    sleep 3
    line="$(kb "$pid" VmRSS status || echo -1)"
    for flag in --pick --extract --measure; do
      if at_least "$bin" 0.7.4 && kill -0 "$pid" 2>/dev/null; then
        missed=0
        for n in $(seq 1 "$LEAK"); do HOME="$home" leak_one "$bin" "$flag" || missed=$((missed + 1)); done
        # its growth would measure nothing (the captures before v1.3.3 on GitHub's machines)
        [ "$missed" = 0 ] || problem "$key" "leak test: archtoys $flag opened nothing $missed times of $LEAK"
        sleep 2
        line="$line $(kb "$pid" VmRSS status || echo -1)"
      else
        line="$line -1"
      fi
    done
    # as many window shows (close, relaunch) and page switches
    local shows=-1 win page
    if kill -0 "$pid" 2>/dev/null && python3 -c 'import Xlib' 2>/dev/null; then
      for n in $(seq 1 "$LEAK"); do
        kill -0 "$pid" 2>/dev/null || break
        win=$(xdotool search --onlyvisible --name '^Archtoys$' 2>/dev/null | head -1)
        [ -n "$win" ] || { HOME="$home" hand_over "$bin"; sleep 0.5; continue; }
        for page in 90 130 170 210 250; do  # Home, Color Picker, Text Extractor, Screen Ruler, Awake
          xdotool mousemove --window "$win" 32 "$page" click 1; sleep 0.15
        done
        close_window "$win"
        for i in $(seq 1 300); do xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 || break; sleep 0.01; done
        HOME="$home" hand_over "$bin"
        for i in $(seq 1 300); do xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && break; sleep 0.01; done
      done
      sleep 2
      shows=$(kb "$pid" VmRSS status || echo -1)
    fi
    # LEAK saved too: the FROM step has none (it said "after 0 picks")
    echo "$line $LEAK $shows" >> "$OUT/$key.leak"
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
  done
}

# used KEYS...: as people use it, with a 500-color history and Text Extractor on: window and memory,
# a text capture on the running copy (disk writes too: the screen must never go to a file) and a
# hotkey pick. Then FancyZones on: idle CPU and wakeups.
used() {
  local r key bin pid t0 shown i home w0 w1 hot start window rss zones
  home="$OUT/used-home"
  mkdir -p "$home/.config/archtoys-color-picker"
  python3 -c 'import json, sys; print(json.dumps({"text_enabled": True, "last_page": 1,
    "history": [[i % 256, (i * 7) % 256, (i * 13) % 256] for i in range(500)]}))' \
    > "$home/.config/archtoys-color-picker/config.json"
  zones="$OUT/zones-home"
  mkdir -p "$zones/.config/archtoys-color-picker"
  echo '{"zones": {"on": true}}' > "$zones/.config/archtoys-color-picker/config.json"
  for key in "$@"; do : > "$OUT/$key.used"; : > "$OUT/$key.zones"; done
  for r in $(seq 1 "$PICKS"); do
    for key in $(in_turns "$r" "$@"); do
      bin=${BIN[$key]}
      echo "   $key, used like a person would $r of $PICKS" >&2
      start=$(now_ms); window=-1
      env -u WAYLAND_DISPLAY XDG_CACHE_HOME="$(cache_of "$bin")" HOME="$home" "$bin" >"$OUT/app.log" 2>&1 & pid=$!
      for i in $(seq 1 500); do
        xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && { window=$(( $(now_ms) - start )); break; }
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.01
      done
      sleep 8; rss=$(kb "$pid" VmRSS status || echo -1)
      if ! kill -0 "$pid" 2>/dev/null; then
        echo "   $key quit before the round; it said:" >&2; tail -3 "$OUT/app.log" | sed 's/^/     /' >&2
        echo "-1 -1 -1 -1 $window -1" >> "$OUT/$key.used"; wait "$pid" 2>/dev/null; continue
      fi
      # untimed first capture: it also asks apt about a Tesseract update (650 KB written)
      # the frozen screen's window, matched by its name's start like the leak test's (v1.3.2): with
      # the whole name, "Archtoys Picker" alone, this row stayed empty on GitHub's machines
      HOME="$home" hand_over "$bin" --extract
      for i in $(seq 1 500); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 && break; sleep 0.01; done
      sleep 0.5; xdotool key Escape; sleep 3
      w0=$(awk '$1 == "write_bytes:" { print $2 }' "/proc/$pid/io" 2>/dev/null)
      t0=$(now_ms); shown=-1
      HOME="$home" hand_over "$bin" --extract
      for i in $(seq 1 500); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 && { shown=$(( $(now_ms) - t0 )); break; }; sleep 0.01; done
      if [ "$shown" -lt 0 ]; then
        problem "$key" "no frozen screen within 5 s of archtoys --extract (its windows: $(for w in $(xdotool search --onlyvisible --name '^Archtoys' 2>/dev/null); do printf '[%s] ' "$(xdotool getwindowname "$w")"; done)it said: $(tail -3 "$OUT/app.log" | tr '\n' ' '))"
      fi
      sleep 0.5; xdotool key Escape
      for i in $(seq 1 300); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 || break; sleep 0.01; done
      sleep 1.5
      w1=$(awk '$1 == "write_bytes:" { print $2 }' "/proc/$pid/io" 2>/dev/null)
      # on X11 the hotkey opens the live picker, "Archtoys Picker Shield": match the name's start
      t0=$(now_ms); hot=-1
      xdotool key ctrl+super+c
      for i in $(seq 1 500); do xdotool search --onlyvisible --name '^Archtoys Picker' >/dev/null 2>&1 && { hot=$(( $(now_ms) - t0 )); break; }; sleep 0.01; done
      sleep 0.5; xdotool key Escape; sleep 0.5
      echo "$shown $(kb "$pid" VmRSS status || echo -1) $(( (${w1:-0} - ${w0:-0}) / 1024 )) $hot $window $rss" >> "$OUT/$key.used"
      kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
    done
  done
  for r in 1 2 3; do
    for key in $(in_turns "$r" "$@"); do
      echo "   $key, FancyZones on, idle $r of 3" >&2
      HOME="$zones" run_once "${BIN[$key]}" x11 >> "$OUT/$key.zones"
    done
  done
}

# idle_long KEYS...: 2 minutes idle, memory and disk writes, to catch late work (update check, a growing timer)
idle_long() {
  local key bin pid i
  for key in "$@"; do
    bin=${BIN[$key]}
    echo "   $key, 2 minutes idle" >&2
    env -u WAYLAND_DISPLAY XDG_CACHE_HOME="$(cache_of "$bin")" "$bin" >"$OUT/app.log" 2>&1 & pid=$!
    for i in $(seq 1 500); do xdotool search --onlyvisible --name '^Archtoys$' >/dev/null 2>&1 && break; sleep 0.01; done
    sleep 120
    echo "$(kb "$pid" VmRSS status || echo -1) $(awk '$1 == "write_bytes:" { print int($2 / 1024) }' "/proc/$pid/io" 2>/dev/null || echo -1)" > "$OUT/$key.idle2"
    kill -0 "$pid" 2>/dev/null || { echo "   $key quit during the 2 minutes; it said:" >&2; tail -5 "$OUT/app.log" | sed 's/^/     /' >&2; }
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; sleep 0.5
  done
}

# close_window WID: WM_DELETE_WINDOW as a window manager sends it (Xvfb has none). Needs python3-xlib.
close_window() {
  python3 - "$1" <<'PY' 2>/dev/null
import sys
from Xlib import X, display, protocol
d = display.Display()
w = d.create_resource_object("window", int(sys.argv[1]))
event = protocol.event.ClientMessage(window=w, client_type=d.intern_atom("WM_PROTOCOLS"),
                                     data=(32, [d.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0]))
w.send_event(event)
d.sync()
PY
}

# fourk KEYS...: Screen Ruler on a 3840 x 2160 Xvfb (a 33 MB frozen screen), so cost that grows
# with the screen shows.
FOURK=${FOURK:-0}
fourk() {
  local r key bin pid t0 shown i xvfb display=:97
  Xvfb "$display" -screen 0 3840x2160x24 -nolisten tcp >/dev/null 2>&1 & xvfb=$!
  sleep 2
  for key in "$@"; do : > "$OUT/$key.fourks"; done
  for r in $(seq 1 "$PICKS"); do
    for key in $(in_turns "$r" "$@"); do
      bin=${BIN[$key]}
      at_least "$bin" 0.7.4 || continue  # first with the Screen Ruler
      echo "   $key, 4K measure $r of $PICKS" >&2
      t0=$(now_ms); shown=-1
      env -u WAYLAND_DISPLAY XDG_CACHE_HOME="$(cache_of "$bin")" DISPLAY="$display" "$bin" --measure >"$OUT/app.log" 2>&1 & pid=$!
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

# ruler_speed KEYS...: --ruler-speed, finding the edges on a 4K screen
ruler_speed() {
  local key
  for key in "$@"; do
    # a build without it opens its window: 5 s, then stopped
    env -u WAYLAND_DISPLAY timeout 5 "${BIN[$key]}" --ruler-speed 2>/dev/null | awk '/^worst:/ { printf "%d\n", $2 * 1000 }' >> "$OUT/$key.rulers"
  done
}
# speed_numbers KEY FLAG: the "numbers:" line FLAG prints, or a problem with what it said instead
speed_numbers() {
  local out
  out=$(env -u WAYLAND_DISPLAY timeout 120 "${BIN[$1]}" "$2" 2>&1)
  if grep -q '^numbers: .' <<< "$out"; then
    awk '/^numbers:/ { $1 = ""; print substr($0, 2) }' <<< "$out"
  else
    problem "$1" "$2 gave no numbers ($(tail -2 <<< "$out" | tr '\n' ' '))"
  fi
}
# rename_speed KEYS...: --rename-speed, PowerRename on made-up files. PICKS runs each.
rename_speed() {
  local r key
  for r in $(seq 1 "$PICKS"); do
    for key in $(in_turns "$r" "$@"); do
      # by version (v1.3.3): a release build has no "--rename-speed" text to grep, the compiler turns
      # the flag's check into number compares, so these rows were skipped without a word
      at_least "${BIN[$key]}" 1.2.0 || continue
      echo "   $key, PowerRename speed $r of $PICKS" >&2
      speed_numbers "$key" --rename-speed >> "$OUT/$key.renames"
    done
  done
}
# qr_speed KEYS...: --qr-speed, QRunner making codes and reading made-up screens. PICKS runs each.
qr_speed() {
  local r key
  for r in $(seq 1 "$PICKS"); do
    for key in $(in_turns "$r" "$@"); do
      at_least "${BIN[$key]}" 1.3.2 || continue
      echo "   $key, QRunner speed $r of $PICKS" >&2
      speed_numbers "$key" --qr-speed >> "$OUT/$key.qrs"
    done
  done
}
get() { cat "$OUT/$1.$2"; }

declare -A BIN=([new]="$NEW" [old]="$OLD" [older]="$OLDER" [oldest]="$OLDEST" [new-wl]="$NEW" [old-wl]="$OLD" [older-wl]="$OLDER" [oldest-wl]="$OLDEST")
label_of() { case $1 in oldest*) echo "$OLDEST_LABEL" ;; older*) echo "$OLDER_LABEL" ;; old*) echo "$OLD_LABEL" ;; *) echo "$NEW_LABEL" ;; esac; }
if [ -n "$FROM" ]; then
  IFS=: read -r -a DIRS <<< "$FROM"
  for d in "${DIRS[@]}"; do [ -d "$d" ] || die "no saved runs in $d"; done
  HAVE_OLD=0; [ -f "${DIRS[0]}/old.runs" ] && HAVE_OLD=1
  HAVE_OLDER=0; [ "$HAVE_OLD" = 1 ] && [ -f "${DIRS[0]}/older.runs" ] && HAVE_OLDER=1
  HAVE_OLDEST=0; [ "$HAVE_OLDER" = 1 ] && [ -f "${DIRS[0]}/oldest.runs" ] && HAVE_OLDEST=1
  KEYS=(new); [ "$HAVE_OLD" = 1 ] && KEYS=(new old); [ "$HAVE_OLDER" = 1 ] && KEYS=(new old older)
  [ "$HAVE_OLDEST" = 1 ] && KEYS+=(oldest)
  : > "$OUT/outliers"
  # the Wayland desktops that saved runs (new-kde.runs...)
  DESKTOPS=($(for d in "${DIRS[@]}"; do ls "$d" 2>/dev/null; done | sed -n 's/^new-\(.*\)\.runs$/\1/p' | sort -u))
  for key in "${KEYS[@]}" $(for dt in "${DESKTOPS[@]}"; do for k in "${KEYS[@]}"; do echo "$k-$dt"; done; done); do
    for f in "${RAW[@]}"; do
      [ "$f" = size ] && { [ -f "${DIRS[0]}/$key.size" ] && cp "${DIRS[0]}/$key.size" "$OUT/$key.size"; continue; }
      for d in "${DIRS[@]}"; do [ -f "$d/$key.$f" ] && cat "$d/$key.$f" >> "$OUT/$key.$f"; done
    done
    label=$(label_of "$key")
    drop_outliers "$OUT/$key.cold" "$label, cold start"
    drop_outliers "$OUT/$key.runs" "$label, warm start"
    drop_outliers "$OUT/$key.picks" "$label, pick"
    drop_outliers "$OUT/$key.used" "$label, text capture"
  done
  COLD="$(cat "$OUT/new.cold" 2>/dev/null | wc -l | tr -d ' ')"
  RUNS="$(cat "$OUT/new.runs" 2>/dev/null | wc -l | tr -d ' ')"
  # X11 runs make the table, Wayland ones only add rows
  [ -f "$OUT/new.runs" ] || die "no X11 machine measured (the table needs one)"
else
  HAVE_OLD=0
  if [ -x "$OLD" ] && [ "$(readlink -f "$OLD")" != "$(readlink -f "$NEW")" ]; then HAVE_OLD=1; fi
  HAVE_OLDER=0
  if [ "$HAVE_OLD" = 1 ] && [ -n "$OLDER" ] && [ -x "$OLDER" ] && [ "$(readlink -f "$OLDER")" != "$(readlink -f "$OLD")" ]; then HAVE_OLDER=1; fi
  HAVE_OLDEST=0
  if [ "$HAVE_OLDER" = 1 ] && [ -n "$OLDEST" ] && [ -x "$OLDEST" ] && [ "$(readlink -f "$OLDEST")" != "$(readlink -f "$OLDER")" ]; then HAVE_OLDEST=1; fi
  KEYS=(new); [ "$HAVE_OLD" = 1 ] && KEYS=(new old); [ "$HAVE_OLDER" = 1 ] && KEYS=(new old older)
  [ "$HAVE_OLDEST" = 1 ] && KEYS+=(oldest)
  DESKTOPS=()
  if [ "$ONLY_WAYLAND" = 1 ]; then
    [ -n "${WAYLAND_DISPLAY:-}" ] || die "ONLY_WAYLAND=1 but no WAYLAND_DISPLAY"
    DESKTOPS=("$DESKTOP")
    measure wayland $(for key in "${KEYS[@]}"; do echo "$key-$DESKTOP"; done)
    if [ -n "$SAVE" ]; then
      mkdir -p "$SAVE"
      for key in "${KEYS[@]}"; do for f in "${RAW[@]}"; do [ -f "$OUT/$key-$DESKTOP.$f" ] && cp "$OUT/$key-$DESKTOP.$f" "$SAVE/"; done; done
    fi
    echo "Measured on $DESKTOP (Wayland): saved for the table the X11 machines make."
    exit 0
  fi
  warm_system
  cold "${KEYS[@]}"
  measure x11 "${KEYS[@]}"
  pick "${KEYS[@]}"
  text "${KEYS[@]}"
  font "${KEYS[@]}"
  resize_batch "${KEYS[@]}"
  ruler_speed "${KEYS[@]}"
  rename_speed "${KEYS[@]}"
  qr_speed "${KEYS[@]}"
  [ "$LEAK" -gt 0 ] && leak "${KEYS[@]}"
  [ "$FOURK" = 1 ] && fourk "${KEYS[@]}"
  used "${KEYS[@]}"
  [ "$LEAK" -gt 0 ] && idle_long "${KEYS[@]}"
  if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    DESKTOPS=("$DESKTOP")
    measure wayland $(for key in "${KEYS[@]}"; do echo "$key-$DESKTOP"; done)
  fi
  if [ -n "$SAVE" ]; then
    mkdir -p "$SAVE"
    for key in "${KEYS[@]}" $(for dt in "${DESKTOPS[@]}"; do for k in "${KEYS[@]}"; do echo "$k-$dt"; done; done); do
      for f in "${RAW[@]}"; do [ -f "$OUT/$key.$f" ] && cp "$OUT/$key.$f" "$SAVE/"; done
    done
  fi
fi
summarize "${KEYS[@]}"
for dt in "${DESKTOPS[@]}"; do
  for key in "${KEYS[@]}"; do [ -f "$OUT/$key-$dt.runs" ] && summarize "$key-$dt"; done
done

mb() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else printf "%.1f MB", v / 1024 }'; }
ms() { [ "$1" -lt 0 ] && echo "—" || echo "$1 ms"; }
cpu() { [ "$1" -lt 0 ] && echo "—" || echo "$1 ms"; }
us() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else printf "%d µs", v }'; }
msus() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else printf "%.1f ms", v / 1000 }'; }
grow() { awk -v v="$1" 'BEGIN { if (v == -1) print "—"; else printf "%+.1f MB", v / 1024 }'; }
pct() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else printf "%.1f %%", v / 10 }'; }
num() { [ "$1" -lt 0 ] && echo "—" || echo "$1"; }
kbsize() { awk -v v="$1" 'BEGIN { if (v < 0) print "—"; else if (v < 1024) printf "%d KB", v; else printf "%.1f MB", v / 1024 }'; }
change() { awk -v n="$1" -v o="$2" 'BEGIN { if (o <= 0 || n < 0) print "—"; else printf "%+.0f%%", (n - o) * 100 / o }'; }

WARNINGS=()
# warn_if_worse NAME NEW OLD PERCENT MINIMUM OLD_TEXT NEW_TEXT: MINIMUM keeps small noisy numbers quiet
warn_if_worse() {
  awk -v n="$2" -v o="$3" -v p="$4" -v m="$5" 'BEGIN { exit !(o >= 0 && n > o * (1 + p / 100) && n - o > m) }' \
    && WARNINGS+=("$1 went from $6 to $7 ($(change "$2" "$3"))")
}

row() { # name formatter metric [key-suffix]
  local s=${4:-} n o r
  n=$(get "new$s" "$3")
  if [ "$HAVE_OLDEST" = 1 ]; then
    o=$(get "old$s" "$3"); r=$(get "older$s" "$3" 2>/dev/null || echo -1); local t
    t=$(get "oldest$s" "$3" 2>/dev/null || echo -1)
    echo "| $1 | $($2 "$n") | $($2 "$o") | $($2 "$r") | $($2 "$t") | $(change "$n" "$o") |"
  elif [ "$HAVE_OLDER" = 1 ]; then
    o=$(get "old$s" "$3"); r=$(get "older$s" "$3" 2>/dev/null || echo -1)
    echo "| $1 | $($2 "$n") | $($2 "$o") | $($2 "$r") | $(change "$n" "$o") |"
  elif [ "$HAVE_OLD" = 1 ]; then o=$(get "old$s" "$3"); echo "| $1 | $($2 "$n") | $($2 "$o") | $(change "$n" "$o") |"
  else echo "| $1 | $($2 "$n") |"
  fi
}

{
  if [ "$HAVE_OLDEST" = 1 ]; then
    echo "| $COLD cold starts, $RUNS warm runs | $NEW_LABEL | $OLD_LABEL | $OLDER_LABEL | $OLDEST_LABEL | change (vs $OLD_LABEL) |"; echo "|---|---|---|---|---|---|"
  elif [ "$HAVE_OLDER" = 1 ]; then
    echo "| $COLD cold starts, $RUNS warm runs | $NEW_LABEL | $OLD_LABEL | $OLDER_LABEL | change (vs $OLD_LABEL) |"; echo "|---|---|---|---|---|"
  elif [ "$HAVE_OLD" = 1 ]; then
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
  row "Idle wakeups per second: the busiest thread" num busiest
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
  row "Image Resizer: $RESIZE_FILES pictures to 50% (archtoys --resize)" ms resize
  row "Image Resizer: peak memory (the app, not ImageMagick)" mb resize_peak
  row "Screen Ruler: finding the edges on a 4K screen (slowest point)" us ruler
  if [ "$LEAK" -gt 0 ] || [ -s "$OUT/new.leak" ]; then
    row "Leak test: memory growth after $(awk 'NF > 4 { print $5; exit }' "$OUT/new.leak" 2>/dev/null | grep . || echo "$LEAK") picks" grow leak_pick
    row "Leak test: and after as many text captures" grow leak_text
    row "Leak test: and after as many measures (all three)" grow leak_all
    row "Leak test: and after as many window shows and page switches" grow leak_shows
    row "2 minutes idle: memory then" mb idle2_rss
    row "2 minutes idle: written to disk" kbsize idle2_written
  fi
  if [ -s "$OUT/new.used" ]; then
    row "Window shown after, with 500 colors in the history" ms hist_window
    row "Memory, with 500 colors in the history" mb hist_rss
    row "Text capture: frozen screen shown after (on the running app)" ms capture
    row "Text capture: memory after closing it" mb capture_after
    row "Text capture: written to disk" kbsize capture_written
    row "Pick from the hotkey (Ctrl+Super+C): picker shown after" ms hotkey
    row "FancyZones on: idle CPU" pct zones_idle
    row "FancyZones on: idle wakeups per second" num zones_wakeups
    row "FancyZones on: idle wakeups per second, the busiest thread" num zones_busiest
  fi
  if [ -s "$OUT/new.renames" ]; then
    for n in 100 1000 10000; do
      row "PowerRename: preview of $n files" msus "rn_p$n"
      row "PowerRename: rename of $n files" msus "rn_r$n"
    done
    row "PowerRename: list and preview of a folder 12 deep (1200 files, Subfolders on)" msus rn_deep
    row "PowerRename: S.P.R on that folder" msus rn_spr_deep
    row "PowerRename: S.P.R on 2000 names sharing many patterns" msus rn_spr_many
    row "PowerRename: peak memory (all of the above)" mb rn_peak
  fi
  if [ -s "$OUT/new.qrs" ]; then
    row "QRunner: the first ha.mr link (reads its data)" msus qr_first
    row "QRunner: a code from a link with ha.mr" msus qr_make
    row "QRunner: reading a 1920 x 1080 screen with 6 codes" msus qr_codes
    row "QRunner: reading a 1920 x 1080 screen without codes (each frozen screen)" msus qr_plain
  fi
  if [ "$FOURK" = 1 ] || [ -s "$OUT/new.fourks" ]; then
    row "4K screen: Screen Ruler shown after (archtoys --measure)" ms fourk
    row "4K screen: Screen Ruler peak memory" mb fourk_peak
    row "4K screen: memory after closing it" mb fourk_after
  fi
  for dt in "${DESKTOPS[@]}"; do
    case $dt in kde) name="KDE Plasma (Wayland)" ;; gnome) name="GNOME (Wayland)" ;; *) name="Wayland" ;; esac
    row "$name: idle CPU" pct idle "-$dt"
    row "$name: idle wakeups per second" num wakeups "-$dt"
    row "$name: idle wakeups per second, the busiest thread" num busiest "-$dt"
    row "$name: memory (RSS)" mb rss "-$dt"
    row "$name: memory (PSS)" mb pss "-$dt"
    row "$name: threads" num threads "-$dt"
  done
} > "$OUT/table.md"

# A build whose window never showed: say what it printed (missing library, no font, crash).
FAILED=()
for key in new old older oldest; do
  [ -f "$OUT/$key.window" ] && [ "$(get "$key" window_first)" -lt 0 ] && [ "$(get "$key" window)" -lt 0 ] || continue
  label=$(label_of "$key")
  if [ "$(get "$key" rss)" -lt 0 ]; then
    WARNINGS+=("$label quit at startup instead of opening its window")
  else
    WARNINGS+=("the window of $label didn't show within 5 s")
  fi
  FAILED+=("$key")
done
# measurements that should have worked (v1.3.3): listed once each, and the run fails at the end
PROBLEMS=0
for key in new old older oldest; do
  [ -s "$OUT/$key.problems" ] || continue
  PROBLEMS=1
  while read -r line; do WARNINGS+=("$line"); done < <(sort -u "$OUT/$key.problems")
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
  warn_if_worse "Text capture shown after" "$(get new capture)" "$(get old capture)" 30 40 "$(get old capture) ms" "$(get new capture) ms"
  warn_if_worse "Pick from the hotkey" "$(get new hotkey)" "$(get old hotkey)" 30 40 "$(get old hotkey) ms" "$(get new hotkey) ms"
  warn_if_worse "Memory after 2 minutes idle" "$(get new idle2_rss)" "$(get old idle2_rss)" 10 10240 "$(mb "$(get old idle2_rss)")" "$(mb "$(get new idle2_rss)")"
  warn_if_worse "Reading a test image" "$(get new text)" "$(get old text)" 30 150 "$(get old text) ms" "$(get new text) ms"
  # each frozen screen is read for codes (v1.3.2): microseconds, warned from 30% and 20 ms worse
  warn_if_worse "QRunner reading a screen without codes" "$(get new qr_plain)" "$(get old qr_plain)" 30 20000 "$(msus "$(get old qr_plain)")" "$(msus "$(get new qr_plain)")"
  warn_if_worse "Image Resizer on $RESIZE_FILES pictures" "$(get new resize)" "$(get old resize)" 30 500 "$(get old resize) ms" "$(get new resize) ms"
  if [ "$(get new leak_all)" != -1 ] && [ "$(get old leak_all)" != -1 ]; then
    warn_if_worse "Memory growth in the leak test" "$(get new leak_all)" "$(get old leak_all)" 0 20480 "$(grow "$(get old leak_all)")" "$(grow "$(get new leak_all)")"
  fi
  warn_if_worse "4K Screen Ruler peak memory" "$(get new fourk_peak)" "$(get old fourk_peak)" 10 20480 "$(mb "$(get old fourk_peak)")" "$(mb "$(get new fourk_peak)")"
fi
# slow drift: each row can stay under its own limit while nearly all of them get worse
# (v1.2.0 was +4 to +13% on almost every row and warned of nothing)
declare -A DRIFT=([window_first]="cold start" [window]="warm start" [startup_first]="start CPU, cold"
  [startup]="start CPU, warm" [read_first]="disk read" [rss]="memory" [pss]="memory (PSS)" [own]="own memory"
  [peak]="peak while starting" [pick]="pick" [pick_peak]="pick peak" [pick_after]="memory after a pick"
  [text]="Text Extractor" [text_peak]="Text Extractor peak" [resize_peak]="Image Resizer peak" [idle2_rss]="memory after 2 minutes")
drift() { # drift old|older LABEL: more than half the measured rows, each 3% or more worse
  local against=$1 worse=0 total=0 names=() k
  for k in "${!DRIFT[@]}"; do
    [ -f "$OUT/new.$k" ] && [ -f "$OUT/$against.$k" ] || continue
    awk -v n="$(get new "$k")" -v o="$(get "$against" "$k")" 'BEGIN { exit !(n >= 0 && o > 0) }' || continue
    total=$((total + 1))
    if awk -v n="$(get new "$k")" -v o="$(get "$against" "$k")" 'BEGIN { exit !(n >= o * 1.03) }'; then
      worse=$((worse + 1))
      names+=("${DRIFT[$k]}")
    fi
  done
  if [ "$total" -ge 6 ] && [ $((worse * 2)) -gt "$total" ]; then
    local list
    list=$(printf '%s, ' "${names[@]}")
    WARNINGS+=("Slow drift against $2: $worse of $total time and memory rows are 3% or more worse (${list%, })")
  fi
}
[ "$HAVE_OLD" = 1 ] && drift old "$OLD_LABEL"
[ -f "$OUT/older.rss" ] && drift older "$OLDER_LABEL"
[ -f "$OUT/oldest.rss" ] && drift oldest "$OLDEST_LABEL"
# a steady climb: worse in every release (each step 1% or more) and 5% or more in all. One step at a
# time stays under every limit, so only the releases side by side show it
climb() {
  local k v keys=(oldest older old new) vals rows=()
  for k in "${!DRIFT[@]}"; do
    vals=()
    for v in "${keys[@]}"; do [ -f "$OUT/$v.$k" ] && vals+=("$(get "$v" "$k")"); done
    [ ${#vals[@]} -ge 3 ] || continue
    awk -v l="${vals[*]}" 'BEGIN { n = split(l, a, " "); for (i = 1; i <= n; i++) if (a[i] <= 0) exit 1
      for (i = 2; i <= n; i++) if (a[i] < a[i - 1] * 1.01) exit 1; exit !(a[n] >= a[1] * 1.05) }' || continue
    rows+=("${DRIFT[$k]} ($(echo "${vals[*]}" | sed 's/ / > /g'))")
  done
  [ ${#rows[@]} -eq 0 ] && return
  local first=$OLDEST_LABEL; [ -f "$OUT/oldest.rss" ] || first=$OLDER_LABEL
  WARNINGS+=("Climbing every release since $first: $(printf '%s, ' "${rows[@]}" | sed 's/, $//')")
}
climb
# goal: under 100 MB while idle
if [ "$(get new rss)" -gt 102400 ]; then
  WARNINGS+=("Memory (RSS) of $NEW_LABEL is $(mb "$(get new rss)"), above the 100 MB goal")
fi
# a text capture writes nothing (the screen once went through a PNG in /tmp)
if [ "$(get new capture_written)" -gt 1024 ]; then
  WARNINGS+=("A text capture of $NEW_LABEL wrote $(kbsize "$(get new capture_written)") to disk: the screen in a file?")
fi
# no thread should wake more than about once a second at idle (polling loops were found so)
if [ "$(get new zones_busiest)" -gt 1 ]; then
  WARNINGS+=("With FancyZones on, a thread of $NEW_LABEL wakes $(get new zones_busiest) times a second at idle (about once at most is the goal)")
fi
for key in new $(for dt in "${DESKTOPS[@]}"; do echo "new-$dt"; done); do
  [ -f "$OUT/$key.busiest" ] && [ "$(get "$key" busiest)" -gt 1 ] || continue
  where=X11; [ "$key" != new ] && where="${key#new-} (Wayland)"
  WARNINGS+=("At idle on $where, the thread $(cat "$OUT/$key.busiest_name" 2>/dev/null || echo '?') of $NEW_LABEL wakes $(get "$key" busiest) times a second (about once at most is the goal): a loop that polls?")
done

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
# for package-check.yml's email
[ -n "${WARN_FILE:-}" ] && printf '%s\n' "${WARNINGS[@]}" > "$WARN_FILE"

if [ "$SEARCH" = 1 ]; then
  echo; echo "Search speed (each keystroke must take under 5 ms, in this build):"
  search=$("$NEW" --search-speed 2>/dev/null)
  grep -P '^\s*[0-9.]+ ms ' <<<"$search" | sort -rn | head -5
  grep '^worst' <<<"$search" || echo "   the speed test didn't run"
fi

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    if [ ${#WARNINGS[@]} -eq 0 ]; then
      echo "<details><summary>✅ Benchmark: $NEW_LABEL vs $OLD_LABEL$([ "$HAVE_OLDER" = 1 ] && echo ", $OLDER_LABEL")$([ "$HAVE_OLDEST" = 1 ] && echo ", $OLDEST_LABEL"), no big changes (click to see the numbers)</summary>"
      echo; cat "$OUT/table.md"; echo; echo "</details>"
    else
      echo "### ⚠️ Benchmark: $NEW_LABEL vs $OLD_LABEL$([ "$HAVE_OLDER" = 1 ] && echo ", $OLDER_LABEL")$([ "$HAVE_OLDEST" = 1 ] && echo ", $OLDEST_LABEL")"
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
    echo; echo "_Both builds start once untimed first (font cache, desktop services), then take turns for the cold starts (disk cache dropped before each). Medians, except the warm start: the average of the warm runs. CPU is counted in nanoseconds. Warns when the new build is clearly worse: size +5%, warm start time or CPU +30% (and +40 ms), idle CPU +1 point, memory or memory after a pick +10% (and +10 MB), picker +30% (and +40 ms), reading the test image +30% (and +150 ms), Image Resizer on the pictures +30% (and +500 ms); and when it uses more than 100 MB (RSS). Shared runners are noisy: re-run the job before worrying._"
  } >> "$GITHUB_STEP_SUMMARY"
  for w in "${WARNINGS[@]}"; do echo "::warning title=Benchmark::$w"; done
fi
# a machine saving its runs goes on (its files must reach the report), the report fails
[ "$PROBLEMS" = 0 ] || [ -n "$SAVE" ] || die "a measurement failed (the warnings above say which)"
exit 0
