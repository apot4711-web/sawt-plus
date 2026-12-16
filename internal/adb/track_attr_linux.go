//go:build linux

package adb

import (
	"os/exec"
	"syscall"
)

// setParentDeathSignal makes the kernel kill the tracker child if the daemon
// dies without closing it (for example SIGKILL or an exiting test process).
func setParentDeathSignal(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Pdeathsig: syscall.SIGKILL}
}
