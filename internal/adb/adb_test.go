package adb

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"
)

func writeADBScript(t *testing.T, dir, body string) {
	t.Helper()
	if runtime.GOOS == "windows" {
		t.Skip("fake adb test uses a POSIX shell script")
	}
	if err := os.WriteFile(filepath.Join(dir, "adb"), []byte(body), 0o755); err != nil {
		t.Fatalf("write fake adb: %v", err)
	}
	t.Setenv("PATH", dir+string(os.PathListSeparator)+"/usr/bin:/bin")
}

func TestParseTrackPayload(t *testing.T) {
	got := ParseTrackPayload([]byte("SER1\tdevice\nSER2\tunauthorized\n"))
	if len(got) != 2 {
		t.Fatalf("got %v", got)
	}
	if got[0] != (TrackedDevice{Serial: "SER1", State: "device"}) {
		t.Fatalf("got[0] = %#v", got[0])
	}
	if got[1] != (TrackedDevice{Serial: "SER2", State: "unauthorized"}) {
		t.Fatalf("got[1] = %#v", got[1])
	}
	if out := ParseTrackPayload(nil); len(out) != 0 {
		t.Fatalf("empty payload = %v", out)
	}
}

func TestSerializedShortCallsAndWaitDoesNotBlock(t *testing.T) {
	dir := t.TempDir()
	logPath := filepath.Join(dir, "adb.log")
	lockPath := filepath.Join(dir, "ser.lock")
	t.Setenv("FAKE_ADB_LOG", logPath)
	t.Setenv("FAKE_ADB_SER_LOCK", lockPath)
	writeADBScript(t, dir, `#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
if mkdir "$FAKE_ADB_SER_LOCK" 2>/dev/null; then
  owned=1
else
  printf 'OVERLAP %s\n' "$*" >> "$FAKE_ADB_LOG"
  owned=0
fi
case " $* " in
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf 'SER\tdevice product:x model:FakeModel device:y transport_id:1\n'
    ;;
esac
sleep 0.08
[ "$owned" = "1" ] && rmdir "$FAKE_ADB_SER_LOCK"
exit 0
`)

	var wg sync.WaitGroup
	start := make(chan struct{})
	errs := make(chan error, 6)
	for i := 0; i < 6; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			<-start
			devs, err := New("").Devices(context.Background())
			if err != nil {
				errs <- err
				return
			}
			if len(devs) != 1 {
				errs <- fmt.Errorf("devices len = %d", len(devs))
			}
		}()
	}
	close(start)
	wg.Wait()
	close(errs)
	for err := range errs {
		t.Fatal(err)
	}
	logText, _ := os.ReadFile(logPath)
	if strings.Contains(string(logText), "OVERLAP") {
		t.Fatalf("short adb calls overlapped:\n%s", logText)
	}

	// A long wait-for-device holds the lock only while spawning, so a short
	// Devices call must finish while it is still blocked.
	if err := os.Remove(logPath); err != nil && !os.IsNotExist(err) {
		t.Fatal(err)
	}
	writeADBScript(t, dir, `#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" wait-for-device "*) exec sleep 2 ;;
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf 'SER\tdevice product:x model:FakeModel device:y transport_id:1\n'
    ;;
  *) exit 0 ;;
esac
`)
	waitCtx, cancelWait := context.WithCancel(context.Background())
	waitDone := make(chan error, 1)
	go func() { waitDone <- New("SER").Wait(waitCtx) }()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		b, _ := os.ReadFile(logPath)
		if strings.Contains(string(b), "wait-for-device") {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	startShort := time.Now()
	devices, err := New("").Devices(context.Background())
	shortElapsed := time.Since(startShort)
	if err != nil || len(devices) != 1 {
		t.Fatalf("Devices during Wait: %v, %v", devices, err)
	}
	if shortElapsed > 700*time.Millisecond {
		t.Fatalf("Devices blocked behind wait-for-device: %v", shortElapsed)
	}
	cancelWait()
	select {
	case <-waitDone:
	case <-time.After(2 * time.Second):
		t.Fatal("Wait did not return after context cancel")
	}
}

func TestDevicesFreshDoesNotRestartWhenPresent(t *testing.T) {
	dir := t.TempDir()
	logPath := filepath.Join(dir, "adb.log")
	t.Setenv("FAKE_ADB_LOG", logPath)
	writeADBScript(t, dir, `#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf 'SER\tdevice product:x model:FakeModel device:y transport_id:1\n'
    ;;
  *) exit 0 ;;
esac
`)
	devices, restarted, err := DevicesFresh(context.Background())
	if err != nil {
		t.Fatalf("DevicesFresh: %v", err)
	}
	if restarted || len(devices) != 1 {
		t.Fatalf("restarted=%v devices=%v", restarted, devices)
	}
	b, _ := os.ReadFile(logPath)
	logText := string(b)
	if !strings.Contains(logText, "devices -l") {
		t.Fatalf("missing devices call: %s", logText)
	}
	if strings.Contains(logText, "kill-server") || strings.Contains(logText, "start-server") {
		t.Fatalf("unexpected server restart:\n%s", logText)
	}
}

func TestDeviceTrackerEventsAndCloseReapsChild(t *testing.T) {
	dir := t.TempDir()
	pidPath := filepath.Join(dir, "track.pid")
	t.Setenv("FAKE_ADB_TRACK_PID", pidPath)
	writeADBScript(t, dir, `#!/bin/sh
case " $* " in
  *" track-devices "*)
    echo $$ > "$FAKE_ADB_TRACK_PID"
    printf '000cSER1\tdevice\n'
    while :; do sleep 0.02; done
    ;;
  *) exit 0 ;;
esac
`)
	tracker, err := StartDeviceTracker(context.Background())
	if err != nil {
		t.Fatalf("StartDeviceTracker: %v", err)
	}
	select {
	case devices := <-tracker.Events():
		if len(devices) != 1 || devices[0].Serial != "SER1" || devices[0].State != "device" {
			t.Fatalf("unexpected devices: %#v", devices)
		}
	case <-time.After(2 * time.Second):
		tracker.Close()
		t.Fatal("timed out waiting for track-devices frame")
	}
	deadline := time.Now().Add(time.Second)
	var pid int
	for time.Now().Before(deadline) {
		b, err := os.ReadFile(pidPath)
		if err == nil && strings.TrimSpace(string(b)) != "" {
			pid, _ = strconv.Atoi(strings.TrimSpace(string(b)))
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if pid == 0 {
		tracker.Close()
		t.Fatal("missing tracker pid")
	}
	tracker.Close()
	gone := false
	goneDeadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(goneDeadline) {
		if _, err := os.Stat(fmt.Sprintf("/proc/%d", pid)); os.IsNotExist(err) {
			gone = true
			break
		}
		if runtime.GOOS != "linux" {
			gone = true
			break
		}
		time.Sleep(20 * time.Millisecond)
	}
	if !gone {
		t.Fatalf("tracker process %d survived Close", pid)
	}
}
