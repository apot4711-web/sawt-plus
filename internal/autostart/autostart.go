// Package autostart manages the per-user XDG autostart entry that starts the
// Sawt+ daemon when the desktop session begins. It is Linux/desktop only and
// is disabled unless the user explicitly enables it.
package autostart

import (
	"bytes"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"

	"github.com/apot4711-web/sawt-plus/internal/desktop"
)

// FileName is the only file this package creates or removes.
const FileName = "sawt-plus.desktop"

// Status describes the current autostart entry.
type State struct {
	Enabled  bool   `json:"enabled"`
	Path     string `json:"path"`
	Exec     string `json:"exec"`
	UpToDate bool   `json:"up_to_date"`
}

// Path returns the autostart entry path, honouring XDG_CONFIG_HOME.
func Path() (string, error) {
	dir, err := os.UserConfigDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "autostart", FileName), nil
}

// Render builds the desktop entry for the given binary path.
func Render(binary string) []byte {
	var b bytes.Buffer
	b.WriteString("[Desktop Entry]\n")
	b.WriteString("Type=Application\n")
	b.WriteString("Version=1.0\n")
	b.WriteString("Name=Sawt+\n")
	b.WriteString("Name[ar]=صوت+\n")
	b.WriteString("Comment=Start the Sawt+ daemon when the desktop session starts\n")
	b.WriteString("Comment[ar]=تشغيل خادم صوت+ عند بدء جلسة سطح المكتب\n")
	fmt.Fprintf(&b, "Exec=%s\n", ExecLine(binary))
	fmt.Fprintf(&b, "TryExec=%s\n", desktop.EscapeTryExec(binary))
	b.WriteString("Icon=sawt-plus\n")
	b.WriteString("Terminal=false\n")
	b.WriteString("NoDisplay=true\n")
	b.WriteString("Categories=AudioVideo;Audio;\n")
	b.WriteString("X-GNOME-Autostart-enabled=true\n")
	return b.Bytes()
}

// Enable writes (or replaces) the autostart entry for the current binary.
func Enable() error {
	if runtime.GOOS != "linux" {
		return errors.New("desktop autostart is supported on Linux only")
	}
	binary, err := binaryPath()
	if err != nil {
		return err
	}
	path, err := Path()
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return fmt.Errorf("create autostart directory: %w", err)
	}
	f, err := os.CreateTemp(filepath.Dir(path), ".sawt-autostart-*")
	if err != nil {
		return err
	}
	tmp := f.Name()
	defer func() { _ = os.Remove(tmp) }()
	if err := f.Chmod(0o644); err != nil {
		_ = f.Close()
		return err
	}
	if _, err := f.Write(Render(binary)); err != nil {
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
	if err := os.Rename(tmp, path); err != nil {
		return err
	}
	return nil
}

// Disable removes the autostart entry. It is safe to call when the file does
// not exist and never touches any other file.
func Disable() error {
	if runtime.GOOS != "linux" {
		return errors.New("desktop autostart is supported on Linux only")
	}
	path, err := Path()
	if err != nil {
		return err
	}
	if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return nil
}

// Status reports whether the entry exists and whether it still points at the
// current binary.
func Status() (State, error) {
	path, err := Path()
	if err != nil {
		return State{}, err
	}
	binary, binErr := binaryPath()
	st := State{Path: path}
	if binErr == nil {
		st.Exec = desktop.QuoteExecArg(binary) + " web --no-open"
	}
	data, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		st.UpToDate = true
		return st, nil
	}
	if err != nil {
		return st, err
	}
	st.Enabled = true
	st.UpToDate = binErr == nil && bytes.Equal(data, Render(binary))
	return st, nil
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

// ExecLine is the command the entry runs. Exposed for CLI output/tests.
func ExecLine(binary string) string {
	return desktop.QuoteExecArg(binary) + " web --no-open"
}
