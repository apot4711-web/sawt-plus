// Package desktop installs and removes the Linux desktop shortcuts for Sawt+.
//
// Two entries are managed, mirroring the Syncthing model: one starts the
// daemon in the background, the other opens the browser interface (starting
// the daemon when needed). The installed files are plain freedesktop.org
// entries, so any desktop environment that reads XDG data directories works.
package desktop

import (
	"bytes"
	"embed"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
)

//go:embed icons/*.png
var iconFiles embed.FS

const (
	// AppID is the icon/theme name and the prefix shared by every file we own.
	AppID = "sawt-plus"

	entryStart = AppID + "-start.desktop"
	entryUI    = AppID + "-ui.desktop"

	// cacheSkipEnv disables the desktop/icon cache refresh (used by tests).
	cacheSkipEnv = "SAWT_NO_CACHE_REFRESH"
	// desktopDirEnv overrides the desktop folder (tests and custom setups).
	desktopDirEnv = "SAWT_DESKTOP_DIR"
)

// iconSizes are the PNG sizes installed for launchers that do not render SVG
// or that pick a bitmap by size.
var iconSizes = []int{48, 64, 128, 256, 512}

// Entry is one launcher we install.
type Entry struct {
	File      string
	Name      string
	NameAr    string
	Comment   string
	CommentAr string
	Args      []string
}

// Entries returns the launchers managed by this package.
func Entries() []Entry {
	return []Entry{
		{
			File:      entryStart,
			Name:      "Sawt+ — Start",
			NameAr:    "صوت+ — تشغيل",
			Comment:   "Start the Sawt+ daemon in the background (no browser)",
			CommentAr: "تشغيل خادم صوت+ في الخلفية دون فتح المتصفح",
			Args:      []string{"web", "--no-open"},
		},
		{
			File:      entryUI,
			Name:      "Sawt+ — Interface",
			NameAr:    "صوت+ — الواجهة",
			Comment:   "Open the Sawt+ browser interface (starts the daemon if needed)",
			CommentAr: "فتح واجهة صوت+ في المتصفح (يشغّل الخادم إذا لم يكن يعمل)",
			Args:      []string{"web"},
		},
	}
}

// Paths holds the directories used by an installation.
type Paths struct {
	DataHome string
	Apps     string
	Desktop  string
}

// DefaultPaths resolves the XDG directories for the current user.
func DefaultPaths() (Paths, error) {
	home, err := os.UserHomeDir()
	if err != nil {
		return Paths{}, err
	}
	data := os.Getenv("XDG_DATA_HOME")
	if data == "" {
		data = filepath.Join(home, ".local", "share")
	}
	p := Paths{
		DataHome: data,
		Apps:     filepath.Join(data, "applications"),
		Desktop:  resolveDesktopDir(home),
	}
	return p, nil
}

// resolveDesktopDir prefers an explicit override, then xdg-user-dir (which
// honours localised folder names), then ~/Desktop.
func resolveDesktopDir(home string) string {
	if dir := strings.TrimSpace(os.Getenv(desktopDirEnv)); dir != "" {
		return dir
	}
	if out, err := exec.Command("xdg-user-dir", "DESKTOP").Output(); err == nil {
		if dir := strings.TrimSpace(string(out)); dir != "" && dir != home {
			return dir
		}
	}
	return filepath.Join(home, "Desktop")
}

// IconPath is where the bitmap of the given size is installed.
func (p Paths) IconPath(size int) string {
	return filepath.Join(p.DataHome, "icons", "hicolor",
		fmt.Sprintf("%dx%d", size, size), "apps", AppID+".png")
}

// EntryPath is the menu entry location inside the applications directory.
func (p Paths) EntryPath(file string) string { return filepath.Join(p.Apps, file) }

// DesktopEntryPath is the copy shown on the desktop itself.
func (p Paths) DesktopEntryPath(file string) string {
	return filepath.Join(p.Desktop, file)
}

// Render produces the desktop entry for binary on this machine.
func Render(e Entry, binary string) []byte {
	var b bytes.Buffer
	b.WriteString("[Desktop Entry]\n")
	b.WriteString("Type=Application\n")
	b.WriteString("Version=1.0\n")
	fmt.Fprintf(&b, "Name=%s\n", e.Name)
	fmt.Fprintf(&b, "Name[ar]=%s\n", e.NameAr)
	fmt.Fprintf(&b, "Comment=%s\n", e.Comment)
	fmt.Fprintf(&b, "Comment[ar]=%s\n", e.CommentAr)
	fmt.Fprintf(&b, "Exec=%s %s\n", quoteExecArg(binary), strings.Join(e.Args, " "))
	fmt.Fprintf(&b, "TryExec=%s\n", escapeTryExec(binary))
	fmt.Fprintf(&b, "Icon=%s\n", AppID)
	b.WriteString("Terminal=false\n")
	b.WriteString("Categories=AudioVideo;Audio;\n")
	b.WriteString("Keywords=sawt;phone;microphone;audio;\n")
	b.WriteString("Keywords[ar]=صوت+;هاتف;لاقط الصوت;ميكروفون;\n")
	b.WriteString("StartupNotify=false\n")
	b.WriteString("NoDisplay=false\n")
	return b.Bytes()
}

// quoteExecArg quotes one Exec argument per the Desktop Entry spec: always
// quoted so spaces and UTF-8 are safe, with the reserved characters
// backslash-escaped and "%" doubled (it starts a field code).
func quoteExecArg(s string) string {
	var b strings.Builder
	b.WriteByte('"')
	for _, r := range s {
		switch r {
		case '\\', '"', '`', '$':
			b.WriteByte('\\')
			b.WriteRune(r)
		case '%':
			b.WriteString("%%")
		default:
			b.WriteRune(r)
		}
	}
	b.WriteByte('"')
	return b.String()
}

// escapeTryExec escapes a path for the unquoted TryExec key.
func escapeTryExec(s string) string {
	return strings.NewReplacer("\\", "\\\\", "\n", " ", "\t", " ").Replace(s)
}

// QuoteExecArg quotes one Exec argument per the Desktop Entry spec. It is
// exported for the autostart entry, which uses the same rules.
func QuoteExecArg(s string) string { return quoteExecArg(s) }

// EscapeTryExec escapes a path for the unquoted TryExec key. It is exported
// for the autostart entry.
func EscapeTryExec(s string) string { return escapeTryExec(s) }

// Result reports what an Install or Remove changed.
type Result struct {
	Written  []string
	Icons    []string
	Removed  []string
	Warnings []string
}

// Install writes both entries and the icon set. When withDesktop is true the
// entries are also copied to the desktop folder as trusted executables.
func Install(binary string, withDesktop bool) (Result, error) {
	if runtime.GOOS != "linux" {
		return Result{}, errors.New("desktop shortcuts are supported on Linux only")
	}
	abs, err := filepath.Abs(binary)
	if err != nil {
		return Result{}, err
	}
	if _, err := os.Stat(abs); err != nil {
		return Result{}, fmt.Errorf("binary %s: %w", abs, err)
	}
	p, err := DefaultPaths()
	if err != nil {
		return Result{}, err
	}
	var res Result

	for _, dir := range []string{p.Apps, p.Desktop} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return res, err
		}
	}
	for _, e := range Entries() {
		path := p.EntryPath(e.File)
		if err := writeAtomic(path, Render(e, abs), 0o644); err != nil {
			return res, err
		}
		res.Written = append(res.Written, path)
	}
	for _, size := range iconSizes {
		data, err := iconFiles.ReadFile(fmt.Sprintf("icons/%s-%d.png", AppID, size))
		if err != nil {
			return res, err
		}
		path := p.IconPath(size)
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			return res, err
		}
		if err := writeAtomic(path, data, 0o644); err != nil {
			return res, err
		}
		res.Icons = append(res.Icons, path)
	}
	if withDesktop {
		for _, e := range Entries() {
			path := p.DesktopEntryPath(e.File)
			if err := writeAtomic(path, Render(e, abs), 0o755); err != nil {
				return res, err
			}
			res.Written = append(res.Written, path)
			trust(path)
		}
	}

	res.Warnings = append(res.Warnings, refreshCaches(p)...)
	if out, err := validate(p.Apps); err == nil {
		res.Warnings = append(res.Warnings, out...)
	}
	return res, nil
}

// Remove deletes every file this package installed and refreshes the caches.
// It never removes directories and never touches files it does not own.
func Remove() (Result, error) {
	if runtime.GOOS != "linux" {
		return Result{}, errors.New("desktop shortcuts are supported on Linux only")
	}
	p, err := DefaultPaths()
	if err != nil {
		return Result{}, err
	}
	var res Result
	targets := []string{}
	for _, e := range Entries() {
		targets = append(targets, p.EntryPath(e.File), p.DesktopEntryPath(e.File))
	}
	for _, size := range iconSizes {
		targets = append(targets, p.IconPath(size))
	}
	for _, path := range targets {
		err := os.Remove(path)
		switch {
		case err == nil:
			res.Removed = append(res.Removed, path)
		case errors.Is(err, fs.ErrNotExist):
			// already gone: idempotent
		default:
			return res, err
		}
	}
	res.Warnings = append(res.Warnings, refreshCaches(p)...)
	return res, nil
}

// Status describes one installed file.
type Status struct {
	Path     string
	Present  bool
	UpToDate bool
	// Optional marks the desktop copies: missing ones are not an error, but a
	// stale copy still is.
	Optional bool
}

// Report is the result of a Status check.
type Report struct {
	Paths Paths
	Items []Status
	OK    bool
}

// Status compares what is installed with what Install would write for binary.
func Check(binary string) (Report, error) {
	abs, err := filepath.Abs(binary)
	if err != nil {
		return Report{}, err
	}
	p, err := DefaultPaths()
	if err != nil {
		return Report{}, err
	}
	rep := Report{Paths: p, OK: true}
	check := func(path string, want []byte, optional bool) {
		st := Status{Path: path, Optional: optional}
		got, err := os.ReadFile(path)
		if err == nil {
			st.Present = true
			st.UpToDate = bytes.Equal(got, want)
		}
		if st.Present && !st.UpToDate {
			rep.OK = false
		}
		if !st.Present && !optional {
			rep.OK = false
		}
		rep.Items = append(rep.Items, st)
	}
	for _, e := range Entries() {
		want := Render(e, abs)
		check(p.EntryPath(e.File), want, false)
		check(p.DesktopEntryPath(e.File), want, true)
	}
	for _, size := range iconSizes {
		want, err := iconFiles.ReadFile(fmt.Sprintf("icons/%s-%d.png", AppID, size))
		if err != nil {
			return rep, err
		}
		check(p.IconPath(size), want, false)
	}
	return rep, nil
}

// writeAtomic writes data to path via a temporary file in the same directory,
// so a crash never leaves a half-written launcher behind.
func writeAtomic(path string, data []byte, mode fs.FileMode) error {
	dir := filepath.Dir(path)
	tmp, err := os.CreateTemp(dir, ".sawt-*")
	if err != nil {
		return err
	}
	name := tmp.Name()
	defer os.Remove(name)
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Chmod(mode); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(name, path)
}

// trust marks a desktop copy as trusted where the desktop supports it
// (GNOME and KDE both accept the executable bit; GNOME wants the metadata
// flag as well). Failures are ignored: the file still works after the usual
// "Allow launching" prompt.
func trust(path string) {
	if os.Getenv(cacheSkipEnv) != "" {
		return
	}
	if _, err := exec.LookPath("gio"); err != nil {
		return
	}
	_ = exec.Command("gio", "set", path, "metadata::trusted", "true").Run()
}

// refreshCaches asks the desktop to pick up new entries and icons.
func refreshCaches(p Paths) []string {
	if os.Getenv(cacheSkipEnv) != "" {
		return nil
	}
	var warnings []string
	run := func(name string, args ...string) {
		if _, err := exec.LookPath(name); err != nil {
			return
		}
		if err := exec.Command(name, args...).Run(); err != nil {
			warnings = append(warnings, fmt.Sprintf("%s: %v", name, err))
		}
	}
	run("update-desktop-database", p.Apps)
	run("gtk-update-icon-cache", "-f", "-t", filepath.Join(p.DataHome, "icons", "hicolor"))
	// KDE rebuilds its service cache itself in most cases; do it explicitly
	// when the tool is present so a fresh install shows up immediately.
	if strings.Contains(strings.ToUpper(os.Getenv("XDG_CURRENT_DESKTOP")), "KDE") {
		if _, err := exec.LookPath("kbuildsycoca6"); err == nil {
			run("kbuildsycoca6", "--noincremental")
		} else {
			run("kbuildsycoca5", "--noincremental")
		}
	}
	return warnings
}

// validate runs desktop-file-validate when available and returns its output
// as warnings (the entry still works; the tool is strict about optional keys).
func validate(dir string) ([]string, error) {
	if os.Getenv(cacheSkipEnv) != "" {
		return nil, errors.New("validation skipped")
	}
	if _, err := exec.LookPath("desktop-file-validate"); err != nil {
		return nil, err
	}
	var out bytes.Buffer
	cmd := exec.Command("desktop-file-validate",
		filepath.Join(dir, entryStart), filepath.Join(dir, entryUI))
	cmd.Stdout = &out
	cmd.Stderr = &out
	if err := cmd.Run(); err != nil {
		var exit *exec.ExitError
		if errors.As(err, &exit) {
			var warnings []string
			for _, line := range strings.Split(strings.TrimSpace(out.String()), "\n") {
				if line != "" {
					warnings = append(warnings, "desktop-file-validate: "+line)
				}
			}
			return warnings, nil
		}
		return nil, err
	}
	return nil, nil
}

// FormatSize is a helper for status output.
func FormatSize(n int) string { return strconv.Itoa(n) + "px" }
