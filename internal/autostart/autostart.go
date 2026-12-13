// Package autostart starts the Sawt+ daemon with the user's desktop session.
//
// One layer is chosen from the environment, never several: a systemd user
// unit when the user manager is reachable, an OpenRC user service when
// OpenRC user mode and pam_openrc are configured, a dinit user service when
// a user dinit instance is running, or an XDG autostart entry. When none of
// them can work (for example a bare Wayland compositor on a non-systemd
// distribution) nothing is written and the caller gets a ready-to-paste
// startup line instead.
//
// Everything is opt-in: the package only acts when `sawt autostart on` (or
// the web settings switch) is used.
package autostart

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
)

const (
	// FileName is the XDG autostart entry.
	FileName = "sawt-plus.desktop"
	// ServiceName is the unit/service name used by every non-XDG layer.
	ServiceName = "sawt-plus"
)

// State describes the autostart setup: what was detected, what is enabled,
// and every layer that currently exists on disk.
type State struct {
	Enabled  bool         `json:"enabled"`
	Layer    Layer        `json:"layer"`
	Detected Layer        `json:"detected"`
	Reason   string       `json:"reason,omitempty"`
	Path     string       `json:"path"`
	Exec     string       `json:"exec"`
	UpToDate bool         `json:"up_to_date"`
	Manual   string       `json:"manual,omitempty"`
	Layers   []LayerState `json:"layers,omitempty"`
}

// LayerState is one autostart mechanism as found on disk.
type LayerState struct {
	Layer    Layer  `json:"layer"`
	Path     string `json:"path"`
	Enabled  bool   `json:"enabled"`
	UpToDate bool   `json:"up_to_date"`
	Current  bool   `json:"current"`
}

// Path returns the XDG autostart entry path, honouring XDG_CONFIG_HOME.
func Path() (string, error) {
	return xdgPath(defaultProbe())
}

// Enable detects the environment and enables exactly one layer. It first
// removes every layer it knows about, so switching window manager or init
// system cannot leave a second, duplicate entry behind.
func Enable() (State, error) {
	if runtime.GOOS != "linux" {
		return State{}, errors.New("desktop autostart is supported on Linux only")
	}
	return enableWith(defaultProbe())
}

// Disable removes every layer this package can create. It is safe when
// nothing exists and never touches unrelated files.
func Disable() error {
	if runtime.GOOS != "linux" {
		return errors.New("desktop autostart is supported on Linux only")
	}
	return disableWith(defaultProbe())
}

// Status reports the detected environment and every layer found on disk.
func Status() (State, error) {
	return statusWith(defaultProbe())
}

func enableWith(p probe) (State, error) {
	binary, err := binaryPath()
	if err != nil {
		return State{}, err
	}
	det := detectWith(p, binary)

	// Clean first: one layer only, and no duplicates after a switch.
	if err := disableWith(p); err != nil {
		return State{}, err
	}

	var enableErr error
	switch det.Layer {
	case LayerSystemd:
		path, err := systemdUnitPath(p)
		if err != nil {
			return State{}, err
		}
		if err := writeFile(path, RenderSystemd(binary), 0o644); err != nil {
			return State{}, err
		}
		_ = p.run("systemctl", "--user", "daemon-reload")
		enableErr = p.run("systemctl", "--user", "enable", ServiceName+".service")
	case LayerOpenRC:
		path, err := openRCScriptPath(p)
		if err != nil {
			return State{}, err
		}
		if err := writeFile(path, RenderOpenRC(binary), 0o755); err != nil {
			return State{}, err
		}
		enableErr = p.run("rc-update", "-U", "add", ServiceName, "default")
	case LayerDinit:
		path, err := dinitServicePath(p)
		if err != nil {
			return State{}, err
		}
		if err := writeFile(path, RenderDinit(binary), 0o644); err != nil {
			return State{}, err
		}
		enableErr = p.run("dinitctl", "enable", ServiceName)
	case LayerXDG:
		path, err := xdgPath(p)
		if err != nil {
			return State{}, err
		}
		if err := writeFile(path, Render(binary), 0o644); err != nil {
			return State{}, err
		}
	case LayerNone:
		// Nothing to write: the caller prints det.Manual.
	}

	st, statusErr := statusWith(p)
	if statusErr != nil {
		return st, statusErr
	}
	return st, enableErr
}

func disableWith(p probe) error {
	// Best effort: these tools may be missing or their user instance may be
	// gone; the files are removed below either way.
	if _, err := p.lookPath("systemctl"); err == nil {
		_ = p.run("systemctl", "--user", "disable", ServiceName+".service")
	}
	if _, err := p.lookPath("rc-update"); err == nil {
		_ = p.run("rc-update", "-U", "del", ServiceName)
	}
	if _, err := p.lookPath("dinitctl"); err == nil {
		_ = p.run("dinitctl", "disable", ServiceName)
	}

	paths, err := allPaths(p)
	if err != nil {
		return err
	}
	for _, path := range paths {
		if err := removePath(path); err != nil {
			return err
		}
	}
	return nil
}

func statusWith(p probe) (State, error) {
	binary, binErr := binaryPath()
	det := detectWith(p, binary)
	st := State{Detected: det.Layer, Reason: det.Reason, Manual: det.Manual, UpToDate: true}

	type layerSpec struct {
		layer   Layer
		path    string
		enabled bool
		render  []byte
	}
	var specs []layerSpec

	if path, err := systemdUnitPath(p); err == nil {
		wants, _ := systemdWantsPath(p)
		specs = append(specs, layerSpec{
			layer:   LayerSystemd,
			path:    path,
			enabled: exists(path) && exists(wants),
			render:  renderIf(binErr, RenderSystemd, binary),
		})
	}
	if path, err := openRCScriptPath(p); err == nil {
		runlevel, _ := openRCRunlevelPath(p)
		specs = append(specs, layerSpec{
			layer:   LayerOpenRC,
			path:    path,
			enabled: exists(path) && exists(runlevel),
			render:  renderIf(binErr, RenderOpenRC, binary),
		})
	}
	if path, err := dinitServicePath(p); err == nil {
		boot, _ := dinitBootPath(p)
		specs = append(specs, layerSpec{
			layer:   LayerDinit,
			path:    path,
			enabled: exists(path) && exists(boot),
			render:  renderIf(binErr, RenderDinit, binary),
		})
	}
	if path, err := xdgPath(p); err == nil {
		specs = append(specs, layerSpec{
			layer:   LayerXDG,
			path:    path,
			enabled: exists(path),
			render:  renderIf(binErr, Render, binary),
		})
	}

	for _, s := range specs {
		ls := LayerState{
			Layer:    s.layer,
			Path:     s.path,
			Enabled:  s.enabled,
			UpToDate: matches(s.path, s.render),
			Current:  s.layer == det.Layer,
		}
		st.Layers = append(st.Layers, ls)
		if !s.enabled {
			continue
		}
		st.Enabled = true
		// Prefer the detected layer when several exist; report the rest as
		// orphans in Layers so the CLI can warn about duplicates.
		if st.Layer == "" || s.layer == det.Layer {
			st.Layer = s.layer
			st.Path = s.path
			st.UpToDate = ls.UpToDate
		}
	}

	if !st.Enabled {
		st.Layer = LayerNone
		if path, err := primaryPath(det.Layer, p); err == nil {
			st.Path = path
		}
	}
	if binErr == nil {
		st.Exec = ExecLine(binary)
	}
	return st, nil
}

func renderIf(err error, render func(string) []byte, binary string) []byte {
	if err != nil {
		return nil
	}
	return render(binary)
}

// allPaths is every file this package may create, across all layers.
func allPaths(p probe) ([]string, error) {
	var paths []string
	add := func(path string, err error) error {
		if err != nil {
			return err
		}
		paths = append(paths, path)
		return nil
	}
	if err := add(systemdWantsPath(p)); err != nil {
		return nil, err
	}
	if err := add(systemdUnitPath(p)); err != nil {
		return nil, err
	}
	if err := add(openRCRunlevelPath(p)); err != nil {
		return nil, err
	}
	if err := add(openRCScriptPath(p)); err != nil {
		return nil, err
	}
	if err := add(dinitBootPath(p)); err != nil {
		return nil, err
	}
	if err := add(dinitServicePath(p)); err != nil {
		return nil, err
	}
	if err := add(xdgPath(p)); err != nil {
		return nil, err
	}
	return paths, nil
}

func primaryPath(layer Layer, p probe) (string, error) {
	switch layer {
	case LayerSystemd:
		return systemdUnitPath(p)
	case LayerOpenRC:
		return openRCScriptPath(p)
	case LayerDinit:
		return dinitServicePath(p)
	case LayerXDG:
		return xdgPath(p)
	default:
		return "", nil
	}
}

func configHome(p probe) (string, error) {
	dir, err := p.configHome()
	if err != nil {
		return "", fmt.Errorf("locate user config directory: %w", err)
	}
	return dir, nil
}

func systemdUnitPath(p probe) (string, error) {
	dir, err := configHome(p)
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "systemd", "user", ServiceName+".service"), nil
}

func systemdWantsPath(p probe) (string, error) {
	dir, err := configHome(p)
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "systemd", "user", "default.target.wants", ServiceName+".service"), nil
}

func openRCScriptPath(p probe) (string, error) {
	dir, err := configHome(p)
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "rc", "init.d", ServiceName), nil
}

func openRCRunlevelPath(p probe) (string, error) {
	dir, err := configHome(p)
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "rc", "runlevels", "default", ServiceName), nil
}

func dinitServicePath(p probe) (string, error) {
	dir, err := configHome(p)
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "dinit.d", ServiceName), nil
}

func dinitBootPath(p probe) (string, error) {
	dir, err := configHome(p)
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "dinit.d", "boot.d", ServiceName), nil
}

func xdgPath(p probe) (string, error) {
	dir, err := configHome(p)
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "autostart", FileName), nil
}

func exists(path string) bool {
	_, err := os.Lstat(path)
	return err == nil
}

func matches(path string, want []byte) bool {
	if want == nil {
		return true
	}
	data, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		return true
	}
	if err != nil {
		return false
	}
	return string(data) == string(want)
}

func writeFile(path string, data []byte, mode os.FileMode) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return fmt.Errorf("create %s: %w", filepath.Dir(path), err)
	}
	f, err := os.CreateTemp(filepath.Dir(path), ".sawt-autostart-*")
	if err != nil {
		return err
	}
	tmp := f.Name()
	defer func() { _ = os.Remove(tmp) }()
	if err := f.Chmod(mode); err != nil {
		_ = f.Close()
		return err
	}
	if _, err := f.Write(data); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Sync(); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

func removePath(path string) error {
	if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return nil
}

// binaryPath resolves the running executable to an absolute, symlink-free
// path so the autostart entry keeps working after a launcher changes $PATH.
func binaryPath() (string, error) {
	exe, err := os.Executable()
	if err != nil {
		return "", err
	}
	if real, err := filepath.EvalSymlinks(exe); err == nil {
		exe = real
	}
	abs, err := filepath.Abs(exe)
	if err != nil {
		return "", err
	}
	if _, err := os.Stat(abs); err != nil {
		return "", fmt.Errorf("binary %s: %w", abs, err)
	}
	return filepath.Clean(abs), nil
}

// manualQuote quotes a binary path for a window-manager startup line.
func manualQuote(s string) string {
	if !strings.ContainsAny(s, " \t\"'\\$") {
		return s
	}
	r := strings.NewReplacer(`\`, `\\`, `"`, `\"`, `$`, `\$`)
	return `"` + r.Replace(s) + `"`
}
