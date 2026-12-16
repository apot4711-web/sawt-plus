package daemon

import (
	"context"
	"sort"
	"time"

	"github.com/apot4711-web/sawt-plus/internal/adb"
	"github.com/apot4711-web/sawt-plus/internal/config"
)

// adbHotplugInterval is the fallback poll interval for `adb devices` when the
// persistent `adb track-devices` watcher is unavailable or exits. Normal
// operation is event-driven: the tracker blocks on the adb stream and triggers
// an immediate rescan on any device-list change, without periodic polling.
// Only appearance transitions (absent -> present) can trigger an auto-connect,
// so the baseline must stay correct even while a stream is active; otherwise a
// phone plugged in mid-stream would look "new" later and connect unexpectedly.
const adbHotplugInterval = 3 * time.Second

// adbHotplugInitialDelay lets explicit startup auto-connect/stream selection
// settle before the watcher's first scan (the old watcher waited a full 3 s
// poll before its first scan).
const adbHotplugInitialDelay = 150 * time.Millisecond

// adbHotplugTakeoverInterval is how often the event-driven watcher re-checks
// an already-attached USB cable for the "USB preferred" takeover of a failed
// Wi-Fi stream. It uses the cached device list and spawns no adb command.
const adbHotplugTakeoverInterval = time.Second

// startADBHotplug launches the USB hotplug watcher. It is a silent no-op
// when adb is not installed. The watcher is tied to the daemon's lifetime:
// Shutdown cancels its context and waits for it via d.wg.
func (d *Daemon) startADBHotplug() {
	if !adb.Available() {
		return
	}
	d.wg.Add(1)
	go d.adbHotplugLoop(d.baseCtx)
}

// adbHotplugLoop watches `adb devices` and auto-connects a previously-paired
// phone the moment it is plugged in over USB.
//
// Rules:
//   - Only appearance transitions (absent -> present) trigger a connect, and
//     only while the daemon is idle (StateIdle). An active stream — any
//     transport — is never interrupted or switched mid-stream. In
//     particular, an explicit Disconnect is respected: the still-plugged
//     phone does not reconnect until it is unplugged and plugged in again.
//   - Eligibility is decided by pairedADBTarget: unknown serials and
//     ambiguous setups (no paired device, or several) are never connected.
//   - Honors cfg.Daemon.AutoConnect, re-read every poll, so it can be
//     toggled at runtime just like StartAutoConnect.
//   - Connection failures are handled by adbLoop's existing backoff/retry;
//     the watcher fires once per appearance and then goes back to watching.
//   - Unplug teardown needs no new code: streamADB's read failure ends the
//     stream, adbLoop backs off and parks in `adb wait-for-device` until
//     the phone returns or the stream is cancelled.
//   - If several eligible phones appear in the same poll, the first serial
//     in sorted order wins; the rest are ignored until unplug/replug.
func (d *Daemon) adbHotplugLoop(ctx context.Context) {
	defer d.wg.Done()
	seen := make(map[string]bool)

	select {
	case <-ctx.Done():
		return
	case <-time.After(adbHotplugInitialDelay):
	}
	// Initial baseline scan: devices already attached at startup are treated
	// exactly like the old first poll, just much sooner. It must complete a
	// serialized short `adb devices` call before the persistent tracker is
	// spawned, so the local adb server is bootstrapped without racing two adb
	// clients at startup.
	present := d.adbHotplugScan(ctx, seen)
	if ctx.Err() != nil {
		return
	}
	trackerCtx, cancelTracker := context.WithCancel(ctx)
	defer cancelTracker()
	tracker, _ := adb.StartDeviceTracker(trackerCtx)
	defer func() { tracker.Close() }()
	fallback := time.NewTimer(adbHotplugInterval)
	defer fallback.Stop()
	takeover := time.NewTicker(adbHotplugTakeoverInterval)
	defer takeover.Stop()
	for {
		var events <-chan []adb.TrackedDevice
		if tracker != nil {
			events = tracker.Events()
		}
		var fallbackCh <-chan time.Time
		if tracker == nil {
			fallbackCh = fallback.C
		}
		var takeoverCh <-chan time.Time
		if tracker != nil {
			takeoverCh = takeover.C
		}
		select {
		case <-ctx.Done():
			return
		case <-takeoverCh:
			// With the USB preference, take over an idle or failed stream
			// when a cable is attached. This covers "Wi-Fi died while the
			// cable was already plugged in" without interrupting an active
			// stream and without spawning periodic adb polls.
			cfg := d.Config()
			if cfg.Daemon.AutoConnect &&
				cfg.Daemon.AutoTransport == config.AutoTransportUSB &&
				len(present) > 0 {
				d.takeOverUSB(present[0])
			}
		case _, ok := <-events:
			closed := !ok
			// Coalesce a burst of updates into one scan.
			for draining := !closed; draining; {
				select {
				case _, ok = <-events:
					if !ok {
						closed = true
						draining = false
					}
				default:
					draining = false
				}
			}
			present = d.adbHotplugScan(ctx, seen)
			if closed {
				tracker.Close()
				tracker = nil
				resetTimer(fallback, adbHotplugInterval)
			}
		case <-fallbackCh:
			present = d.adbHotplugScan(ctx, seen)
			fallback.Reset(adbHotplugInterval)
		}
	}
}

func resetTimer(t *time.Timer, d time.Duration) {
	if !t.Stop() {
		select {
		case <-t.C:
		default:
		}
	}
	t.Reset(d)
}

// freshHotplugSerials returns serials that were not present in the previous
// scan and updates seen to the current set.
func freshHotplugSerials(seen map[string]bool, present []string) []string {
	var fresh []string
	for _, serial := range present {
		if !seen[serial] {
			fresh = append(fresh, serial)
		}
	}
	for serial := range seen {
		delete(seen, serial)
	}
	for _, serial := range present {
		seen[serial] = true
	}
	return fresh
}

func (d *Daemon) adbHotplugScan(ctx context.Context, seen map[string]bool) []string {
	present := d.adbHotplugSerials(ctx)
	fresh := freshHotplugSerials(seen, present)
	if !d.Config().Daemon.AutoConnect {
		return present
	}
	if d.Config().Daemon.AutoTransport == config.AutoTransportWiFi {
		return present
	}
	if len(fresh) > 0 {
		// A new physical cable event clears an earlier explicit
		// Disconnect; keeping the cable in must not.
		d.mu.Lock()
		d.userDisconnected = false
		d.mu.Unlock()
	}
	if d.Status().State == StateIdle {
		for _, serial := range fresh {
			target, ok := d.hotplugTarget(serial)
			if !ok {
				continue
			}
			d.Log("info", "USB device %s attached; auto-connecting", serial)
			if err := d.StartStream(target); err != nil {
				d.Log("warn", "adb hotplug auto-connect: %v", err)
			}
			break
		}
	}
	if d.Config().Daemon.AutoTransport == config.AutoTransportUSB && len(present) > 0 {
		d.takeOverUSB(present[0])
	}
	return present
}

// takeOverUSB switches to a USB/ADB target when the USB preference is on, the
// stream is idle or failed, and the same cable is not already the target. An
// explicit user Disconnect is respected until the cable is replugged.
func (d *Daemon) takeOverUSB(serial string) {
	d.mu.RLock()
	userOff := d.userDisconnected
	last := d.lastTarget
	state := d.status.State
	d.mu.RUnlock()
	if userOff || serial == "" || last == "adb:"+serial {
		return
	}
	if state != StateIdle && state != StateError {
		return
	}
	d.Log("info", "USB preferred: switching to %s", serial)
	if err := d.StartStream("adb:" + serial); err != nil {
		d.Log("warn", "USB switch: %v", err)
	}
}

// adbHotplugSerials returns the sorted serials of attached USB devices in
// "device" (authorized) state. Unauthorized or offline devices are ignored:
// the daemon must never auto-connect a phone the user has not authorized
// for USB debugging on this PC.
func (d *Daemon) adbHotplugSerials(ctx context.Context) []string {
	var out []string
	for _, dev := range d.adbDevices(ctx) {
		if dev.Host == "" {
			continue
		}
		out = append(out, dev.Host)
	}
	sort.Strings(out)
	return out
}

// hotplugTarget applies Daemon.AutoTransport to a freshly attached serial.
// "usb" trusts any authorized cable (the phone accepts adbd's UID without a
// pairing token); "auto" keeps the historical rule that only a known phone is
// eligible.
func (d *Daemon) hotplugTarget(serial string) (string, bool) {
	if d.Config().Daemon.AutoTransport == config.AutoTransportUSB {
		return "adb:" + serial, true
	}
	return d.pairedADBTarget(serial)
}

// pairedADBTarget maps an attached USB serial to a stream target eligible
// for hotplug auto-connect. A serial is eligible only if it belongs to a
// previously-paired phone:
//
//  1. A saved device entry with address "adb:<serial>" and a non-empty
//     token (explicit per-device record) wins.
//  2. Otherwise, exactly one paired device exists in the config: the ADB
//     credential is then that device's token — the same rule manual
//     `sawt adb run` follows (see adbToken). The phone itself verifies the
//     TOKEN handshake before any audio flows, so a never-paired phone can
//     never complete the connection: its AdbServer rejects a token it was
//     never paired with.
//
// With zero paired devices, or several (ambiguous — the serial cannot be
// matched to one of them), ok is false and nothing is auto-connected. The
// user pairs or picks explicitly, exactly as with `sawt adb run`.
func (d *Daemon) pairedADBTarget(serial string) (target string, ok bool) {
	if serial == "" {
		return "", false
	}
	want := "adb:" + serial
	d.cfgMu.RLock()
	defer d.cfgMu.RUnlock()
	paired := 0
	for _, dev := range d.cfg.Devices {
		if dev.Token == "" {
			continue
		}
		paired++
		if dev.Address == want {
			return want, true
		}
	}
	if paired == 1 {
		return want, true
	}
	return "", false
}
