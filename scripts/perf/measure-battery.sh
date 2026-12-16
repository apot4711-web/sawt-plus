#!/usr/bin/env bash
# Sample phone battery state and Sawt+ app CPU via adb (read-only shell commands).
set -u

usage() {
  echo "Usage: measure-battery.sh [-s|--serial SERIAL] [--seconds N] [--interval SEC]" >&2
}

is_number() {
  [[ "${1:-}" =~ ^[0-9]+([.][0-9]+)?$ ]]
}

serial=""
seconds=60
interval=5

while [ "$#" -gt 0 ]; do
  case "$1" in
    -s|--serial) serial="${2:-}"; shift 2 ;;
    --seconds) seconds="${2:-}"; shift 2 ;;
    --interval) interval="${2:-}"; shift 2 ;;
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
if ! command -v adb >/dev/null 2>&1; then
  echo "adb not found" >&2
  exit 1
fi

ADB=(adb)
if [ -n "$serial" ]; then
  ADB=(adb -s "$serial")
fi

adb_state=$("${ADB[@]}" get-state 2>/dev/null | tr -d '\r\n')
if [ "$adb_state" != "device" ]; then
  echo "adb device not available (state: ${adb_state:-none})" >&2
  exit 1
fi

adb_shell() {
  "${ADB[@]}" shell "$@" 2>/dev/null | tr -d '\r'
}

read_battery() {
  local raw
  raw=$(adb_shell dumpsys battery) || return 1
  [ -n "$raw" ] || return 1
  printf '%s\n' "$raw" | awk -F': *' '
    /^[[:space:]]*AC powered:/ { ac = $2 }
    /^[[:space:]]*USB powered:/ { usb = $2 }
    /^[[:space:]]*Wireless powered:/ { wireless = $2 }
    /^[[:space:]]*Dock powered:/ { dock = $2 }
    /^[[:space:]]*status:/ { status = $2 }
    /^[[:space:]]*level:/ { level = $2 }
    /^[[:space:]]*temperature:/ { temp = $2 }
    /^[[:space:]]*voltage:/ { volt = $2 }
    /^[[:space:]]*Charge counter:/ { charge = $2 }
    END {
      printf "%s|%s|%s|%s|%s|%s|%s|%s|%s\n", ac, usb, wireless, dock, status, level, temp, volt, charge
    }'
}

BAT_AC=""
BAT_USB=""
BAT_WIRELESS=""
BAT_DOCK=""
BAT_STATUS=""
BAT_LEVEL=""
BAT_TEMP=""
BAT_VOLT=""
BAT_CHARGE=""

load_battery() {
  local parsed
  parsed=$(read_battery) || return 1
  IFS='|' read -r BAT_AC BAT_USB BAT_WIRELESS BAT_DOCK BAT_STATUS BAT_LEVEL BAT_TEMP BAT_VOLT BAT_CHARGE <<< "$parsed"
  return 0
}

# Charging source flags observed at any point (start or during sampling).
SAW_AC=0
SAW_USB=0
SAW_WIRELESS=0
SAW_DOCK=0
observe_charging() {
  [ "$BAT_AC" = "true" ] && SAW_AC=1
  [ "$BAT_USB" = "true" ] && SAW_USB=1
  [ "$BAT_WIRELESS" = "true" ] && SAW_WIRELESS=1
  [ "$BAT_DOCK" = "true" ] && SAW_DOCK=1
}

read_app_pid() {
  adb_shell pidof com.sawtplus.app | awk 'NF {print $1; exit}'
}

read_app_ticks() {
  local p="$1" stat rest
  [ -n "$p" ] || return 1
  stat=$(adb_shell "cat /proc/$p/stat") || return 1
  [ -n "$stat" ] || return 1
  rest=${stat##*) }
  set -- $rest
  if [ "$#" -lt 13 ] || [ -z "${12:-}" ] || [ -z "${13:-}" ]; then
    return 1
  fi
  echo "$(( ${12} + ${13} ))"
}

clk_tck=$(adb_shell getconf CLK_TCK | tr -d '[:space:]')
if ! [[ "$clk_tck" =~ ^[0-9]+$ ]] || [ "$clk_tck" -le 0 ]; then
  clk_tck=100
fi

load_battery || { echo "failed to read dumpsys battery" >&2; exit 1; }
observe_charging

base_pid=$(read_app_pid)
base_ticks=""
if [ -n "$base_pid" ]; then
  base_ticks=$(read_app_ticks "$base_pid" || true)
fi
app_seen=0
[ -n "$base_pid" ] && app_seen=1
last_pid="$base_pid"
base_time=$(awk '{print $1}' /proc/uptime)
start_time=$base_time

cpu_samples=()
sample_count=0

while :; do
  now=$(awk '{print $1}' /proc/uptime)
  elapsed=$(awk -v s="$start_time" -v n="$now" 'BEGIN{printf "%.3f", n - s}')
  if awk -v e="$elapsed" -v sec="$seconds" 'BEGIN{exit !(e >= sec)}'; then
    break
  fi
  remaining=$(awk -v e="$elapsed" -v sec="$seconds" 'BEGIN{printf "%.3f", sec - e}')
  sleep_for=$(awk -v i="$interval" -v r="$remaining" 'BEGIN{printf "%.3f", (i < r ? i : r)}')
  sleep "$sleep_for"

  if load_battery; then
    observe_charging
  fi
  sample_count=$((sample_count + 1))

  pid_now=$(read_app_pid)
  if [ -n "$pid_now" ]; then
    app_seen=1
    last_pid="$pid_now"
  else
    last_pid=""
  fi

  ticks=""
  if [ -n "$pid_now" ]; then
    ticks=$(read_app_ticks "$pid_now" || true)
  fi

  cur_time=$(awk '{print $1}' /proc/uptime)
  if [ -n "$pid_now" ] && [ -n "$ticks" ] && [ "$pid_now" = "$base_pid" ] && [ -n "$base_ticks" ]; then
    dt=$(awk -v a="$base_time" -v b="$cur_time" 'BEGIN{printf "%.6f", b - a}')
    dticks=$((ticks - base_ticks))
    cpu=$(awk -v dt="$dt" -v dticks="$dticks" -v clk="$clk_tck" \
      'BEGIN{if (dt <= 0 || dticks < 0) printf "0.00"; else printf "%.2f", dticks / clk / dt * 100}')
    cpu_samples+=("$cpu")
  fi

  base_pid="$pid_now"
  base_ticks="$ticks"
  base_time="$cur_time"
done

abs_bat() { awk -v v="$1" 'BEGIN{printf "%.1f", v / 10}'; }

reason=""
if [ "$SAW_AC" -eq 1 ] || [ "$SAW_USB" -eq 1 ] || [ "$SAW_WIRELESS" -eq 1 ] || [ "$SAW_DOCK" -eq 1 ]; then
  parts=()
  [ "$SAW_AC" -eq 1 ] && parts+=("AC powered")
  [ "$SAW_USB" -eq 1 ] && parts+=("USB powered")
  [ "$SAW_WIRELESS" -eq 1 ] && parts+=("Wireless powered")
  [ "$SAW_DOCK" -eq 1 ] && parts+=("Dock powered")
  joined=$(IFS=', '; echo "${parts[*]}")
  reason="charging: $joined"
fi

case "$BAT_STATUS" in
  1) status_name="unknown" ;;
  2) status_name="charging" ;;
  3) status_name="discharging" ;;
  4) status_name="not charging" ;;
  5) status_name="full" ;;
  *) status_name="unknown" ;;
esac

charging_seen="none"
if [ -n "$reason" ]; then
  charging_seen=${reason#charging: }
fi

echo "samples: $sample_count"
echo "app_running: $([ "$app_seen" -eq 1 ] && echo true || echo false)"
echo "app_pid: ${last_pid:-n/a}"
if [ "${#cpu_samples[@]}" -gt 0 ]; then
  cpu_stats=$(printf '%s\n' "${cpu_samples[@]}" | awk '
    {
      c = $1 + 0
      if (n == 0) { cmin = cmax = c }
      n++; sum += c
      if (c < cmin) cmin = c
      if (c > cmax) cmax = c
    }
    END { if (n > 0) printf "%.2f %.2f %.2f", cmin, sum / n, cmax }')
  read -r cpu_min cpu_mean cpu_max <<< "$cpu_stats"
  echo "app_cpu_percent: min=$cpu_min mean=$cpu_mean max=$cpu_max"
else
  echo "app_cpu_percent: n/a"
fi
echo "battery_level_percent: ${BAT_LEVEL:-n/a}"
echo "battery_status: ${status_name} (${BAT_STATUS:-n/a})"
if [[ "$BAT_TEMP" =~ ^-?[0-9]+$ ]]; then
  echo "battery_temperature_c: $(abs_bat "$BAT_TEMP")"
else
  echo "battery_temperature_c: n/a"
fi
if [[ "$BAT_VOLT" =~ ^-?[0-9]+$ ]]; then
  echo "battery_voltage_mv: $BAT_VOLT"
else
  echo "battery_voltage_mv: n/a"
fi
echo "charge_counter: ${BAT_CHARGE:-n/a}"
echo "charging_sources_seen: $charging_seen"
if [ -n "$reason" ]; then
  echo "battery_valid: false"
  echo "reason: $reason"
else
  echo "battery_valid: true"
  echo "reason: none"
fi
