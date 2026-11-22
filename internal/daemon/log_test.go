package daemon

import (
	"bytes"
	"strings"
	"testing"

	"github.com/apot4711-web/sawt-plus/internal/config"
)

// TestLogMirrorsToFileOutput checks that every log line is also written to the
// configured writer, which is what makes the on-disk daemon log useful.
func TestLogMirrorsToFileOutput(t *testing.T) {
	d := New(&config.Config{})
	var buf bytes.Buffer
	d.SetLogOutput(&buf)

	d.Log("warn", "cannot reach %s at %s", "Sawt+", "192.168.1.5:8765")

	out := buf.String()
	if !strings.Contains(out, "WARN") || !strings.Contains(out, "cannot reach Sawt+ at 192.168.1.5:8765") {
		t.Fatalf("log output missing entry: %q", out)
	}
	if !strings.Contains(out, "-") || !strings.Contains(out, ":") {
		t.Fatalf("log output missing timestamp: %q", out)
	}
}

// TestLogWithoutFileOutputKeepsMemoryLog ensures the memory ring still works
// when no file is attached (tests, in-process use).
func TestLogWithoutFileOutputKeepsMemoryLog(t *testing.T) {
	d := New(&config.Config{})
	d.Log("info", "hello")
	logs := d.Logs()
	if len(logs) != 1 || logs[0].Message != "hello" {
		t.Fatalf("unexpected memory log: %#v", logs)
	}
}

// failingWriter makes every write fail so the mirror disables itself instead
// of retrying (and instead of breaking the daemon).
type failingWriter struct{ writes int }

func (w *failingWriter) Write(p []byte) (int, error) {
	w.writes++
	return 0, errTestWrite
}

var errTestWrite = &writeError{}

type writeError struct{}

func (*writeError) Error() string { return "disk full" }

func TestLogDisablesFailingWriter(t *testing.T) {
	d := New(&config.Config{})
	w := &failingWriter{}
	d.SetLogOutput(w)

	d.Log("error", "first")
	d.Log("error", "second")

	if w.writes != 1 {
		t.Fatalf("expected the failing writer to be detached after one write, got %d writes", w.writes)
	}
	if got := len(d.Logs()); got != 2 {
		t.Fatalf("memory log must keep both entries, got %d", got)
	}
}
