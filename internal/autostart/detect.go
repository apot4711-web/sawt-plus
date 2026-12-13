package autostart

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

// Layer is one autostart mechanism.
type Layer string

const (
	LayerSystemd Layer = "systemd"
	LayerOpenRC  Layer = "openrc"
	LayerDinit   Layer = "dinit"
	LayerXDG     Layer = "xdg"
	LayerNone    Layer = "none"
)

// Detection is the result of looking at the environment. Manual is filled
// when no layer can work: a ready-to-paste line for the window manager.
type Detection struct {
	Layer  Layer
	Reason string
	Manual string
}

// probe isolates the environment so detection and the enable/disable flows
// are testable without touching the real user session.
type probe struct {
	goos         string
	getenv       func(string) string
	lookPath     func(string) (string, error)
	run          func(name string, args ...string) error
	pamHasOpenRC func() bool
	configHome   func() (string, error)
}

func defaultProbe() probe {
	return probe{
		goos:   runtime.GOOS,
		getenv: os.Getenv,
		lookPath: func(name string) (string, error) {
			return exec.LookPath(name)
		},
		run:          runQuick,
		pamHasOpenRC: pamHasOpenRC,
		configHome:   os.UserConfigDir,
	}
}

// runQuick runs a short probe command. A missing or wedged user manager must
// not stall `sawt autostart status`.
func runQuick(name string, args ...string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	return exec.CommandContext(ctx, name, args...).Run()
}

// pamHasOpenRC reports whether any PAM service loads pam_openrc. Without it
// OpenRC user services are never started at login, so they are not a usable
// autostart layer.
func pamHasOpenRC() bool {
	files, err := filepath.Glob("/etc/pam.d/*")
	if err != nil {
		return false
	}
	for _, file := range files {
		data, err := os.ReadFile(file)
		if err != nil {
			continue
		}
		if strings.Contains(string(data), "pam_openrc") {
			return true
		}
	}
	return false
}

// detectWith picks one layer, in order: systemd user, OpenRC user services
// (only with pam_openrc), dinit user instance, XDG autostart for a desktop
// that reads it. Otherwise it returns LayerNone plus a startup line.
func detectWith(p probe, binary string) Detection {
	if p.goos != "linux" {
		return Detection{
			Layer:  LayerNone,
			Reason: "desktop autostart is supported on Linux only",
		}
	}

	if _, err := p.lookPath("systemctl"); err == nil {
		if p.run("systemctl", "--user", "show-environment") == nil {
			return Detection{
				Layer:  LayerSystemd,
				Reason: "systemd user manager is reachable",
			}
		}
	}

	openrcReason := ""
	if _, err := p.lookPath("rc-update"); err == nil {
		if p.run("rc-update", "-U", "show") == nil {
			if p.pamHasOpenRC() {
				return Detection{
					Layer:  LayerOpenRC,
					Reason: "OpenRC user services with pam_openrc",
				}
			}
			openrcReason = "OpenRC user services need pam_openrc in the PAM stack"
		}
	}

	if _, err := p.lookPath("dinitctl"); err == nil {
		if p.run("dinitctl", "list") == nil {
			return Detection{
				Layer:  LayerDinit,
				Reason: "dinit user instance is reachable",
			}
		}
	}

	desktop := strings.TrimSpace(p.getenv("XDG_CURRENT_DESKTOP"))
	if desktop != "" && !manualOnlyDesktop(desktop) {
		reason := "XDG autostart for " + desktop
		if openrcReason != "" {
			reason = openrcReason + "; using XDG"
		}
		return Detection{Layer: LayerXDG, Reason: reason}
	}

	reason := "no supported per-user service mechanism and no XDG-capable desktop session"
	if openrcReason != "" {
		reason = openrcReason
	}
	if desktop != "" {
		reason = desktop + " does not read XDG autostart without a session manager"
	}
	return Detection{
		Layer:  LayerNone,
		Reason: reason,
		Manual: manualLine(binary, desktop),
	}
}

// manualOnlyDesktop lists compositors that are known not to read XDG
// autostart on their own. They are used only when no service layer exists.
func manualOnlyDesktop(desktop string) bool {
	switch strings.ToLower(desktop) {
	case "hyprland", "sway", "i3", "river":
		return true
	}
	return false
}

// manualLine returns the line to add to the window manager's startup config.
func manualLine(binary, desktop string) string {
	cmd := manualQuote(binary) + " daemon"
	switch strings.ToLower(desktop) {
	case "hyprland":
		return "exec-once = " + cmd
	case "sway", "i3":
		return "exec " + cmd
	default:
		return cmd
	}
}
