//go:build !linux

package audio

import "os"

// setPipeSize is a no-op outside Linux: F_SETPIPE_SZ is Linux-only, and the
// other Unixes (FreeBSD, macOS) have no equivalent fcntl. The default pipe
// size is used, which only costs some extra latency when the audio server
// stalls.
func setPipeSize(f *os.File, size int) error {
	return nil
}
