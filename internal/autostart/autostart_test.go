package autostart

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func testConfig(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", dir)
	return dir
}

func TestStatusDisabledByDefault(t *testing.T) {
	dir := testConfig(t)
	st, err := Status()
	if err != nil {
		t.Fatal(err)
	}
	if st.Enabled {
		t.Fatal("autostart should be disabled by default")
	}
	want := filepath.Join(dir, "autostart", FileName)
	if st.Path != want {
		t.Fatalf("path = %q, want %q", st.Path, want)
	}
}

func TestEnableDisableAndStatus(t *testing.T) {
	dir := testConfig(t)
	other := filepath.Join(dir, "autostart", "other.desktop")
	if err := os.MkdirAll(filepath.Dir(other), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(other, []byte("[Desktop Entry]\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	if err := Enable(); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(filepath.Join(dir, "autostart", FileName))
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	for _, want := range []string{
		"[Desktop Entry]",
		"Type=Application",
		"NoDisplay=true",
		"X-GNOME-Autostart-enabled=true",
		"Exec=", "web --no-open",
		"TryExec=",
	} {
		if !strings.Contains(text, want) {
			t.Fatalf("entry missing %q:\n%s", want, text)
		}
	}

	st, err := Status()
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || !st.UpToDate {
		t.Fatalf("status = %+v, want enabled and up to date", st)
	}

	if err := Disable(); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(dir, "autostart", FileName)); !os.IsNotExist(err) {
		t.Fatalf("entry still exists after Disable: %v", err)
	}
	if _, err := os.Stat(other); err != nil {
		t.Fatalf("Disable touched an unrelated entry: %v", err)
	}
	st, err = Status()
	if err != nil {
		t.Fatal(err)
	}
	if st.Enabled {
		t.Fatalf("status after Disable = %+v, want disabled", st)
	}
}

func TestStatusDetectsMovedBinary(t *testing.T) {
	dir := testConfig(t)
	path := filepath.Join(dir, "autostart", FileName)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, Render("/opt/old/sawt"), 0o644); err != nil {
		t.Fatal(err)
	}
	st, err := Status()
	if err != nil {
		t.Fatal(err)
	}
	if !st.Enabled || st.UpToDate {
		t.Fatalf("status = %+v, want enabled and outdated", st)
	}
	if err := Enable(); err != nil {
		t.Fatal(err)
	}
	st, err = Status()
	if err != nil {
		t.Fatal(err)
	}
	if !st.UpToDate {
		t.Fatalf("status after re-enable = %+v, want up to date", st)
	}
}

func TestRenderQuotesPaths(t *testing.T) {
	text := string(Render("/tmp/a b/$x%/sawt"))
	if !strings.Contains(text, `Exec="/tmp/a b/\$x%%/sawt" web --no-open`) {
		t.Fatalf("Exec line not quoted as expected:\n%s", text)
	}
}
