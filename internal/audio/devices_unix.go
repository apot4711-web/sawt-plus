//go:build !windows

package audio

import (
	"context"
	"strings"
)

// ListDevices lists PulseAudio/PipeWire sources. Unix has no separate render
// endpoint to pick: the daemon creates its own source, so this is
// informational and used by `sawt audio` and `sawt doctor`.
func ListDevices() ([]Device, error) {
	out, err := runPactl(context.Background(), "list", "short", "sources")
	if err != nil {
		return nil, err
	}
	var devices []Device
	for _, line := range strings.Split(out, "\n") {
		fields := strings.Split(line, "\t")
		if len(fields) < 5 {
			continue
		}
		// index <TAB> name <TAB> driver <TAB> spec <TAB> state
		state := strings.ToLower(strings.TrimSpace(fields[4]))
		devices = append(devices, Device{
			ID:     strings.TrimSpace(fields[0]),
			Name:   strings.TrimSpace(fields[1]),
			State:  state,
			Active: state == "running",
		})
	}
	return devices, nil
}
