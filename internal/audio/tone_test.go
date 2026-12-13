package audio

import (
	"math"
	"testing"
)

func TestTone(t *testing.T) {
	const (
		rate     = 48000
		channels = 1
		hz       = 440.0
	)
	buf := make([]byte, rate/10*channels*2) // 100 ms
	var phase float64
	Tone(buf, rate, channels, hz, &phase)

	if rms := RMS(buf); rms < 0.1 || rms > 0.2 {
		t.Fatalf("RMS = %v, want about 0.14 for a 0.2 amplitude sine", rms)
	}
	if phase == 0 {
		t.Fatal("phase did not advance")
	}

	// A full second must wrap the phase back into one period range.
	var p float64
	oneSecond := make([]byte, rate*channels*2)
	Tone(oneSecond, rate, channels, hz, &p)
	if p < 0 || p > 2*math.Pi {
		t.Fatalf("phase %v out of range", p)
	}
}

func TestToneIgnoresBadInput(t *testing.T) {
	buf := []byte{1, 2, 3, 4}
	var phase float64
	Tone(buf, 0, 1, 440, &phase)
	if buf[0] != 1 || buf[1] != 2 {
		t.Fatal("Tone wrote to the buffer with an invalid rate")
	}
}
