# Performance measurement protocol

Read-only tooling for Sawt+ performance measurements. All commands only read
local `/proc`, `adb shell` status files and the local authenticated daemon CLI;
the scripts never print config files or tokens.

Run from the repository root. Scripts require bash; `measure-motion.sh` also
needs `ping` and `jq`.

## 1. Host daemon CPU/RSS

Tool: `scripts/perf/measure-host.sh`

- Samples Linux `/proc/<pid>/stat` (utime+stime, fields 14/15 parsed after the
  last `)` of comm), `/proc/<pid>/status` `VmRSS` (fallback `/proc/<pid>/statm`)
  and `/proc/uptime` with `getconf CLK_TCK`.
- CPU percent = delta ticks / CLK_TCK / elapsed seconds * 100.
- PID discovery: `systemctl --user show -p MainPID --value sawt-plus.service`
  if positive, else the PID in `$XDG_CONFIG_HOME/sawt-plus/daemon.lock`
  (default `~/.config/sawt-plus/daemon.lock`, format `<pid>\n`).
- Reports samples, CPU min/mean/max %, RSS min/mean/max kB, PID, exe path and
  exe SHA-256 if readable. `--out FILE` writes per-sample CSV; stdout keeps the
  summary. Exits nonzero if the process disappears.

Conditions (same host, same binary, no other heavy load):

- **Idle**: 30 s, no stream and no consumer:
  `scripts/perf/measure-host.sh --seconds 30 --interval 1`
- **Streaming**: 60 s, active stream **and** an active consumer, e.g.
  `parecord --device=sawt-plus --rate=48000 --channels=1 --format=s16le /dev/null &`
  then `scripts/perf/measure-host.sh --seconds 60 --interval 1`.
  Without a consumer, PipeWire writer backpressure fills the output path and
  causes queue/drop artifacts; that is **not** a network or transport
  measurement.
- Record the measured state (`sawt status`), transport, and the exact command.

## 2. USB/ADB CPU/RSS

1. With the cable attached, confirm `adb devices` shows the phone and
   `sawt status` reports `transport: adb` (and the expected device/address).
2. Start streaming over ADB (for example through the phone's Start control or
   the normal flow), and keep a consumer active as above.
3. Run the host script for 60 s and record the result with the transport.
4. If an idle test was run, restore streaming and the consumer afterwards.

## 3. Phone battery and app CPU

Tool: `scripts/perf/measure-battery.sh` (`--serial SERIAL` for multiple
devices; default 60 s / 5 s, use `--seconds 600 --interval 5` for the 10 min
session).

- App CPU (from `/proc/<pid>/stat` utime+stime delta for
  `com.sawtplus.app`, `CLK_TCK` from `getconf`, fallback 100) is separate and
  can be sampled while charging. If the app is not running it reports that
  gracefully.
- **Battery drain is only valid in an unplugged session**: no AC, USB,
  Wireless or Dock charging at start or during sampling. The script outputs
  `battery_valid=true` only if no charging source was true throughout.
- If any charging source is seen it outputs `battery_valid=false` with the
  reason (for example `charging: USB powered`) and still reports app CPU,
  level, status, temperature, voltage and charge counter. Never claim battery
  drain from such a session.
- Procedure: unplug the cable (use wireless ADB for collection, or replug
  after the session and read the recorded/logged results), keep the screen
  state and app state fixed, sample for 10 minutes, and report app CPU and
  battery level/charge counter deltas separately. Record the charging state.

## 4. Absolute mouth-to-app latency

Status: **unmeasured**.

Absolute mouth-to-app latency **cannot** be derived from the existing relative
`pw-record` monitor-vs-`sawt-plus` delta or from daemon queue ages: the monitor
path has its own PipeWire buffering, and queue age only describes the daemon's
internal buffer.

Required method: a calibrated external reference with the same clock for input
and capture, for example a two-channel recorder/oscilloscope fed by an
acoustic impulse from the phone mouth position and the host app output, or an
independent acoustic/electrical reference recorded into the same capture.
Calibrate channel skew/start offset with a loopback or shared source, take
repeated impulses, and report the absolute delta in milliseconds with an
uncertainty (for example mean ± spread over N runs). Record transport and
environment. Leave the status unmeasured until such a run exists.

## 5. Moving-phone protocol

Tool: `scripts/perf/measure-motion.sh TARGET [--seconds N] [--interval SEC] [--out FILE]`
(defaults 30 s / 1 s; `SAWT_BIN` overrides the CLI path).

- Each interval pings `TARGET` (`ping -c 1 -W 1`) and, if the daemon is
  reachable, runs `sawt status --json`, extracting state, transport, address,
  queue depth/max/dropped/oldest age, frames, dropped and RTT. Nothing else
  from status is printed.
- Run a **stationary** baseline first, then the same duration **while the user
  moves the phone** (the user moves the phone; the script never touches the
  phone UI).
- Record transport and the network environment (hotspot signal, packet
  loss, jitter/RTT from the ping summary) separately from Sawt+ code/queue
  behavior; a hotspot with loss/jitter is an environmental factor, not proof
  of a code defect. Compare queue max depth and queue-dropped delta only with
  an active consumer.
- Moving-phone results are reported once the user has run the protocol; until
  then the moving-phone status is **unmeasured**.

## Smoke tests

Short checks against a running setup:

```bash
scripts/perf/measure-host.sh --seconds 2 --interval 1
scripts/perf/measure-battery.sh --seconds 2 --interval 1
scripts/perf/measure-motion.sh 127.0.0.1 --seconds 2 --interval 1
```
