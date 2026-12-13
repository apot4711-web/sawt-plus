package autostart

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// fakeProbe builds a probe with no service manager and a KDE desktop unless
// the test overrides a field.
func fakeProbe(t *testing.T) probe {
	t.Helper()
	dir := t.TempDir()
	return probe{
		goos: "linux",
		getenv: func(key string) string {
			if key == "XDG_CURRENT_DESKTOP" {
				return "KDE"
			}
			return ""
		},
		lookPath:     func(string) (string, error) { return "", exec.ErrNotFound },
		run:          func(string, ...string) error { return nil },
		pamHasOpenRC: func() bool { return false },
		configHome:   func() (string, error) { return dir, nil },
	}
}

func TestStatusDisabledByDefault(t *testing.T) {
	p := fakeProbe(t)
	st, err := statusWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if st.Enabled {
		t.Fatal("autostart should be disabled by default")
	}
	if st.Detected != LayerXDG {
		t.Fatalf("detected = %q, want xdg", st.Detected)
	}
	want := filepath.Join(p.mustConfig(t), "autostart", FileName)
	if st.Path != want {
		t.Fatalf("path = %q, want %q", st.Path, want)
	}
}

func TestEnableDisableXDG(t *testing.T) {
	p := fakeProbe(t)
	dir := p.mustConfig(t)
	other := filepath.Join(dir, "autostart", "other.desktop")
	if err := os.MkdirAll(filepath.Dir(other), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(other, []byte("[Desktop Entry]\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	st, err := enableWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || st.Layer != LayerXDG {
		t.Fatalf("state = %+v, want enabled xdg", st)
	}
	data, err := os.ReadFile(filepath.Join(dir, "autostart", FileName))
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	for _, want := range []string{"[Desktop Entry]", "Type=Application", "NoDisplay=true", "Exec=", "daemon", "TryExec="} {
		if !strings.Contains(text, want) {
			t.Fatalf("entry missing %q:\n%s", want, text)
		}
	}
	if strings.Contains(text, "X-GNOME-Autostart-enabled") {
		t.Fatalf("X-GNOME-Autostart-enabled is not processed by any implementation and must be gone:\n%s", text)
	}

	st, err = statusWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || !st.UpToDate || st.Layer != LayerXDG {
		t.Fatalf("status = %+v, want enabled, up to date, xdg", st)
	}

	if err := disableWith(p); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(dir, "autostart", FileName)); !os.IsNotExist(err) {
		t.Fatalf("entry still exists after Disable: %v", err)
	}
	if _, err := os.Stat(other); err != nil {
		t.Fatalf("Disable touched an unrelated entry: %v", err)
	}
	st, err = statusWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if st.Enabled {
		t.Fatalf("status after Disable = %+v, want disabled", st)
	}
}

func TestStatusDetectsMovedBinary(t *testing.T) {
	p := fakeProbe(t)
	path := filepath.Join(p.mustConfig(t), "autostart", FileName)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, Render("/opt/old/sawt"), 0o644); err != nil {
		t.Fatal(err)
	}
	st, err := statusWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || st.UpToDate {
		t.Fatalf("status = %+v, want enabled and outdated", st)
	}
	if _, err := enableWith(p); err != nil {
		t.Fatal(err)
	}
	st, err = statusWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if !st.UpToDate {
		t.Fatalf("status after re-enable = %+v, want up to date", st)
	}
}

func TestSystemdLayer(t *testing.T) {
	p := fakeProbe(t)
	p.lookPath = func(name string) (string, error) {
		if name == "systemctl" {
			return "/usr/bin/systemctl", nil
		}
		return "", exec.ErrNotFound
	}
	p.run = func(name string, args ...string) error {
		if name == "systemctl" && len(args) == 3 && args[1] == "enable" {
			unit, _ := systemdUnitPath(p)
			wants, _ := systemdWantsPath(p)
			if err := os.MkdirAll(filepath.Dir(wants), 0o755); err != nil {
				return err
			}
			return os.Symlink(unit, wants)
		}
		return nil
	}

	det := detectWith(p, "/usr/bin/sawt")
	if det.Layer != LayerSystemd {
		t.Fatalf("detected = %q, want systemd", det.Layer)
	}
	st, err := enableWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || st.Layer != LayerSystemd || !st.UpToDate {
		t.Fatalf("state = %+v", st)
	}
	unit, _ := systemdUnitPath(p)
	data, err := os.ReadFile(unit)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), "ExecStart=") || !strings.Contains(string(data), " daemon\n") {
		t.Fatalf("unit does not run the daemon in the foreground:\n%s", data)
	}
	if strings.Contains(string(data), "web --no-open") {
		t.Fatalf("systemd unit must not detach via `web --no-open`:\n%s", data)
	}

	if err := disableWith(p); err != nil {
		t.Fatal(err)
	}
	if exists(unit) {
		t.Fatal("unit still exists after disable")
	}
}

func TestOpenRCNeedsPAM(t *testing.T) {
	p := fakeProbe(t)
	p.lookPath = func(name string) (string, error) {
		if name == "rc-update" || name == "rc-service" {
			return "/sbin/" + name, nil
		}
		return "", exec.ErrNotFound
	}
	p.run = func(name string, args ...string) error {
		if name == "rc-update" && len(args) == 4 && args[0] == "-U" && args[1] == "add" {
			script, _ := openRCScriptPath(p)
			link, _ := openRCRunlevelPath(p)
			if err := os.MkdirAll(filepath.Dir(link), 0o755); err != nil {
				return err
			}
			return os.Symlink(script, link)
		}
		return nil
	}

	det := detectWith(p, "/usr/bin/sawt")
	if det.Layer != LayerXDG {
		t.Fatalf("without pam_openrc detected = %q, want xdg", det.Layer)
	}
	if !strings.Contains(det.Reason, "pam_openrc") {
		t.Fatalf("reason should explain the missing PAM module: %q", det.Reason)
	}

	p.pamHasOpenRC = func() bool { return true }
	det = detectWith(p, "/usr/bin/sawt")
	if det.Layer != LayerOpenRC {
		t.Fatalf("with pam_openrc detected = %q, want openrc", det.Layer)
	}
	st, err := enableWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || st.Layer != LayerOpenRC {
		t.Fatalf("state = %+v", st)
	}
	script, _ := openRCScriptPath(p)
	data, err := os.ReadFile(script)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(string(data), "#!/sbin/openrc-run") || !strings.Contains(string(data), "command_background") {
		t.Fatalf("unexpected OpenRC script:\n%s", data)
	}
}

func TestDinitLayer(t *testing.T) {
	p := fakeProbe(t)
	p.lookPath = func(name string) (string, error) {
		if name == "dinitctl" {
			return "/usr/bin/dinitctl", nil
		}
		return "", exec.ErrNotFound
	}
	p.run = func(name string, args ...string) error {
		if name == "dinitctl" && len(args) == 2 && args[0] == "enable" {
			service, _ := dinitServicePath(p)
			link, _ := dinitBootPath(p)
			if err := os.MkdirAll(filepath.Dir(link), 0o755); err != nil {
				return err
			}
			return os.Symlink(service, link)
		}
		return nil
	}
	det := detectWith(p, "/usr/bin/sawt")
	if det.Layer != LayerDinit {
		t.Fatalf("detected = %q, want dinit", det.Layer)
	}
	st, err := enableWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || st.Layer != LayerDinit {
		t.Fatalf("state = %+v", st)
	}
	service, _ := dinitServicePath(p)
	data, err := os.ReadFile(service)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), "type = process") || !strings.Contains(string(data), "restart = on-failure") {
		t.Fatalf("unexpected dinit service:\n%s", data)
	}
}

func TestNoLayerGivesManualLine(t *testing.T) {
	p := fakeProbe(t)
	p.getenv = func(key string) string {
		if key == "XDG_CURRENT_DESKTOP" {
			return "Hyprland"
		}
		return ""
	}
	det := detectWith(p, "/usr/bin/sawt")
	if det.Layer != LayerNone {
		t.Fatalf("detected = %q, want none", det.Layer)
	}
	if !strings.HasPrefix(det.Manual, "exec-once = ") {
		t.Fatalf("manual = %q, want a Hyprland exec-once line", det.Manual)
	}
	st, err := enableWith(p)
	if err != nil {
		t.Fatal(err)
	}
	if st.Enabled {
		t.Fatalf("nothing should be enabled: %+v", st)
	}
	if st.Manual == "" {
		t.Fatal("manual line missing from state")
	}
	paths, _ := allPaths(p)
	for _, path := range paths {
		if exists(path) {
			t.Fatalf("unexpected file written: %s", path)
		}
	}
}

func TestDetectionPrefersSystemd(t *testing.T) {
	p := fakeProbe(t)
	p.lookPath = func(name string) (string, error) {
		switch name {
		case "systemctl", "rc-update", "dinitctl":
			return "/usr/bin/" + name, nil
		}
		return "", exec.ErrNotFound
	}
	p.pamHasOpenRC = func() bool { return true }
	if det := detectWith(p, "/usr/bin/sawt"); det.Layer != LayerSystemd {
		t.Fatalf("detected = %q, want systemd first", det.Layer)
	}
}

func TestStatusReportsOrphans(t *testing.T) {
	p := fakeProbe(t)
	// XDG entry plus a systemd unit+link: two layers on disk.
	xdg := filepath.Join(p.mustConfig(t), "autostart", FileName)
	if err := os.MkdirAll(filepath.Dir(xdg), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(xdg, Render("/usr/bin/sawt"), 0o644); err != nil {
		t.Fatal(err)
	}
	unit, _ := systemdUnitPath(p)
	wants, _ := systemdWantsPath(p)
	if err := os.MkdirAll(filepath.Dir(wants), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(unit, RenderSystemd("/usr/bin/sawt"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(unit, wants); err != nil {
		t.Fatal(err)
	}

	// Detected layer is XDG in this probe, so systemd is the orphan.
	st, err := statusWith(p)
	if err != nil {
		t.Fatal(err)
	}
	var enabled []Layer
	for _, l := range st.Layers {
		if l.Enabled {
			enabled = append(enabled, l.Layer)
		}
	}
	if len(enabled) != 2 {
		t.Fatalf("enabled layers = %v, want both", enabled)
	}
	if st.Layer != LayerXDG {
		t.Fatalf("preferred layer = %q, want xdg", st.Layer)
	}
}

func TestDisableRemovesEveryLayer(t *testing.T) {
	p := fakeProbe(t)
	unit, _ := systemdUnitPath(p)
	wants, _ := systemdWantsPath(p)
	script, _ := openRCScriptPath(p)
	runlevel, _ := openRCRunlevelPath(p)
	service, _ := dinitServicePath(p)
	boot, _ := dinitBootPath(p)
	xdg := filepath.Join(p.mustConfig(t), "autostart", FileName)
	for _, path := range []string{unit, wants, script, runlevel, service, boot, xdg} {
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := disableWith(p); err != nil {
		t.Fatal(err)
	}
	for _, path := range []string{unit, wants, script, runlevel, service, boot, xdg} {
		if exists(path) {
			t.Fatalf("%s still exists", path)
		}
	}
}

func TestRenderFormats(t *testing.T) {
	xdg := string(Render("/tmp/a b/$x%/sawt"))
	if strings.Contains(xdg, "X-GNOME-Autostart-enabled") {
		t.Fatal("X-GNOME-Autostart-enabled must not be rendered")
	}
	if !strings.Contains(xdg, `Exec="/tmp/a b/\$x%%/sawt" daemon`) {
		t.Fatalf("XDG Exec line not quoted as expected:\n%s", xdg)
	}

	systemd := string(RenderSystemd("/tmp/a b/sawt"))
	for _, want := range []string{
		"ExecStart=\"/tmp/a b/sawt\" daemon",
		"WantedBy=default.target",
		"After=pipewire.service",
		"Restart=on-failure",
		"StartLimitBurst=3",
	} {
		if !strings.Contains(systemd, want) {
			t.Fatalf("systemd unit missing %q:\n%s", want, systemd)
		}
	}

	openrc := string(RenderOpenRC("/tmp/a b/sawt"))
	for _, want := range []string{"#!/sbin/openrc-run", "command='/tmp/a b/sawt'", `command_args="daemon"`, "command_background"} {
		if !strings.Contains(openrc, want) {
			t.Fatalf("OpenRC script missing %q:\n%s", want, openrc)
		}
	}

	dinit := string(RenderDinit("/tmp/a b/sawt"))
	for _, want := range []string{"type = process", `command = "/tmp/a b/sawt" daemon`, "restart = on-failure"} {
		if !strings.Contains(dinit, want) {
			t.Fatalf("dinit service missing %q:\n%s", want, dinit)
		}
	}
}

func (p probe) mustConfig(t *testing.T) string {
	t.Helper()
	dir, err := p.configHome()
	if err != nil {
		t.Fatal(err)
	}
	return dir
}
