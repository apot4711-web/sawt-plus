package main

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"runtime"
	"strings"
	"time"
)

// browserCommand is one way to open a URL: a binary plus its arguments.
type browserCommand struct {
	name string
	args []string
}

// openerGrace is how long we wait for an opener to exit before assuming it
// handed the URL to a browser and is still running (or that it will keep
// running, like `sensible-browser` exec'ing the browser in the foreground).
// A quick non-zero exit means the opener failed, so the next candidate is
// tried.
const openerGrace = 800 * time.Millisecond

// browserCandidates lists the fallback openers for the current OS. $BROWSER
// is always tried first, see browserCommands.
func browserCandidates() [][]string {
	switch runtime.GOOS {
	case "windows":
		return [][]string{{"rundll32", "url.dll,FileProtocolHandler"}}
	case "darwin":
		return [][]string{{"open"}}
	default:
		return [][]string{
			{"xdg-open"},
			{"gio", "open"},
			{"kde-open5"},
			{"kde-open"},
			{"gnome-open"},
			{"sensible-browser"},
			{"x-www-browser"},
			{"wslview"},
		}
	}
}

// browserCommands builds the ordered openers: the entries of $BROWSER
// (colon-separated, with an optional %s placeholder) and the OS fallbacks.
// The two lists are separate because an explicit $BROWSER is an override:
// when it fails, a different browser is not opened behind the user's back.
func browserCommands(url string) (explicit, fallback []browserCommand) {
	if raw := strings.TrimSpace(os.Getenv("BROWSER")); raw != "" {
		for _, entry := range splitBrowserList(raw) {
			args, err := splitArgs(entry)
			if err != nil || len(args) == 0 {
				continue
			}
			placeholder := false
			for i := range args {
				if strings.Contains(args[i], "%s") {
					args[i] = strings.ReplaceAll(args[i], "%s", url)
					placeholder = true
				}
			}
			if !placeholder {
				args = append(args, url)
			}
			explicit = append(explicit, browserCommand{name: args[0], args: args[1:]})
		}
	}
	for _, base := range browserCandidates() {
		args := append(append([]string{}, base[1:]...), url)
		fallback = append(fallback, browserCommand{name: base[0], args: args})
	}
	return explicit, fallback
}

// openBrowser tries $BROWSER when set, otherwise the platform fallbacks. It
// returns a descriptive error when nothing worked so the caller can print
// the URL with a reason instead of failing silently.
func openBrowser(url string) error {
	if !hasDisplay() {
		return errors.New("no graphical session: DISPLAY and WAYLAND_DISPLAY are unset")
	}
	explicit, fallback := browserCommands(url)
	if len(explicit) > 0 {
		var tried []string
		for _, c := range explicit {
			if !commandAvailable(c.name) {
				continue
			}
			tried = append(tried, c.name)
			if runOpener(c) {
				return nil
			}
		}
		if len(tried) == 0 {
			return errors.New("$BROWSER is set but none of its entries were found")
		}
		return fmt.Errorf("$BROWSER is set but none of its entries opened the URL (tried %s)", strings.Join(tried, ", "))
	}
	var tried []string
	for _, c := range fallback {
		if !commandAvailable(c.name) {
			continue
		}
		tried = append(tried, c.name)
		if runOpener(c) {
			return nil
		}
	}
	if len(tried) == 0 {
		return errors.New("no browser opener found (install xdg-utils or set $BROWSER)")
	}
	return fmt.Errorf("tried %s, but none of them opened the URL", strings.Join(tried, ", "))
}

// firstBrowser reports the first available opener without launching it. It
// backs the `sawt doctor` browser check.
func firstBrowser() (string, bool) {
	explicit, fallback := browserCommands("")
	for _, list := range [][]browserCommand{explicit, fallback} {
		for _, c := range list {
			if commandAvailable(c.name) {
				return c.name, true
			}
		}
	}
	return "", false
}

// hasDisplay reports whether a graphical session is available. On Windows
// and macOS GUI apps can always be started.
func hasDisplay() bool {
	if runtime.GOOS == "windows" || runtime.GOOS == "darwin" {
		return true
	}
	return os.Getenv("DISPLAY") != "" || os.Getenv("WAYLAND_DISPLAY") != ""
}

func commandAvailable(name string) bool {
	if name == "" {
		return false
	}
	if strings.ContainsRune(name, os.PathSeparator) || strings.ContainsRune(name, '/') {
		_, err := os.Stat(name)
		return err == nil
	}
	_, err := exec.LookPath(name)
	return err == nil
}

// runOpener starts the opener and reports whether it looks like it worked.
// Openers either exit quickly (xdg-open, gio, kde-open) or keep running
// (a browser launched in the foreground), so a quick non-zero exit is the
// only reliable failure signal.
func runOpener(c browserCommand) bool {
	cmd := exec.Command(c.name, c.args...)
	cmd.Stdin = nil
	if err := cmd.Start(); err != nil {
		return false
	}
	done := make(chan error, 1)
	go func() { done <- cmd.Wait() }()
	select {
	case err := <-done:
		return err == nil
	case <-time.After(openerGrace):
		return true
	}
}

// splitArgs splits a command line on whitespace, honouring single and double
// quotes and backslash escapes. It is used for $BROWSER entries such as
// `firefox --new-tab %s`.
func splitArgs(s string) ([]string, error) {
	var args []string
	var cur strings.Builder
	var inSingle, inDouble, escaped, started bool
	for _, r := range s {
		switch {
		case escaped:
			cur.WriteRune(r)
			escaped = false
			started = true
		case r == '\\' && !inSingle:
			escaped = true
		case r == '\'' && !inDouble:
			inSingle = !inSingle
			started = true
		case r == '"' && !inSingle:
			inDouble = !inDouble
			started = true
		case (r == ' ' || r == '\t') && !inSingle && !inDouble:
			if started {
				args = append(args, cur.String())
				cur.Reset()
				started = false
			}
		default:
			cur.WriteRune(r)
			started = true
		}
	}
	if escaped {
		cur.WriteRune('\\')
	}
	if inSingle || inDouble {
		return nil, errors.New("unterminated quote")
	}
	if started {
		args = append(args, cur.String())
	}
	return args, nil
}

// splitBrowserList is splitArgs' companion for tests and for callers that
// need the entries of a colon-separated $BROWSER value.
func splitBrowserList(raw string) []string {
	var out []string
	for _, entry := range strings.Split(raw, ":") {
		if entry = strings.TrimSpace(entry); entry != "" {
			out = append(out, entry)
		}
	}
	return out
}
