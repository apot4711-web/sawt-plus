//go:build !windows

package adb

import "os/exec"

// hideWindow is a no-op off Windows: spawning adb never opens a console
// window there, and the Unix process attributes must stay untouched.
func hideWindow(*exec.Cmd) {}
