package main

import (
	"testing"

	"github.com/apot4711-web/sawt-plus/internal/daemon"
)

func TestParsePairURI(t *testing.T) {
	target, code, err := parsePairURI("sawtplus://pair?host=192.168.1.5&port=9000&code=123456")
	if err != nil {
		t.Fatal(err)
	}
	if target != "192.168.1.5:9000" || code != "123456" {
		t.Fatalf("target=%q code=%q", target, code)
	}
}

func TestParsePairURIDefaultPort(t *testing.T) {
	target, _, err := parsePairURI("sawtplus://pair?host=phone.local&code=000001")
	if err != nil {
		t.Fatal(err)
	}
	if target != "phone.local:8765" {
		t.Fatalf("target = %q", target)
	}
}

func TestParsePairURIRejectsOtherSchemes(t *testing.T) {
	if _, _, err := parsePairURI("https://example.com/pair?host=x&code=1"); err == nil {
		t.Fatal("expected an error")
	}
}

func TestFormatQueueStatusEmpty(t *testing.T) {
	got := formatQueueStatus(daemon.Status{QueueCapacity: 48, QueueMaxDepth: 48, QueueDropped: 3})
	want := "depth 0/48, max 48, dropped 3, oldest -, newest -"
	if got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
}

func TestFormatQueueStatusAges(t *testing.T) {
	oldest := int64(240)
	newest := int64(0)
	got := formatQueueStatus(daemon.Status{
		QueueDepth:       2,
		QueueCapacity:    48,
		QueueMaxDepth:    48,
		QueueDropped:     3,
		QueueOldestAgeMS: &oldest,
		QueueNewestAgeMS: &newest,
	})
	want := "depth 2/48, max 48, dropped 3, oldest 240ms, newest 0ms"
	if got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
}
