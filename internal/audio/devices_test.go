package audio

import (
	"strings"
	"testing"
)

func TestDeviceDisplayName(t *testing.T) {
	cases := []struct {
		name   string
		device Device
		want   string
	}{
		{"appends adapter", Device{Name: "Speakers", Adapter: "Realtek Audio"}, "Speakers (Realtek Audio)"},
		{"does not repeat adapter", Device{Name: "CABLE Input (VB-Audio Virtual Cable)", Adapter: "VB-Audio Virtual Cable"}, "CABLE Input (VB-Audio Virtual Cable)"},
		{"adapter only", Device{Adapter: "VB-Audio Virtual Cable"}, "VB-Audio Virtual Cable"},
		{"trims spaces", Device{Name: "  Line Out  ", Adapter: "  "}, "Line Out"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := tc.device.DisplayName(); got != tc.want {
				t.Fatalf("DisplayName() = %q, want %q", got, tc.want)
			}
		})
	}
}

func TestMatchDevice(t *testing.T) {
	devices := []Device{
		{ID: "1", Name: "Speakers", Adapter: "Realtek Audio", State: "active", Active: true},
		{ID: "2", Name: "CABLE Input", Adapter: "VB-Audio Virtual Cable", State: "disabled"},
		{ID: "3", Name: "CABLE Input", Adapter: "VB-Audio Virtual Cable", State: "active", Active: true},
	}

	t.Run("matches case-insensitively and prefers active", func(t *testing.T) {
		got, ok := MatchDevice(devices, "cable input")
		if !ok {
			t.Fatal("expected a match")
		}
		if got.ID != "3" {
			t.Fatalf("matched device %q, want the active one (3)", got.ID)
		}
	})

	t.Run("falls back to an inactive match", func(t *testing.T) {
		got, ok := MatchDevice(devices[1:2], "CABLE Input")
		if !ok {
			t.Fatal("expected the inactive device to be returned")
		}
		if got.Active {
			t.Fatal("expected an inactive device")
		}
	})

	t.Run("empty pattern uses the default", func(t *testing.T) {
		got, ok := MatchDevice(devices, "  ")
		if !ok || got.ID != "3" {
			t.Fatalf("default match = %+v, %v", got, ok)
		}
	})

	t.Run("no match", func(t *testing.T) {
		if _, ok := MatchDevice(devices, "CABLE Output"); ok {
			t.Fatal("did not expect a match")
		}
	})
}

func TestMissingDeviceError(t *testing.T) {
	err := MissingDeviceError("", []Device{
		{Name: "Speakers", Adapter: "Realtek Audio"},
		{Name: "CABLE Input", Adapter: "VB-Audio Virtual Cable"},
	})
	msg := err.Error()
	for _, want := range []string{"VB-CABLE not found", "CABLE Input", "vb-cable.com", "Speakers (Realtek Audio)"} {
		if !strings.Contains(msg, want) {
			t.Errorf("error %q does not mention %q", msg, want)
		}
	}

	empty := MissingDeviceError("CABLE Input", nil)
	if !strings.Contains(empty.Error(), "no audio playback devices") {
		t.Errorf("empty error %q should say no devices were found", empty)
	}
}

func TestDeviceNames(t *testing.T) {
	if got := DeviceNames(nil); got != "none" {
		t.Fatalf("DeviceNames(nil) = %q", got)
	}
	got := DeviceNames([]Device{{Name: "A"}, {Name: "B", Adapter: "C"}})
	if got != "A, B (C)" {
		t.Fatalf("DeviceNames() = %q", got)
	}
}
