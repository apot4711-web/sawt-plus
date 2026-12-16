package daemon

import (
	"fmt"
	"net"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"

	"github.com/apot4711-web/sawt-plus/internal/config"
)

// hotplugTestDaemon builds a Daemon whose config holds exactly the given
// device entries. No adb binary is needed: pairedADBTarget is pure config
// matching.
func hotplugTestDaemon(t *testing.T, devices []config.DeviceEntry) *Daemon {
	t.Helper()
	d := newTestDaemon(t)
	d.cfgMu.Lock()
	d.cfg.Devices = devices
	d.cfgMu.Unlock()
	return d
}

func TestPairedADBTarget(t *testing.T) {
	wifiPaired := config.DeviceEntry{ID: "p1", Name: "Phone", Address: "192.168.1.5:8765", Token: "tok1"}
	wifiPaired2 := config.DeviceEntry{ID: "p2", Name: "Phone2", Address: "192.168.1.6:8765", Token: "tok2"}
	adbPaired := config.DeviceEntry{ID: "a1", Name: "PhoneUSB", Address: "adb:SERIAL1", Token: "tokA"}
	adbUnpaired := config.DeviceEntry{ID: "a2", Name: "PhoneUSB2", Address: "adb:SERIAL2"}

	tests := []struct {
		name    string
		devices []config.DeviceEntry
		serial  string
		want    string
		wantOK  bool
	}{
		{"empty serial", []config.DeviceEntry{wifiPaired}, "", "", false},
		{"no devices at all", nil, "SERIAL9", "", false},
		{
			"explicit adb entry with token wins",
			[]config.DeviceEntry{adbPaired}, "SERIAL1", "adb:SERIAL1", true,
		},
		{
			// Unpaired serials must never auto-connect: with no paired
			// device anywhere, there is no credential to present.
			"unpaired adb entry, nothing paired",
			[]config.DeviceEntry{adbUnpaired}, "SERIAL2", "", false,
		},
		{
			"unknown serial, nothing paired",
			[]config.DeviceEntry{adbUnpaired}, "SERIAL9", "", false,
		},
		{
			// Single paired device: the adbToken() rule — the phone's own
			// TOKEN handshake is the final gate for unknown serials.
			"single wifi-paired device, unknown serial",
			[]config.DeviceEntry{wifiPaired}, "SERIAL9", "adb:SERIAL9", true,
		},
		{
			// Ambiguous: two paired devices, serial matches neither —
			// refuse, exactly like `sawt adb run` does.
			"two paired devices, ambiguous",
			[]config.DeviceEntry{wifiPaired, wifiPaired2}, "SERIAL9", "", false,
		},
		{
			// Explicit per-device record takes precedence even when the
			// overall setup is ambiguous.
			"explicit adb entry wins over ambiguity",
			[]config.DeviceEntry{adbPaired, wifiPaired, wifiPaired2}, "SERIAL1", "adb:SERIAL1", true,
		},
		{
			// Tokenless adb entry does not count as paired; the single
			// wifi-paired device still authorizes the serial.
			"tokenless adb entry ignored for pairing count",
			[]config.DeviceEntry{adbUnpaired, wifiPaired}, "SERIAL2", "adb:SERIAL2", true,
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			d := hotplugTestDaemon(t, tc.devices)
			got, ok := d.pairedADBTarget(tc.serial)
			if ok != tc.wantOK || got != tc.want {
				t.Fatalf("pairedADBTarget(%q) = (%q, %v), want (%q, %v)",
					tc.serial, got, ok, tc.want, tc.wantOK)
			}
		})
	}
}

func TestHotplugTargetUSBPreference(t *testing.T) {
	d := hotplugTestDaemon(t, nil)
	d.cfgMu.Lock()
	d.cfg.Daemon.AutoTransport = config.AutoTransportUSB
	d.cfgMu.Unlock()
	if got, ok := d.hotplugTarget("SERIAL9"); !ok || got != "adb:SERIAL9" {
		t.Fatalf("usb preference target = (%q, %v), want (adb:SERIAL9, true)", got, ok)
	}

	d.cfgMu.Lock()
	d.cfg.Daemon.AutoTransport = config.AutoTransportAuto
	d.cfgMu.Unlock()
	if got, ok := d.hotplugTarget("SERIAL9"); ok || got != "" {
		t.Fatalf("auto preference target = (%q, %v), want (\"\", false) with no pairings", got, ok)
	}
}

func TestADBToken(t *testing.T) {
	one := config.DeviceEntry{Address: "192.168.1.5:8765", Token: "tok1"}
	two := config.DeviceEntry{Address: "192.168.1.6:8765", Token: "tok2"}

	tests := []struct {
		name    string
		devices []config.DeviceEntry
		want    string
	}{
		{"no pairing sends no token", nil, ""},
		{"one pairing sends its token", []config.DeviceEntry{one}, "tok1"},
		{"two pairings are ambiguous, send none", []config.DeviceEntry{one, two}, ""},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			d := hotplugTestDaemon(t, tc.devices)
			got, err := d.adbToken()
			if err != nil {
				t.Fatalf("adbToken error: %v", err)
			}
			if got != tc.want {
				t.Fatalf("adbToken = %q, want %q", got, tc.want)
			}
		})
	}
}

// TestADBHotplugSerialsNoADB verifies the watcher degrades to "nothing
// attached" where adb is not installed (this test environment).
func TestADBHotplugSerialsNoADB(t *testing.T) {
	// Force the "adb not installed" environment even when the machine running
	// the tests has android-tools and a real phone attached.
	t.Setenv("PATH", "")
	d := newTestDaemon(t)
	if got := d.adbHotplugSerials(t.Context()); len(got) != 0 {
		t.Fatalf("adbHotplugSerials without adb = %v, want empty", got)
	}
}

func TestADBRetryBackoffCapAndReset(t *testing.T) {
	base := time.Second
	max := 2 * time.Second
	if d, next := adbRetryDelay(base, 100*time.Millisecond); d != base || next != max {
		t.Fatalf("first retry = (%v, %v), want (%v, %v)", d, next, base, max)
	}
	if d, next := adbRetryDelay(max, 100*time.Millisecond); d != max || next != max {
		t.Fatalf("capped retry = (%v, %v), want (%v, %v)", d, next, max, max)
	}
	if d, next := adbRetryDelay(max, adbReconnectResetAfter); d != base || next != max {
		t.Fatalf("reset retry = (%v, %v), want (%v, %v)", d, next, base, max)
	}
}

func TestFreshHotplugSerials(t *testing.T) {
	seen := make(map[string]bool)
	first := freshHotplugSerials(seen, []string{"A", "B"})
	if len(first) != 2 {
		t.Fatalf("first = %v", first)
	}
	if got := freshHotplugSerials(seen, []string{"A", "B"}); len(got) != 0 {
		t.Fatalf("repeat = %v", got)
	}
	next := freshHotplugSerials(seen, []string{"B", "C"})
	if len(next) != 1 || next[0] != "C" {
		t.Fatalf("next = %v, want [C]", next)
	}
	if seen["A"] || !seen["B"] || !seen["C"] {
		t.Fatalf("seen = %v", seen)
	}
}

func writeDaemonADBScript(t *testing.T, body string) {
	t.Helper()
	if runtime.GOOS == "windows" {
		t.Skip("fake adb test uses a POSIX shell script")
	}
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "adb"), []byte(body), 0o755); err != nil {
		t.Fatalf("write fake adb: %v", err)
	}
	t.Setenv("PATH", dir+string(os.PathListSeparator)+"/usr/bin:/bin")
}

func startADBFrameServer(t *testing.T) int {
	t.Helper()
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("listen: %v", err)
	}
	t.Cleanup(func() { _ = ln.Close() })
	go func() {
		for {
			conn, err := ln.Accept()
			if err != nil {
				return
			}
			go func(c net.Conn) {
				defer c.Close()
				_, _ = c.Write(make([]byte, 1920))
			}(conn)
		}
	}()
	return ln.Addr().(*net.TCPAddr).Port
}

func adbHotplugFakeConfig(source string) *config.Config {
	cfg := config.Default()
	cfg.Audio.SourceName = source
	cfg.Daemon.AutoConnect = true
	cfg.Daemon.AutoTransport = config.AutoTransportUSB
	cfg.Daemon.LaunchApp = true
	cfg.Daemon.Reconnect = false
	cfg.Devices = []config.DeviceEntry{{
		ID: "paired", Name: "Phone", Address: "192.168.1.5:8765", Token: "tok",
	}}
	return cfg
}

func firstLogLineIndex(path, needle string) int {
	data, err := os.ReadFile(path)
	if err != nil {
		return -1
	}
	for i, line := range strings.Split(string(data), "\n") {
		if strings.Contains(line, needle) {
			return i
		}
	}
	return -1
}

func countLogSubstring(path, needle string) int {
	data, err := os.ReadFile(path)
	if err != nil {
		return 0
	}
	count := 0
	for _, line := range strings.Split(string(data), "\n") {
		if strings.Contains(line, needle) {
			count++
		}
	}
	return count
}

func waitFor(t *testing.T, timeout time.Duration, cond func() bool) bool {
	t.Helper()
	deadline := time.Now().Add(timeout)
	for time.Now().Before(deadline) {
		if cond() {
			return true
		}
		time.Sleep(20 * time.Millisecond)
	}
	return cond()
}

func waitPIDGone(t *testing.T, path string) bool {
	t.Helper()
	var pid int
	if !waitFor(t, 2*time.Second, func() bool {
		b, err := os.ReadFile(path)
		if err != nil {
			return false
		}
		_, err = fmt.Sscanf(string(b), "%d", &pid)
		return err == nil && pid > 0
	}) {
		return false
	}
	if runtime.GOOS != "linux" {
		return true
	}
	return waitFor(t, 2*time.Second, func() bool {
		_, err := os.Stat(fmt.Sprintf("/proc/%d", pid))
		return os.IsNotExist(err)
	})
}

const daemonTrackFakeADB = `#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" track-devices "*)
    if [ "$FAKE_ADB_TRACK_MODE" = "exit" ]; then exit 0; fi
    echo $$ > "$FAKE_ADB_TRACK_PID"
    reported=""
    while :; do
      cur=""
      [ -f "$FAKE_ADB_STATE" ] && cur=$(cat "$FAKE_ADB_STATE")
      if [ "$cur" != "$reported" ]; then
        reported="$cur"
        if [ -z "$cur" ]; then
          printf '0000'
        else
          len=$(( ${#cur} + 8 ))
          printf '%04x%s\tdevice\n' "$len" "$cur"
        fi
      fi
      sleep 0.02
    done
    ;;
  *" forward tcp:0 "*) printf '%s\n' "$FAKE_ADB_PORT" ;;
  *" shell pidof "*) echo 1234 ;;
  *" shell dumpsys package "*)
    echo "android.permission.RECORD_AUDIO: granted=true"
    echo "android.permission.POST_NOTIFICATIONS: granted=true"
    ;;
  *" devices -l "*)
    printf 'List of devices attached\n'
    if [ -f "$FAKE_ADB_STATE" ]; then
      while IFS= read -r serial; do
        [ -n "$serial" ] && printf '%s\tdevice product:x model:FakeModel device:y transport_id:1\n' "$serial"
      done < "$FAKE_ADB_STATE"
    fi
    ;;
  *) exit 0 ;;
esac
`

func TestADBHotplugEventDrivenConnectAndCleanup(t *testing.T) {
	writeDaemonADBScript(t, daemonTrackFakeADB)
	dir := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", dir)
	logPath := filepath.Join(dir, "adb.log")
	statePath := filepath.Join(dir, "state")
	pidPath := filepath.Join(dir, "track.pid")
	port := startADBFrameServer(t)
	t.Setenv("FAKE_ADB_LOG", logPath)
	t.Setenv("FAKE_ADB_STATE", statePath)
	t.Setenv("FAKE_ADB_TRACK_PID", pidPath)
	t.Setenv("FAKE_ADB_TRACK_MODE", "loop")
	t.Setenv("FAKE_ADB_PORT", fmt.Sprintf("%d", port))

	d := New(adbHotplugFakeConfig("sawt-go-test-event"))
	d.mu.Lock()
	d.source = &fakeSource{}
	d.mu.Unlock()
	defer d.Shutdown()
	if !waitFor(t, 2*time.Second, func() bool { _, err := os.Stat(pidPath); return err == nil }) {
		t.Fatal("track-devices child did not start")
	}
	if !waitFor(t, 2*time.Second, func() bool { return countLogSubstring(logPath, "devices -l") >= 1 }) {
		t.Fatal("initial hotplug scan did not run")
	}
	devicesIdx := firstLogLineIndex(logPath, "devices -l")
	trackIdx := firstLogLineIndex(logPath, "track-devices")
	if devicesIdx < 0 || trackIdx < 0 || devicesIdx >= trackIdx {
		logText, _ := os.ReadFile(logPath)
		t.Fatalf("track-devices spawned before initial serialized devices scan (devices=%d track=%d):\n%s",
			devicesIdx, trackIdx, logText)
	}
	tPlug := time.Now()
	if err := os.WriteFile(statePath, []byte("SER_GO_EVENT\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if !waitFor(t, 3*time.Second, func() bool { return d.Status().Frames >= 1 }) {
		t.Fatalf("event-driven hotplug did not connect: logs=%v", d.logsForTest())
	}
	if elapsed := time.Since(tPlug); elapsed >= 1500*time.Millisecond {
		t.Fatalf("event-driven connect took %v, expected well under 3 s poll", elapsed)
	}
	after := countLogSubstring(logPath, "devices -l")
	time.Sleep(3200 * time.Millisecond)
	if got := countLogSubstring(logPath, "devices -l"); got != after {
		t.Fatalf("hotplug polled adb devices while tracker active: %d -> %d", after, got)
	}
	d.Shutdown()
	if !waitPIDGone(t, pidPath) {
		t.Fatal("track-devices child survived Shutdown")
	}
}

func TestADBHotplugFallsBackToPollingWhenTrackerExits(t *testing.T) {
	writeDaemonADBScript(t, daemonTrackFakeADB)
	dir := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", dir)
	logPath := filepath.Join(dir, "adb.log")
	statePath := filepath.Join(dir, "state")
	pidPath := filepath.Join(dir, "track.pid")
	port := startADBFrameServer(t)
	t.Setenv("FAKE_ADB_LOG", logPath)
	t.Setenv("FAKE_ADB_STATE", statePath)
	t.Setenv("FAKE_ADB_TRACK_PID", pidPath)
	t.Setenv("FAKE_ADB_TRACK_MODE", "exit")
	t.Setenv("FAKE_ADB_PORT", fmt.Sprintf("%d", port))

	d := New(adbHotplugFakeConfig("sawt-go-test-fallback"))
	d.mu.Lock()
	d.source = &fakeSource{}
	d.mu.Unlock()
	defer d.Shutdown()
	if !waitFor(t, 2*time.Second, func() bool { return countLogSubstring(logPath, "track-devices") >= 1 }) {
		t.Fatal("track-devices was not attempted")
	}
	if !waitFor(t, 2*time.Second, func() bool { return countLogSubstring(logPath, "devices -l") >= 1 }) {
		t.Fatal("initial hotplug scan did not run")
	}
	devicesIdx := firstLogLineIndex(logPath, "devices -l")
	trackIdx := firstLogLineIndex(logPath, "track-devices")
	if devicesIdx < 0 || trackIdx < 0 || devicesIdx >= trackIdx {
		logText, _ := os.ReadFile(logPath)
		t.Fatalf("track-devices spawned before initial serialized devices scan (devices=%d track=%d):\n%s",
			devicesIdx, trackIdx, logText)
	}
	time.Sleep(50 * time.Millisecond)
	tPlug := time.Now()
	if err := os.WriteFile(statePath, []byte("SER_GO_FALLBACK\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if !waitFor(t, 5*time.Second, func() bool { return d.Status().Frames >= 1 }) {
		t.Fatalf("fallback polling did not connect: logs=%v", d.logsForTest())
	}
	elapsed := time.Since(tPlug)
	if elapsed <= 2*time.Second || elapsed >= 4500*time.Millisecond {
		t.Fatalf("fallback poll delay = %v, want ~3 s poll", elapsed)
	}
	if got := countLogSubstring(logPath, "track-devices"); got != 1 {
		t.Fatalf("track-devices attempts = %d, want 1", got)
	}
	_ = pidPath
}

func (d *Daemon) logsForTest() []string {
	logs := d.Logs()
	out := make([]string, 0, len(logs))
	for _, l := range logs {
		out = append(out, l.Message)
	}
	return out
}
