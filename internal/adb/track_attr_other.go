//go:build !linux

package adb

import "os/exec"

func setParentDeathSignal(_ *exec.Cmd) {}
