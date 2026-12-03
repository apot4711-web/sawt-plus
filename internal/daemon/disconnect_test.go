package daemon

import (
	"testing"
	"time"
)

// TestDisconnectClearsActive covers the web bug where a disconnected device
// stayed in the "active" row for the 3 s active window.
func TestDisconnectClearsActive(t *testing.T) {
	d := newTestDaemon(t)

	d.mu.Lock()
	d.status.LastFrameAt = time.Now()
	d.mu.Unlock()
	if !d.Status().Active {
		t.Fatal("device should be active right after a frame")
	}

	d.Disconnect()

	if got := d.Status(); got.Active {
		t.Error("device is still active after Disconnect")
	}
	if got := d.Status().State; got != StateIdle {
		t.Errorf("state = %q, want %q", got, StateIdle)
	}
}
