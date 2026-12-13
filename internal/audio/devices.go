package audio

import (
	"fmt"
	"strings"
)

// DefaultDeviceMatch is the render-endpoint name fragment Sawt+ looks for on
// Windows. VB-CABLE exposes its playback side as "CABLE Input"; the recording
// side ("CABLE Output") is what the user selects in other applications.
const DefaultDeviceMatch = "CABLE Input"

// Device is one audio endpoint as reported by the operating system.
type Device struct {
	ID      string `json:"id"`
	Name    string `json:"name"`
	Adapter string `json:"adapter,omitempty"`
	State   string `json:"state"`
	Active  bool   `json:"active"`
}

// DisplayName is the label shown in the CLI and the web UI. Windows already
// composes "CABLE Input (VB-Audio Virtual Cable)", so the adapter is only
// appended when the name does not already contain it.
func (d Device) DisplayName() string {
	name := strings.TrimSpace(d.Name)
	adapter := strings.TrimSpace(d.Adapter)
	if adapter == "" || strings.Contains(strings.ToLower(name), strings.ToLower(adapter)) {
		return name
	}
	if name == "" {
		return adapter
	}
	return name + " (" + adapter + ")"
}

// MatchDevice finds the endpoint whose name contains pattern, ignoring case.
// Active devices win; an inactive match is returned as a fallback so the
// caller can explain why it cannot be used instead of claiming it is missing.
func MatchDevice(devices []Device, pattern string) (Device, bool) {
	pattern = strings.TrimSpace(pattern)
	if pattern == "" {
		pattern = DefaultDeviceMatch
	}
	needle := strings.ToLower(pattern)

	var fallback Device
	var haveFallback bool
	for _, d := range devices {
		if !strings.Contains(strings.ToLower(d.DisplayName()), needle) &&
			!strings.Contains(strings.ToLower(d.Name), needle) {
			continue
		}
		if d.Active {
			return d, true
		}
		if !haveFallback {
			fallback, haveFallback = d, true
		}
	}
	if haveFallback {
		return fallback, true
	}
	return Device{}, false
}

// DeviceNames joins endpoint labels for error messages and diagnostics.
func DeviceNames(devices []Device) string {
	if len(devices) == 0 {
		return "none"
	}
	names := make([]string, 0, len(devices))
	for _, d := range devices {
		names = append(names, d.DisplayName())
	}
	return strings.Join(names, ", ")
}

// MissingDeviceError explains how to obtain the virtual cable. It is shown in
// the daemon status (and therefore the web UI) when a connect attempt finds no
// matching endpoint.
func MissingDeviceError(pattern string, devices []Device) error {
	pattern = strings.TrimSpace(pattern)
	if pattern == "" {
		pattern = DefaultDeviceMatch
	}
	if len(devices) == 0 {
		return fmt.Errorf("no audio playback devices found; install VB-CABLE from https://www.vb-cable.com and reboot the computer")
	}
	return fmt.Errorf("VB-CABLE not found: no playback device matches %q; install VB-CABLE from https://www.vb-cable.com and reboot the computer (found: %s)",
		pattern, DeviceNames(devices))
}
