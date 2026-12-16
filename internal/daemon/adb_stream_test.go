package daemon

import (
	"bufio"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/apot4711-web/sawt-plus/internal/config"
)

const goRetryFakeADB = `#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" track-devices "*)
    while :; do sleep 0.05; done
    ;;
  *" wait-for-device "*)
    while [ ! -f "$FAKE_ADB_STATE" ]; do sleep 0.05; done
    exit 0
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

type retryTCPServer struct {
	port      int
	available atomic.Bool
	stop      chan struct{}
	ln        net.Listener
	done      chan struct{}
}

func startRetryTCPServer(t *testing.T) *retryTCPServer {
	t.Helper()
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("listen: %v", err)
	}
	s := &retryTCPServer{
		port: ln.Addr().(*net.TCPAddr).Port,
		stop: make(chan struct{}),
		ln:   ln,
		done: make(chan struct{}),
	}
	go func() {
		defer close(s.done)
		for {
			conn, err := ln.Accept()
			if err != nil {
				return
			}
			go s.handle(conn)
		}
	}()
	t.Cleanup(s.Close)
	return s
}

func (s *retryTCPServer) handle(conn net.Conn) {
	defer conn.Close()
	_ = conn.SetReadDeadline(time.Now().Add(200 * time.Millisecond))
	reader := bufio.NewReader(conn)
	_, _ = reader.ReadString('\n')
	if !s.available.Load() {
		return
	}
	_ = conn.SetWriteDeadline(time.Now().Add(time.Second))
	if _, err := conn.Write(make([]byte, 1920)); err != nil {
		return
	}
	_ = conn.SetReadDeadline(time.Now().Add(50 * time.Millisecond))
	buf := make([]byte, 64)
	for {
		select {
		case <-s.stop:
			return
		default:
		}
		if _, err := reader.Read(buf); err != nil {
			if ne, ok := err.(net.Error); ok && ne.Timeout() {
				continue
			}
			return
		}
	}
}

func (s *retryTCPServer) Close() {
	select {
	case <-s.stop:
		return
	default:
		close(s.stop)
	}
	_ = s.ln.Close()
	<-s.done
}

func adbStreamTestConfig(source string) *config.Config {
	cfg := config.Default()
	cfg.Audio.SourceName = source
	cfg.Daemon.AutoConnect = false
	cfg.Daemon.AutoTransport = config.AutoTransportUSB
	cfg.Daemon.LaunchApp = true
	cfg.Daemon.Reconnect = true
	cfg.Devices = []config.DeviceEntry{{
		ID: "paired", Name: "Phone", Address: "192.168.1.5:8765", Token: "tok",
	}}
	return cfg
}

func daemonLogCountPrefix(d *Daemon, prefix string) int {
	count := 0
	for _, entry := range d.Logs() {
		if strings.HasPrefix(entry.Message, prefix) {
			count++
		}
	}
	return count
}

func setupGoRetryEnv(t *testing.T, state string) (logPath, statePath string) {
	t.Helper()
	writeDaemonADBScript(t, goRetryFakeADB)
	dir := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", dir)
	logPath = filepath.Join(dir, "adb.log")
	statePath = filepath.Join(dir, "state")
	if err := os.WriteFile(statePath, []byte(state), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("FAKE_ADB_LOG", logPath)
	t.Setenv("FAKE_ADB_STATE", statePath)
	return logPath, statePath
}

func newStreamTestDaemon(t *testing.T, cfg *config.Config) *Daemon {
	t.Helper()
	d := New(cfg)
	d.mu.Lock()
	d.source = &fakeSource{}
	d.mu.Unlock()
	t.Cleanup(d.Shutdown)
	return d
}

func TestADBServiceNotReadyRetriesWithoutStormAndPicksUp(t *testing.T) {
	logPath, _ := setupGoRetryEnv(t, "SERGO\n")
	server := startRetryTCPServer(t)
	t.Setenv("FAKE_ADB_PORT", fmt.Sprintf("%d", server.port))
	d := newStreamTestDaemon(t, adbStreamTestConfig("sawt-go-test-retry"))
	if err := d.StartStream("adb:SERGO"); err != nil {
		t.Fatal(err)
	}
	if !waitFor(t, 2*time.Second, func() bool {
		return daemonLogCountPrefix(d, "adb: adb stream:") >= 1
	}) {
		t.Fatalf("service-not-ready error not logged: %v", d.logsForTest())
	}

	time.Sleep(2500 * time.Millisecond)
	if got := countLogSubstring(logPath, "wait-for-device"); got != 1 {
		t.Fatalf("wait-for-device calls = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "dumpsys package"); got != 1 {
		t.Fatalf("dumpsys calls = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "shell pidof"); got != 1 {
		t.Fatalf("pidof calls = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "forward tcp:0"); got != 1 {
		t.Fatalf("forward calls = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "forward --remove"); got != 0 {
		t.Fatalf("forward --remove calls = %d, want 0", got)
	}
	if got := daemonLogCountPrefix(d, "adb: adb stream:"); got != 1 {
		t.Fatalf("error log storm while service stopped: %d logs: %v", got, d.logsForTest())
	}

	server.available.Store(true)
	tAvail := time.Now()
	if !waitFor(t, 2*time.Second, func() bool { return d.Status().Frames >= 1 }) {
		t.Fatalf("did not pick up once service started: %v", d.logsForTest())
	}
	if elapsed := time.Since(tAvail); elapsed >= 2*time.Second {
		t.Fatalf("pickup after service start took %v", elapsed)
	}
	if !waitFor(t, time.Second, func() bool { return d.Status().State == StateStreaming }) {
		t.Fatalf("state = %v, want streaming", d.Status().State)
	}
	if got := countLogSubstring(logPath, "forward tcp:0"); got != 1 {
		t.Fatalf("forward calls after pickup = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "dumpsys package"); got != 1 {
		t.Fatalf("dumpsys calls after pickup = %d, want 1", got)
	}

	d.Disconnect()
	if !waitFor(t, 2*time.Second, func() bool {
		return countLogSubstring(logPath, "forward --remove") >= 1
	}) {
		t.Fatalf("forward not removed on cancel: %v", d.logsForTest())
	}
	d.Shutdown()
	if got := countLogSubstring(logPath, "forward --remove"); got != 1 {
		t.Fatalf("forward --remove calls = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "forward tcp:0"); got != 1 {
		t.Fatalf("forward setup calls = %d, want 1", got)
	}
}

func TestADBServiceNotReadyShutdownRemovesForward(t *testing.T) {
	logPath, _ := setupGoRetryEnv(t, "SERGO\n")
	server := startRetryTCPServer(t)
	t.Setenv("FAKE_ADB_PORT", fmt.Sprintf("%d", server.port))
	d := newStreamTestDaemon(t, adbStreamTestConfig("sawt-go-test-retry-shutdown"))
	if err := d.StartStream("adb:SERGO"); err != nil {
		t.Fatal(err)
	}
	if !waitFor(t, 2*time.Second, func() bool {
		return daemonLogCountPrefix(d, "adb: adb stream:") >= 1
	}) {
		t.Fatalf("service-not-ready error not logged: %v", d.logsForTest())
	}
	if got := countLogSubstring(logPath, "forward tcp:0"); got != 1 {
		t.Fatalf("forward calls = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "forward --remove"); got != 0 {
		t.Fatalf("forward --remove calls = %d, want 0", got)
	}
	d.Shutdown()
	if got := countLogSubstring(logPath, "forward --remove"); got != 1 {
		t.Fatalf("forward --remove calls = %d, want 1", got)
	}
}

func TestADBDeviceAbsentBreaksToWaitForDeviceWithoutBusyLoop(t *testing.T) {
	logPath, statePath := setupGoRetryEnv(t, "SERGO\n")
	server := startRetryTCPServer(t)
	t.Setenv("FAKE_ADB_PORT", fmt.Sprintf("%d", server.port))
	d := newStreamTestDaemon(t, adbStreamTestConfig("sawt-go-test-retry-absent"))
	if err := d.StartStream("adb:SERGO"); err != nil {
		t.Fatal(err)
	}
	if !waitFor(t, 2*time.Second, func() bool {
		return daemonLogCountPrefix(d, "adb: adb stream:") >= 1
	}) {
		t.Fatalf("service-not-ready error not logged: %v", d.logsForTest())
	}
	if got := countLogSubstring(logPath, "forward tcp:0"); got != 1 {
		t.Fatalf("forward calls = %d, want 1", got)
	}

	if err := os.Remove(statePath); err != nil {
		t.Fatal(err)
	}
	if !waitFor(t, 9*time.Second, func() bool {
		return countLogSubstring(logPath, "wait-for-device") >= 2
	}) {
		t.Fatalf("outer wait-for-device did not run: %v", d.logsForTest())
	}
	if !waitFor(t, 2*time.Second, func() bool {
		return countLogSubstring(logPath, "forward --remove") >= 1
	}) {
		t.Fatalf("forward not removed when device disappeared: %v", d.logsForTest())
	}
	waits := countLogSubstring(logPath, "wait-for-device")
	time.Sleep(1500 * time.Millisecond)
	if got := countLogSubstring(logPath, "wait-for-device"); got != waits {
		t.Fatalf("wait-for-device looped instead of blocking: %d -> %d", waits, got)
	}
	if got := countLogSubstring(logPath, "forward tcp:0"); got != 1 {
		t.Fatalf("forward setup calls while absent = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "dumpsys package"); got != 1 {
		t.Fatalf("dumpsys calls while absent = %d, want 1", got)
	}
	if got := countLogSubstring(logPath, "shell pidof"); got != 1 {
		t.Fatalf("pidof calls while absent = %d, want 1", got)
	}

	if err := os.WriteFile(statePath, []byte("SERGO\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if !waitFor(t, 4*time.Second, func() bool {
		return countLogSubstring(logPath, "forward tcp:0") >= 2
	}) {
		t.Fatalf("setup did not re-run after device returned: %v", d.logsForTest())
	}
	d.Shutdown()
	if !waitFor(t, 2*time.Second, func() bool {
		return countLogSubstring(logPath, "forward --remove") >= 2
	}) {
		t.Fatalf("second forward not removed on shutdown: %v", d.logsForTest())
	}
}
