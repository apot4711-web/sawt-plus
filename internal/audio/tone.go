package audio

import (
	"encoding/binary"
	"math"
)

// Tone fills 16-bit little-endian PCM with a sine wave and advances phase.
// The same sample is written to every channel, which is enough for a wiring
// self-test. Amplitude is kept low (about -14 dBFS) so the test is audible but
// not startling.
func Tone(pcm []byte, rate, channels int, hz float64, phase *float64) {
	if rate <= 0 || channels <= 0 || len(pcm) < 2 {
		return
	}
	step := 2 * math.Pi * hz / float64(rate)
	for i := 0; i+1 < len(pcm); i += 2 {
		s := int16(math.Sin(*phase) * 0.2 * 32767)
		binary.LittleEndian.PutUint16(pcm[i:], uint16(s))
		*phase += step
		if *phase > 2*math.Pi {
			*phase -= 2 * math.Pi
		}
	}
}
