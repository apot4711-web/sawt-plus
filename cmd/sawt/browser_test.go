package main

import (
	"strings"
	"testing"
)

func TestSplitArgs(t *testing.T) {
	cases := []struct {
		in   string
		want []string
	}{
		{"firefox", []string{"firefox"}},
		{"firefox --new-tab %s", []string{"firefox", "--new-tab", "%s"}},
		{`"my browser" --flag`, []string{"my browser", "--flag"}},
		{`firefox "two words"`, []string{"firefox", "two words"}},
		{`path\ with\ spaces`, []string{"path with spaces"}},
		{"", nil},
	}
	for _, c := range cases {
		got, err := splitArgs(c.in)
		if err != nil {
			t.Fatalf("splitArgs(%q): %v", c.in, err)
		}
		if strings.Join(got, "|") != strings.Join(c.want, "|") {
			t.Fatalf("splitArgs(%q) = %q, want %q", c.in, got, c.want)
		}
	}
	if _, err := splitArgs(`"unterminated`); err == nil {
		t.Fatal("unterminated quote should fail")
	}
}

func TestBrowserCommandsPrefersBROWSER(t *testing.T) {
	t.Setenv("BROWSER", "firefox --new-tab %s")
	explicit, _ := browserCommands("https://example.com/x?a=1")
	cmds := explicit
	if len(cmds) == 0 {
		t.Fatal("no commands")
	}
	first := cmds[0]
	if first.name != "firefox" {
		t.Fatalf("first opener = %q, want firefox", first.name)
	}
	if got := strings.Join(first.args, " "); got != "--new-tab https://example.com/x?a=1" {
		t.Fatalf("args = %q", got)
	}
}

func TestBrowserCommandsAppendsURLWithoutPlaceholder(t *testing.T) {
	t.Setenv("BROWSER", "firefox")
	explicit, _ := browserCommands("https://example.com")
	cmds := explicit
	if len(cmds) == 0 || cmds[0].name != "firefox" {
		t.Fatalf("commands = %+v", cmds)
	}
	if len(cmds[0].args) != 1 || cmds[0].args[0] != "https://example.com" {
		t.Fatalf("args = %q", cmds[0].args)
	}
}

func TestBrowserCommandsColonList(t *testing.T) {
	t.Setenv("BROWSER", `"my browser" %s:other %s`)
	explicit, _ := browserCommands("u")
	cmds := explicit
	if len(cmds) < 2 {
		t.Fatalf("commands = %+v", cmds)
	}
	if cmds[0].name != "my browser" || cmds[1].name != "other" {
		t.Fatalf("names = %q, %q", cmds[0].name, cmds[1].name)
	}
	if cmds[0].args[0] != "u" || cmds[1].args[0] != "u" {
		t.Fatalf("URL not substituted: %+v", cmds)
	}
}

func TestBrowserCommandsAlwaysHasFallbacks(t *testing.T) {
	t.Setenv("BROWSER", "")
	_, cmds := browserCommands("u")
	if len(cmds) == 0 {
		t.Fatal("no fallback commands")
	}
	if cmds[len(cmds)-1].name == "" {
		t.Fatalf("last fallback has no name: %+v", cmds[len(cmds)-1])
	}
}

func TestHasDisplay(t *testing.T) {
	t.Setenv("DISPLAY", "")
	t.Setenv("WAYLAND_DISPLAY", "")
	if hasDisplay() {
		t.Fatal("no display variables should mean no display")
	}
	t.Setenv("WAYLAND_DISPLAY", "wayland-0")
	if !hasDisplay() {
		t.Fatal("WAYLAND_DISPLAY should count as a display")
	}
}

func TestCommandAvailable(t *testing.T) {
	if !commandAvailable("/bin/sh") {
		t.Fatal("/bin/sh should be available")
	}
	if commandAvailable("definitely-not-a-real-browser-xyz") {
		t.Fatal("unexpected binary found")
	}
}

func TestBROWSERIsAnOverride(t *testing.T) {
	t.Setenv("BROWSER", "false")
	t.Setenv("DISPLAY", ":0")
	err := openBrowser("https://example.com")
	if err == nil || !strings.Contains(err.Error(), "$BROWSER") {
		t.Fatalf("err = %v, want an explicit-$BROWSER failure", err)
	}
}

func TestOpenBrowserWithoutDisplayFails(t *testing.T) {
	t.Setenv("DISPLAY", "")
	t.Setenv("WAYLAND_DISPLAY", "")
	err := openBrowser("https://example.com")
	if err == nil || !strings.Contains(err.Error(), "no graphical session") {
		t.Fatalf("err = %v, want no-graphical-session error", err)
	}
}
