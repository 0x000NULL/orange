#!/usr/bin/env bash
# Title probes (the nightly; .github/workflows/nightly.yml). Each title in scripts/title-probes.txt
# boots headless from a temporary copy of its disc folder for its fields; the run's summary line,
# a few register-access counts, the texture-code census (counts only, no floors) and the last
# frame's sha256 go to <out>/<name>.log (never the frame or the disc), and the probe's floors are
# checked. A probe below a floor is red; nothing is pinned or raised automatically (floors move by
# hand, in a commit).
#
# usage: scripts/title-probes.sh <orange-test binary> <out dir> [name...]
# env:   ORANGE_ROMS (required: the read-only disc folder), PROBE_TMP (default /tmp),
#        PROBE_JOBS (probes at once, default 1, at most 3),
#        PROBE_BASELINE=1 (print the measured values, check nothing),
#        HEAVY_LOCK_OWNER (when set, each probe holds a title slot from ~/work/heavy-lock.sh).
# exit:  0 every probe green, 1 some probe red, 2 a usage or setup error.
set -u
bin=${1:?usage: title-probes.sh <orange-test> <out dir> [name...]}
out=${2:?usage: title-probes.sh <orange-test> <out dir> [name...]}
shift 2
: "${ORANGE_ROMS:?ORANGE_ROMS must name the disc folder}"
here=$(cd "$(dirname "$0")" && pwd)
table=$here/title-probes.txt
jobs=${PROBE_JOBS:-1}
[ "$jobs" -ge 1 ] && [ "$jobs" -le 3 ] || { echo "PROBE_JOBS is 1-3" >&2; exit 2; }
mkdir -p "$out" || exit 2
if [ -n "${HEAVY_LOCK_OWNER:-}" ]; then
  . "${HEAVY_LOCK_SH:-$HOME/work/heavy-lock.sh}" || exit 2
fi

# One probe: name|disc|fields|checks. Writes <out>/<name>.log and <out>/<name>.verdict.
probe() {
  local name=$1 disc=$2 fields=$3 checks=$4 tmp lock="" log=$out/$name.log
  local dir=${disc%%/*}
  [ -e "$ORANGE_ROMS/$disc" ] || { echo "missing disc: $disc" >"$log"; echo red >"$out/$name.verdict"; return; }
  if [ -n "${HEAVY_LOCK_OWNER:-}" ]; then
    lock=$(wait_slot title "orange: nightly probe $name")
  fi
  tmp=$(mktemp -d "${PROBE_TMP:-/tmp}/orange-probe.XXXXXX")
  cp -r "$ORANGE_ROMS/$dir" "$tmp/"
  "$bin" "$tmp/$disc" --frames "$fields" --trace --regs --shot "$tmp/frame.png" >"$tmp/run.txt" 2>&1
  local code=$?
  {
    echo "probe $name: $disc, $fields fields, exit $code"
    grep -m1 '^fields ' "$tmp/run.txt"
    grep -E '^reg (005F8014|005F6808) ' "$tmp/run.txt"
    echo "gd17 $(grep -c 'GD cmd 17 ' "$tmp/run.txt")"
    grep -m1 '^aica: running' "$tmp/run.txt"
    grep -m1 '^tex census' "$tmp/run.txt"
    grep -m1 '^ta skipped' "$tmp/run.txt"
    [ -f "$tmp/frame.png" ] && echo "frame sha256 $(sha256sum "$tmp/frame.png" | cut -d' ' -f1)"
  } >"$log"
  chmod -R u+w "$tmp" && rm -rf "$tmp"
  [ -n "$lock" ] && release_slot "$lock"
  # the measured values
  local unimpl renders ch2 gd17 fiqs
  unimpl=$(awk '/^fields /{for(i=1;i<NF;i++) if($i=="unimplemented") print $(i+1)}' "$log")
  renders=$(awk '$1=="reg" && $2=="005F8014" {print $6}' "$log")
  ch2=$(awk '$1=="reg" && $2=="005F6808" {print $6}' "$log")
  gd17=$(awk '$1=="gd17" {print $2}' "$log")
  fiqs=$(awk '/^aica: running/ {for(i=1;i<NF;i++) if($i=="fiqs") print $(i+1)}' "$log")
  local values="exit=$code unimpl=${unimpl:-?} renders=${renders:-0} ch2=${ch2:-0} gd17=${gd17:-0} fiqs=${fiqs:-0}"
  echo "values $values" >>"$log"
  if [ -n "${PROBE_BASELINE:-}" ]; then
    echo baseline >"$out/$name.verdict"
    return
  fi
  local verdict=green c key op want got
  [ "$code" = 0 ] || { verdict=red; echo "red: exit $code" >>"$log"; }
  for c in $checks; do
    key=${c%%[<>=]*}; op=${c#"$key"}; want=${op#>=}; want=${want#=}; op=${op%"$want"}
    got=$(echo "$values" | tr ' ' '\n' | awk -F= -v k="$key" '$1==k {print $2}')
    case $op in
      ">=") [ "${got:-0}" -ge "$want" ] 2>/dev/null || { verdict=red; echo "red: $key $got < $want" >>"$log"; } ;;
      "=") [ "${got:-x}" = "$want" ] || { verdict=red; echo "red: $key $got != $want" >>"$log"; } ;;
      *) verdict=red; echo "red: bad check $c" >>"$log" ;;
    esac
  done
  echo "$verdict" >>"$log"
  echo "$verdict" >"$out/$name.verdict"
}

running=0
while IFS='|' read -r name disc fields checks; do
  trim() { sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' <<<"$1"; }
  name=$(trim "$name"); disc=$(trim "$disc"); fields=$(trim "$fields"); checks=$(trim "$checks")
  case $name in ''|'#'*) continue ;; esac
  if [ $# -gt 0 ]; then
    case " $* " in *" $name "*) ;; *) continue ;; esac
  fi
  probe "$name" "$disc" "$fields" "$checks" &
  running=$((running + 1))
  if [ $running -ge "$jobs" ]; then wait -n; running=$((running - 1)); fi
done <"$table"
wait

status=0
for v in "$out"/*.verdict; do
  [ -e "$v" ] || { echo "no probes ran" >&2; exit 2; }
  n=$(basename "$v" .verdict)
  printf '%-12s %-8s %s\n' "$n" "$(cat "$v")" "$(grep '^values ' "$out/$n.log" | cut -d' ' -f2-)"
  [ "$(cat "$v")" = red ] && status=1
done
exit $status
