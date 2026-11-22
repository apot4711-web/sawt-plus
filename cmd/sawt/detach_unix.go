//go:build !windows

package main

import (
	"os/exec"
	"syscall"
)

// detachProcess puts the background daemon in its own session so it survives
// the terminal that started it (SIGHUP on close, Ctrl-C on the caller).
func detachProcess(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
}
