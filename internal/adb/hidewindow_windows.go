//go:build windows

package adb

import (
	"os/exec"
	"syscall"

	"golang.org/x/sys/windows"
)

// hideWindow stops a short-lived child process from flashing a console
// window. The daemon is started detached (DETACHED_PROCESS) and owns no
// console, so every console child it spawns — such as the adb.exe calls in
// this package — would otherwise allocate its own conhost window. The
// hotplug watcher polls `adb devices` every few seconds, which made those
// windows flash for the whole daemon lifetime, in idle and while streaming.
//
// CREATE_NO_WINDOW only changes window creation. Output is already captured
// through pipes or buffers, and a caller that does have a console (an
// interactive `sawt adb run`) inherits it, so CLI behaviour is unchanged.
func hideWindow(cmd *exec.Cmd) {
	if cmd.SysProcAttr == nil {
		cmd.SysProcAttr = &syscall.SysProcAttr{}
	}
	cmd.SysProcAttr.HideWindow = true
	cmd.SysProcAttr.CreationFlags |= windows.CREATE_NO_WINDOW
}
