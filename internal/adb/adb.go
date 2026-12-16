// Package adb wraps the Android Debug Bridge for the USB and wireless ADB
// transports, which are first-class alongside Wi-Fi rather than a fallback.
package adb

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
)

// runMu serializes short adb subprocess calls from this process. Discovery,
// the hotplug watcher and auto-connect can otherwise race adb clients at
// startup; concurrent clients can start/restart the local adb server and
// trigger repeated phone authorization prompts. Long-lived processes
// (wait-for-device and the persistent track-devices watcher) only hold the
// lock around spawning, never across their lifetime. Always invoke `adb`
// through PATH (never a second bundled platform-tools copy): mixing adb client
// versions can restart the server and trigger repeated authorization prompts.
var runMu sync.Mutex

type Device struct {
	Serial    string
	State     string
	Model     string
	Product   string
	Device    string
	Transport string
}

type Manager struct {
	Serial string
}

func Available() bool {
	_, err := exec.LookPath("adb")
	return err == nil
}

func New(serial string) *Manager { return &Manager{Serial: serial} }

func (m *Manager) args(extra ...string) []string {
	if m.Serial != "" {
		return append([]string{"-s", m.Serial}, extra...)
	}
	return extra
}

func (m *Manager) run(ctx context.Context, extra ...string) (string, error) {
	return m.runLong(ctx, 30*time.Second, extra...)
}

func (m *Manager) runLong(ctx context.Context, timeout time.Duration, extra ...string) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	cmd := exec.CommandContext(ctx, "adb", m.args(extra...)...)
	hideWindow(cmd)
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	runMu.Lock()
	err := cmd.Run()
	runMu.Unlock()
	if err != nil {
		msg := strings.TrimSpace(stderr.String())
		if msg == "" {
			msg = strings.TrimSpace(stdout.String())
		}
		if msg == "" {
			msg = err.Error()
		}
		return "", fmt.Errorf("adb %s: %s", strings.Join(extra, " "), msg)
	}
	return strings.TrimSpace(stdout.String()), nil
}

func (m *Manager) Devices(ctx context.Context) ([]Device, error) {
	out, err := m.runLong(ctx, 10*time.Second, "devices", "-l")
	if err != nil {
		return nil, err
	}
	var devices []Device
	for _, line := range strings.Split(out, "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "List of devices") || strings.HasPrefix(line, "*") {
			continue
		}
		fields := strings.Fields(line)
		if len(fields) < 2 {
			continue
		}
		d := Device{Serial: fields[0], State: fields[1]}
		for _, f := range fields[2:] {
			key, value, ok := strings.Cut(f, ":")
			if !ok {
				continue
			}
			switch key {
			case "model":
				d.Model = value
			case "product":
				d.Product = value
			case "device":
				d.Device = value
			case "transport_id":
				d.Transport = value
			}
		}
		devices = append(devices, d)
	}
	return devices, nil
}

// Wait blocks until the target device is available. It is a long-lived adb
// client: the serialization lock is only held while spawning it so a wait for
// a missing/old serial cannot stall hotplug or discovery scans.
func (m *Manager) Wait(ctx context.Context) error {
	ctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	cmd := exec.CommandContext(ctx, "adb", m.args("wait-for-device")...)
	hideWindow(cmd)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	runMu.Lock()
	err := cmd.Start()
	runMu.Unlock()
	if err == nil {
		err = cmd.Wait()
	}
	if err != nil {
		msg := strings.TrimSpace(stderr.String())
		if msg == "" {
			msg = err.Error()
		}
		return fmt.Errorf("adb wait-for-device: %s", msg)
	}
	return nil
}

func (m *Manager) Grant(ctx context.Context, pkg string) error {
	perms := []string{"android.permission.RECORD_AUDIO", "android.permission.POST_NOTIFICATIONS"}
	// One `dumpsys package` call covers both permissions; the previous
	// per-permission loop paid two shell round-trips on every reconnect.
	out, _ := m.run(ctx, "shell", "dumpsys", "package", pkg)
	var missing []string
	for _, p := range perms {
		if strings.Contains(out, p+": granted=true") {
			continue
		}
		if _, err := m.run(ctx, "shell", "pm", "grant", pkg, p); err != nil {
			missing = append(missing, p)
		}
	}
	if len(missing) > 0 {
		return fmt.Errorf("could not grant permissions: %s", strings.Join(missing, ", "))
	}
	return nil
}

func (m *Manager) StartApp(ctx context.Context, pkg string) error {
	_, err := m.run(ctx, "shell", "am", "start", "-n", pkg+"/.MainActivity")
	return err
}

// AppRunning reports whether the package has a live process on the device.
// Callers use it to avoid relaunching the UI on every reconnect attempt: an
// `am start` on each retry stacks activities and yanks the user back to the
// app every few seconds.
func (m *Manager) AppRunning(ctx context.Context, pkg string) bool {
	out, err := m.run(ctx, "shell", "pidof", pkg)
	return err == nil && strings.TrimSpace(out) != ""
}

// RestartServer restarts the local adb server. It is the standard remedy for
// a stale server that reports no devices while the phone's USB ADB interface
// is clearly attached. The caller decides when this is safe.
func RestartServer(ctx context.Context) error {
	if _, err := exec.LookPath("adb"); err != nil {
		return errors.New("adb not found")
	}
	runMu.Lock()
	defer runMu.Unlock()
	// Recovery needs a little room even when the caller passed a short scan
	// deadline; it is still bounded so a hung adb cannot stall shutdown.
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	kill := exec.CommandContext(ctx, "adb", "kill-server")
	hideWindow(kill)
	_ = kill.Run()
	cmd := exec.CommandContext(ctx, "adb", "start-server")
	hideWindow(cmd)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		msg := strings.TrimSpace(stderr.String())
		if msg == "" {
			msg = err.Error()
		}
		return fmt.Errorf("adb start-server: %s", msg)
	}
	return nil
}

// USBADBInterfacePresent reports whether a USB interface with the Android ADB
// class triplet (class ff, subclass 42, protocol 01) is present on this host.
// It reads sysfs only, so it works without root and without resolving devices.
func USBADBInterfacePresent() bool {
	classes, err := filepath.Glob("/sys/bus/usb/devices/*/*/bInterfaceClass")
	if err != nil {
		return false
	}
	for _, classPath := range classes {
		if readSysAttr(classPath) != "ff" {
			continue
		}
		dir := filepath.Dir(classPath)
		if readSysAttr(filepath.Join(dir, "bInterfaceSubClass")) == "42" &&
			readSysAttr(filepath.Join(dir, "bInterfaceProtocol")) == "01" {
			return true
		}
	}
	return false
}

func readSysAttr(path string) string {
	data, err := os.ReadFile(path)
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(data))
}

const staleRecoveryInterval = 2 * time.Minute

var staleRecovery struct {
	sync.Mutex
	last time.Time
}

// DevicesFresh lists devices and heals the classic stale-server case: a USB
// ADB interface is attached but `adb devices` is empty. It restarts the local
// adb server once, at most every staleRecoveryInterval, and retries. The
// returned bool reports that a restart was performed.
func DevicesFresh(ctx context.Context) ([]Device, bool, error) {
	m := New("")
	devices, err := m.Devices(ctx)
	if err != nil || len(devices) > 0 || !USBADBInterfacePresent() {
		return devices, false, err
	}
	staleRecovery.Lock()
	if time.Since(staleRecovery.last) < staleRecoveryInterval {
		staleRecovery.Unlock()
		return devices, false, nil
	}
	staleRecovery.last = time.Now()
	staleRecovery.Unlock()
	if err := RestartServer(ctx); err != nil {
		return devices, false, err
	}
	// The caller's scan deadline may already be exhausted by the restart, so
	// give the retry its own short budget.
	retryCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	devices, err = m.Devices(retryCtx)
	return devices, true, err
}

// Forward opens a local TCP port that forwards to the app's abstract socket.
func (m *Manager) Forward(ctx context.Context, remote string) (int, error) {
	if remote == "" {
		remote = "localabstract:sawt-plus"
	}
	out, err := m.run(ctx, "forward", "tcp:0", remote)
	if err != nil {
		return 0, err
	}
	port, err := strconv.Atoi(strings.TrimSpace(out))
	if err != nil {
		return 0, fmt.Errorf("unexpected adb forward output %q", out)
	}
	return port, nil
}

func (m *Manager) RemoveForward(ctx context.Context, port int) {
	_, _ = m.run(ctx, "forward", "--remove", fmt.Sprintf("tcp:%d", port))
}

func (m *Manager) Connect(ctx context.Context, address string) error {
	out, err := m.runLong(ctx, 30*time.Second, "connect", address)
	if err != nil {
		return err
	}
	if strings.Contains(strings.ToLower(out), "failed") || strings.Contains(strings.ToLower(out), "unable") {
		return errors.New(out)
	}
	return nil
}

func (m *Manager) Disconnect(ctx context.Context, address string) error {
	_, err := m.runLong(ctx, 15*time.Second, "disconnect", address)
	return err
}

func (m *Manager) Pair(ctx context.Context, address, code string) error {
	out, err := m.runLong(ctx, 60*time.Second, "pair", address, code)
	if err != nil {
		return err
	}
	if !strings.Contains(strings.ToLower(out), "successfully paired") {
		return errors.New(out)
	}
	return nil
}

var mdnsLine = regexp.MustCompile(`^\s*(\S+)\s+(\S+)`)

func (m *Manager) MDNSServices(ctx context.Context) ([]string, error) {
	out, err := m.runLong(ctx, 10*time.Second, "mdns", "services")
	if err != nil {
		return nil, err
	}
	var services []string
	for _, line := range strings.Split(out, "\n") {
		match := mdnsLine.FindStringSubmatch(line)
		if len(match) == 3 {
			services = append(services, match[1]+" "+match[2])
		}
	}
	return services, nil
}

func Install(ctx context.Context, apk string, serial string) error {
	if _, err := exec.LookPath("adb"); err != nil {
		return errors.New("adb not found")
	}
	args := []string{"install", "-r", "-t", "-g", apk}
	if serial != "" {
		args = append([]string{"-s", serial}, args...)
	}
	ctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	cmd := exec.CommandContext(ctx, "adb", args...)
	hideWindow(cmd)
	runMu.Lock()
	out, err := cmd.CombinedOutput()
	runMu.Unlock()
	if err != nil {
		return fmt.Errorf("adb install: %s", strings.TrimSpace(string(out)))
	}
	return nil
}

// TrackedDevice is one record from `adb track-devices`.
type TrackedDevice struct {
	Serial string
	State  string
}

// ParseTrackPayload parses one track-devices payload: newline-separated
// `SERIAL<TAB>STATE` records.
func ParseTrackPayload(payload []byte) []TrackedDevice {
	var devices []TrackedDevice
	for _, raw := range strings.Split(string(payload), "\n") {
		line := strings.TrimSpace(strings.TrimSuffix(raw, "\r"))
		if line == "" {
			continue
		}
		serial, state, ok := strings.Cut(line, "\t")
		if !ok {
			fields := strings.Fields(line)
			if len(fields) == 0 {
				continue
			}
			serial = fields[0]
			if len(fields) > 1 {
				state = fields[1]
			}
		}
		serial = strings.TrimSpace(serial)
		if serial == "" {
			continue
		}
		devices = append(devices, TrackedDevice{Serial: serial, State: strings.TrimSpace(state)})
	}
	return devices
}

// DeviceTracker is a persistent `adb track-devices` watcher. The stream is
// length-prefixed (4 ASCII hex digits followed by that many payload bytes) and
// emits a frame whenever the device list changes. The child is killed and
// reaped by Close or when the parent context is cancelled.
type DeviceTracker struct {
	events chan []TrackedDevice
	cancel context.CancelFunc
	done   chan struct{}
}

// StartDeviceTracker launches `adb track-devices`. The serialization lock is
// only held around spawning the process, not for its lifetime.
func StartDeviceTracker(ctx context.Context) (*DeviceTracker, error) {
	childCtx, cancel := context.WithCancel(ctx)
	cmd := exec.CommandContext(childCtx, "adb", "track-devices")
	hideWindow(cmd)
	setParentDeathSignal(cmd)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		cancel()
		return nil, fmt.Errorf("adb track-devices: %w", err)
	}
	cmd.Stderr = io.Discard
	runMu.Lock()
	err = cmd.Start()
	runMu.Unlock()
	if err != nil {
		cancel()
		return nil, fmt.Errorf("adb track-devices: %w", err)
	}
	t := &DeviceTracker{
		events: make(chan []TrackedDevice, 4),
		cancel: cancel,
		done:   make(chan struct{}),
	}
	go func() {
		defer close(t.done)
		defer close(t.events)
		defer func() { _ = cmd.Wait() }()
		for {
			var lenBuf [4]byte
			if _, err := io.ReadFull(stdout, lenBuf[:]); err != nil {
				return
			}
			n, err := strconv.ParseUint(string(lenBuf[:]), 16, 32)
			if err != nil || n > 1<<20 {
				return
			}
			payload := make([]byte, n)
			if _, err := io.ReadFull(stdout, payload); err != nil {
				return
			}
			devices := ParseTrackPayload(payload)
			select {
			case t.events <- devices:
			case <-childCtx.Done():
				return
			}
		}
	}()
	return t, nil
}

// Events returns the channel of parsed device-list updates. It is closed when
// the tracker process exits.
func (t *DeviceTracker) Events() <-chan []TrackedDevice { return t.events }

// Close cancels and reaps the tracker process. Safe to call more than once.
func (t *DeviceTracker) Close() {
	if t == nil {
		return
	}
	t.cancel()
	<-t.done
}
