#!/usr/bin/env bash
# Sample ping loss/RTT to TARGET and daemon state/queue via sawt status --json.
set -u

usage() {
  echo "Usage: measure-motion.sh TARGET [--seconds N] [--interval SEC] [--out FILE]" >&2
}

is_number() {
  [[ "${1:-}" =~ ^[0-9]+([.][0-9]+)?$ ]]
}

target=""
seconds=30
interval=1
out=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --seconds) seconds="${2:-}"; shift 2 ;;
    --interval) interval="${2:-}"; shift 2 ;;
    --out) out="${2:-}"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    -*)
      echo "unknown argument: $1" >&2
      usage
      exit 2
      ;;
    *)
      if [ -z "$target" ]; then
        target="$1"
        shift
      else
        echo "unexpected argument: $1" >&2
        usage
        exit 2
      fi
      ;;
  esac
done

if [ -z "$target" ] || [[ "$target" == -* ]]; then
  usage
  exit 2
fi
if ! is_number "$seconds" || ! awk -v v="$seconds" 'BEGIN{exit !(v > 0)}'; then
  echo "--seconds must be a positive number" >&2
  exit 2
fi
if ! is_number "$interval" || ! awk -v v="$interval" 'BEGIN{exit !(v > 0)}'; then
  echo "--interval must be a positive number" >&2
  exit 2
fi
if ! command -v ping >/dev/null 2>&1; then
  echo "ping not found" >&2
  exit 1
fi
if ! command -v jq >/dev/null 2>&1; then
  echo "jq not found" >&2
  exit 1
fi

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd "$script_dir/../.." && pwd)
if [ -z "${SAWT_BIN:-}" ]; then
  if [ -x "$repo_root/bin/sawt" ]; then
    SAWT_BIN="$repo_root/bin/sawt"
  elif [ -x "bin/sawt" ]; then
    SAWT_BIN="bin/sawt"
  else
    SAWT_BIN="sawt"
  fi
fi

if [ -n "$out" ]; then
  if ! printf 'timestamp,target,ping_ok,ping_rtt_ms,state,transport,address,queue_depth,queue_max_depth,queue_dropped,queue_oldest_age_ms,frames,dropped,rtt_ms\n' > "$out"; then
    echo "cannot write $out" >&2
    exit 1
  fi
fi

ping_ok_count=0
ping_total=0
rtt_values=()
declare -A state_counts=()
qmax_max=""
qdrop_first=""
qdrop_last=""
last_transport=""
last_address=""

run_status() {
  local raw rc
  if command -v timeout >/dev/null 2>&1; then
    raw=$(timeout 5 "$SAWT_BIN" status --json 2>/dev/null)
    rc=$?
  else
    raw=$("$SAWT_BIN" status --json 2>/dev/null)
    rc=$?
  fi
  # status --json prints {"state":"stopped","daemon":false} with exit 1 when stopped.
  if [ -n "$raw" ] && printf '%s' "$raw" | jq -e '.state' >/dev/null 2>&1; then
    printf '%s' "$raw" | jq -r '[.state // "unavailable", .transport // "", .address // "", (.queue_depth // ""), (.queue_max_depth // ""), (.queue_dropped // ""), (.queue_oldest_age_ms // ""), (.frames // ""), (.dropped // ""), (.rtt_ms // "")] | map(tostring) | join("|")' 2>/dev/null
    return 0
  fi
  return 1
}

start_time=$(awk '{print $1}' /proc/uptime)

while :; do
  now=$(awk '{print $1}' /proc/uptime)
  elapsed=$(awk -v s="$start_time" -v n="$now" 'BEGIN{printf "%.3f", n - s}')
  if awk -v e="$elapsed" -v sec="$seconds" 'BEGIN{exit !(e >= sec)}'; then
    break
  fi

  ts=$(date -u +%Y-%m-%dT%H:%M:%SZ)
  ping_total=$((ping_total + 1))
  ping_rtt=""
  ping_ok=0
  ping_out=$(LC_ALL=C ping -c 1 -W 1 "$target" 2>/dev/null || true)
  ping_rtt=$(printf '%s\n' "$ping_out" | sed -n 's/.*time=\([0-9.]*\) *ms.*/\1/p' | head -n 1)
  if [ -n "$ping_rtt" ]; then
    ping_ok=1
    ping_ok_count=$((ping_ok_count + 1))
    rtt_values+=("$ping_rtt")
  fi

  state="unavailable"
  transport=""
  address=""
  qdepth=""
  qmax=""
  qdropped=""
  qold=""
  frames=""
  dropped=""
  dev_rtt=""
  if meta=$(run_status); then
    IFS='|' read -r state transport address qdepth qmax qdropped qold frames dropped dev_rtt <<< "$meta"
    [ -n "$state" ] || state="unavailable"
    last_transport="$transport"
    last_address="$address"
    if [[ "$qmax" =~ ^[0-9]+$ ]]; then
      if [ -z "$qmax_max" ] || [ "$qmax" -gt "$qmax_max" ]; then
        qmax_max="$qmax"
      fi
    fi
    if [[ "$qdropped" =~ ^[0-9]+$ ]]; then
      [ -n "$qdrop_first" ] || qdrop_first="$qdropped"
      qdrop_last="$qdropped"
    fi
  fi
  state_counts["$state"]=$(( ${state_counts["$state"]:-0} + 1 ))

  if [ -n "$out" ]; then
    printf '%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s\n' \
      "$ts" "$target" "$ping_ok" "$ping_rtt" "$state" "$transport" "$address" \
      "$qdepth" "$qmax" "$qdropped" "$qold" "$frames" "$dropped" "$dev_rtt" >> "$out" || {
      echo "cannot write $out" >&2
      exit 1
    }
  fi

  now=$(awk '{print $1}' /proc/uptime)
  elapsed=$(awk -v s="$start_time" -v n="$now" 'BEGIN{printf "%.3f", n - s}')
  if awk -v e="$elapsed" -v sec="$seconds" 'BEGIN{exit !(e >= sec)}'; then
    break
  fi
  remaining=$(awk -v e="$elapsed" -v sec="$seconds" 'BEGIN{printf "%.3f", sec - e}')
  sleep_for=$(awk -v i="$interval" -v r="$remaining" 'BEGIN{printf "%.3f", (i < r ? i : r)}')
  sleep "$sleep_for"
done

loss=$(awk -v total="$ping_total" -v ok="$ping_ok_count" 'BEGIN{if (total > 0) printf "%.2f", (total - ok) / total * 100; else print "0.00"}')

echo "samples: $ping_total"
echo "target: $target"
echo "transport: ${last_transport:-n/a}"
echo "address: ${last_address:-n/a}"
echo "ping_loss_percent: $loss"
if [ "${#rtt_values[@]}" -gt 0 ]; then
  rtt_stats=$(printf '%s\n' "${rtt_values[@]}" | awk '
    {
      v = $1 + 0
      if (n == 0) { vmin = vmax = v }
      n++; sum += v
      if (v < vmin) vmin = v
      if (v > vmax) vmax = v
    }
    END { if (n > 0) printf "%.2f %.2f %.2f", vmin, sum / n, vmax }')
  read -r rtt_min rtt_mean rtt_max <<< "$rtt_stats"
  echo "ping_rtt_ms: min=$rtt_min mean=$rtt_mean max=$rtt_max"
else
  echo "ping_rtt_ms: n/a"
fi
echo "queue_max_depth: ${qmax_max:-n/a}"
if [ -n "$qdrop_first" ]; then
  echo "queue_dropped_delta: $((qdrop_last - qdrop_first))"
else
  echo "queue_dropped_delta: n/a"
fi
state_summary=""
if [ "${#state_counts[@]}" -gt 0 ]; then
  for key in $(printf '%s\n' "${!state_counts[@]}" | sort); do
    [ -n "$state_summary" ] && state_summary+=" "
    state_summary+="${key}=${state_counts[$key]}"
  done
fi
echo "states: ${state_summary:-n/a}"
