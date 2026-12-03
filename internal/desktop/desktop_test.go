package desktop

import (
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

func setup(t *testing.T) (binary string) {
	t.Helper()
	if runtime.GOOS != "linux" {
		t.Skip("desktop shortcuts are Linux-only")
	}
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_DATA_HOME", filepath.Join(home, "data"))
	t.Setenv("SAWT_DESKTOP_DIR", filepath.Join(home, "Desktop"))
	t.Setenv("SAWT_NO_CACHE_REFRESH", "1")
	t.Setenv("XDG_CURRENT_DESKTOP", "")

	binary = filepath.Join(home, "bin", "sawt")
	if err := os.MkdirAll(filepath.Dir(binary), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(binary, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	return binary
}

func TestQuoteExecArg(t *testing.T) {
	cases := map[string]string{
		"/usr/bin/sawt":  `"/usr/bin/sawt"`,
		"/home/a b/sawt": `"/home/a b/sawt"`,
		`/tmp/50%/sawt`:  `"/tmp/50%%/sawt"`,
		`/tmp/a"b/sawt`:  `"/tmp/a\"b/sawt"`,
		`/tmp/$x/y`:      `"/tmp/\$x/y"`,
		"/tmp/صوت/sawt":  `"/tmp/صوت/sawt"`,
	}
	for in, want := range cases {
		if got := quoteExecArg(in); got != want {
			t.Errorf("quoteExecArg(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestRenderEntry(t *testing.T) {
	binary := setup(t)
	e := Entries()[0]
	out := string(Render(e, binary))
	for _, want := range []string{
		"[Desktop Entry]",
		"Type=Application",
		"Name=" + e.Name,
		"Name[ar]=" + e.NameAr,
		"Exec=\"" + binary + "\" web --no-open",
		"TryExec=" + binary,
		"Icon=sawt-plus",
		"Terminal=false",
	} {
		if !strings.Contains(out, want) {
			t.Errorf("rendered entry is missing %q:\n%s", want, out)
		}
	}
}

func TestInstallCheckRemove(t *testing.T) {
	binary := setup(t)

	res, err := Install(binary, false)
	if err != nil {
		t.Fatalf("install: %v", err)
	}
	if len(res.Written) != 2 || len(res.Icons) != len(iconSizes) {
		t.Fatalf("installed %d shortcuts and %d icons, want 2 and %d",
			len(res.Written), len(res.Icons), len(iconSizes))
	}

	p, err := DefaultPaths()
	if err != nil {
		t.Fatal(err)
	}
	for _, e := range Entries() {
		info, err := os.Stat(p.EntryPath(e.File))
		if err != nil {
			t.Fatalf("menu entry %s: %v", e.File, err)
		}
		if info.Mode().Perm() != 0o644 {
			t.Errorf("%s mode = %v, want 0644", e.File, info.Mode().Perm())
		}
		if _, err := os.Stat(p.DesktopEntryPath(e.File)); !os.IsNotExist(err) {
			t.Errorf("desktop copy %s exists without --desktop", e.File)
		}
	}
	for _, size := range iconSizes {
		if _, err := os.Stat(p.IconPath(size)); err != nil {
			t.Errorf("icon %d: %v", size, err)
		}
	}

	rep, err := Check(binary)
	if err != nil {
		t.Fatalf("check: %v", err)
	}
	if !rep.OK {
		t.Errorf("check should be OK right after install, got %+v", rep)
	}

	// A moved binary makes the entries outdated instead of silently broken.
	moved := filepath.Join(t.TempDir(), "sawt")
	if err := os.WriteFile(moved, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	rep, err = Check(moved)
	if err != nil {
		t.Fatal(err)
	}
	if rep.OK {
		t.Error("check should report outdated entries after the binary moved")
	}

	// --desktop also copies the entries and makes them executable.
	if _, err := Install(binary, true); err != nil {
		t.Fatalf("install --desktop: %v", err)
	}
	for _, e := range Entries() {
		info, err := os.Stat(p.DesktopEntryPath(e.File))
		if err != nil {
			t.Fatalf("desktop copy %s: %v", e.File, err)
		}
		if info.Mode().Perm() != 0o755 {
			t.Errorf("desktop copy mode = %v, want 0755", info.Mode().Perm())
		}
	}

	if _, err := Remove(); err != nil {
		t.Fatalf("remove: %v", err)
	}
	for _, item := range rep.Items {
		if _, err := os.Stat(item.Path); !os.IsNotExist(err) {
			t.Errorf("%s survived remove", item.Path)
		}
	}
	res, err = Remove()
	if err != nil {
		t.Fatalf("second remove: %v", err)
	}
	if len(res.Removed) != 0 {
		t.Errorf("second remove deleted %d files, want 0", len(res.Removed))
	}
}

func TestInstallRequiresBinary(t *testing.T) {
	setup(t)
	if _, err := Install(filepath.Join(t.TempDir(), "missing"), false); err == nil {
		t.Error("install should fail when the binary does not exist")
	}
}
