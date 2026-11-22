//go:build linux

package audio

import (
	"os"

	"golang.org/x/sys/unix"
)

// setPipeSize asks the kernel for a larger pipe buffer so the audio source has
// more room to absorb jitter before frames have to be dropped. It is advisory:
// callers ignore the error and use the default pipe size.
func setPipeSize(f *os.File, size int) error {
	_, err := unix.FcntlInt(f.Fd(), unix.F_SETPIPE_SZ, size)
	return err
}
