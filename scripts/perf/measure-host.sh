#!/usr/bin/env bash
# Sample the Linux sawt daemon CPU and RSS using /proc only (read-only).
set -u

usage() {
  echo "Usage: measure-host.sh [--pid PID] [--seconds N] [--interval SEC] [--out FILE]" >&2
}

is_number() {
  [[ "${1:-}" =~ ^[0-9]+([.][0-9]+)?$ ]]
}

pid=""
seconds=60
interval=1
out=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --pid) pid="${2:-}"; shift 2 ;;
    --seconds) seconds="${2:-}"; shift 2 ;;
    --interval) interval="${2:-}"; shift 2 ;;
    --out) out="${2:-}"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage; exit 2 ;;
  esac
done

if ! is_number "$seconds" || ! awk -v v="$seconds" 'BEGIN{exit !(v > 0)}'; then
  echo "--seconds must be a positive number" >&2
  exit 2
fi
if ! is_number "$interval" || ! awk -v v="$interval" 'BEGIN{exit !(v > 0)}'; then
  echo "--interval must be a positive number" >&2
  exit 2
fi

if [ -z "$pid" ]; then
  if command -v systemctl >/dev/null 2>&1; then
    service_pid=$(systemctl --user show -p MainPID --value sawt-plus.service 2>/dev/null || true)
    service_pid=$(printf '%s' "$service_pid" | tr -d '[:space:]')
    if [[ "$service_pid" =~ ^[0-9]+$ ]] && [ "$service_pid" -gt 0 ]; then
      pid="$service_pid"
    fi
  fi
fi

if [ -z "$pid" ]; then
  # daemon.lock contains "<pid>\n" (written by AcquireDaemonLock). Read-only.
  lock_file="${XDG_CONFIG_HOME:-$HOME/.config}/sawt-plus/daemon.lock"
  if [ -r "$lock_file" ]; then
    lock_pid=$(head -n 1 "$lock_file" 2>/dev/null | tr -d '[:space:]')
    if [[ "$lock_pid" =~ ^[0-9]+$ ]] && [ "$lock_pid" -gt 0 ]; then
      pid="$lock_pid"
    fi
  fi
fi

if [ -z "$pid" ]; then
  echo "could not discover daemon PID; pass --pid PID" >&2
  exit 1
fi
if ! [[ "$pid" =~ ^[0-9]+$ ]] || [ ! -d "/proc/$pid" ]; then
  echo "process $pid not found" >&2
  exit 1
fi

clk_tck=$(getconf CLK_TCK 2>/dev/null || true)
if ! [[ "$clk_tck" =~ ^[0-9]+$ ]] || [ "$clk_tck" -le 0 ]; then
  clk_tck=100
fi

now_uptime() {
  awk '{print $1}' /proc/uptime
}

sample_proc() {
  local stat_file="/proc/$pid/stat"
  local stat rest
  local rss_page rss page_size
  [ -r "$stat_file" ] || return 1
  stat=$(cat "$stat_file" 2>/dev/null) || return 1
  rest=${stat##*) }
  # After the final ") " the fields start at field 3 (state).
  # utime (field 14) is $12 and stime (field 15) is $13.
  set -- $rest
  if [ "$#" -lt 13 ] || [ -z "${12:-}" ] || [ -z "${13:-}" ]; then
    return 1
  fi
  rss=""
  if [ -r "/proc/$pid/status" ]; then
    rss=$(awk '/^VmRSS:/ {print $2; exit}' "/proc/$pid/status" 2>/dev/null || true)
  fi
  if ! [[ "$rss" =~ ^[0-9]+$ ]]; then
    rss_page=$(awk '{print $2}' "/proc/$pid/statm" 2>/dev/null || true)
    if [[ "$rss_page" =~ ^[0-9]+$ ]]; then
      page_size=$(getconf PAGESIZE 2>/dev/null || echo 4096)
      rss=$((rss_page * page_size / 1024))
    else
      rss=0
    fi
  fi
  echo "$(( ${12} + ${13} )) $rss"
}

if [ -n "$out" ]; then
  if ! printf 'timestamp,pid,cpu_percent,rss_kb\n' > "$out"; then
    echo "cannot write $out" >&2
    exit 1
  fi
fi

base=$(sample_proc) || { echo "process $pid not found" >&2; exit 1; }
base_ticks=${base%% *}
base_time=$(now_uptime)
start_time=$base_time

samples=()
while :; do
  now=$(now_uptime)
  elapsed=$(awk -v s="$start_time" -v n="$now" 'BEGIN{printf "%.3f", n - s}')
  if awk -v e="$elapsed" -v sec="$seconds" 'BEGIN{exit !(e >= sec)}'; then
    break
  fi
  remaining=$(awk -v e="$elapsed" -v sec="$seconds" 'BEGIN{printf "%.3f", sec - e}')
  sleep_for=$(awk -v i="$interval" -v r="$remaining" 'BEGIN{printf "%.3f", (i < r ? i : r)}')
  sleep "$sleep_for"

  cur=$(sample_proc) || { echo "process $pid disappeared" >&2; exit 1; }
  cur_ticks=${cur%% *}
  rss=${cur##* }
  cur_time=$(now_uptime)
  dt=$(awk -v a="$base_time" -v b="$cur_time" 'BEGIN{printf "%.6f", b - a}')
  cpu=$(awk -v dt="$dt" -v dticks="$((cur_ticks - base_ticks))" -v clk="$clk_tck" \
    'BEGIN{if (dt <= 0 || dticks < 0) printf "0.00"; else printf "%.2f", dticks / clk / dt * 100}')
  ts=$(date -u +%Y-%m-%dT%H:%M:%SZ)

  samples+=("$cpu $rss")
  if [ -n "$out" ]; then
    printf '%s,%s,%s,%s\n' "$ts" "$pid" "$cpu" "$rss" >> "$out" || {
      echo "cannot write $out" >&2
      exit 1
    }
  fi
  base_ticks=$cur_ticks
  base_time=$cur_time
done

if [ ! -d "/proc/$pid" ]; then
  echo "process $pid disappeared" >&2
  exit 1
fi

exe=$(readlink "/proc/$pid/exe" 2>/dev/null || true)
[ -n "$exe" ] || exe="unavailable"
exe_sha="unavailable"
if [ -r "/proc/$pid/exe" ] && command -v sha256sum >/dev/null 2>&1; then
  exe_sha=$(sha256sum "/proc/$pid/exe" 2>/dev/null | awk '{print $1}')
  [ -n "$exe_sha" ] || exe_sha="unavailable"
fi

stats=$(printf '%s\n' "${samples[@]}" | awk '
  {
    c = $1 + 0; r = $2 + 0
    if (n == 0) { cmin = cmax = c; rmin = rmax = r }
    n++; cs += c; rs += r
    if (c < cmin) cmin = c
    if (c > cmax) cmax = c
    if (r < rmin) rmin = r
    if (r > rmax) rmax = r
  }
  END {
    if (n > 0) printf "%d %.2f %.2f %.2f %d %.1f %d\n", n, cmin, cs / n, cmax, rmin, rs / n, rmax
  }')
read -r sample_count cpu_min cpu_mean cpu_max rss_min rss_mean rss_max <<< "$stats"

echo "samples: $sample_count"
echo "pid: $pid"
echo "exe: $exe"
echo "exe_sha256: $exe_sha"
echo "cpu_percent: min=$cpu_min mean=$cpu_mean max=$cpu_max"
echo "rss_kb: min=$rss_min mean=$rss_mean max=$rss_max"
