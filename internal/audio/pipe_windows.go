//go:build windows

package audio

import (
	"context"
	"errors"

	"github.com/apot4711-web/sawt-plus/internal/config"
)

// Windows has no PipeWire/PulseAudio pipe source, so the PCM sinks into a
// virtual audio cable device instead (VB-Audio Cable, VoiceMeeter, ...).
// That backend is not implemented yet; until it is, the daemon still runs
// (web UI, discovery, pairing, ADB transport) and connecting a phone reports
// this error instead of silently pretending to play audio.
var ErrUnsupportedPlatform = errors.New(
	"no audio output backend on Windows yet: install a virtual audio cable " +
		"(e.g. VB-Audio Cable) — Sawt+ cannot open a microphone device without one")

// Source mirrors the Unix pipe source API on Windows. Start always fails with
// ErrUnsupportedPlatform.
type Source struct {
	cfg config.AudioConfig
}

// NewSource reports that no Windows audio backend is available yet.
func NewSource(cfg config.AudioConfig) (*Source, error) {
	return nil, ErrUnsupportedPlatform
}

func (s *Source) Name() string { return s.cfg.SourceName }

func (s *Source) FIFO() string { return "" }

func (s *Source) Start(ctx context.Context) error { return ErrUnsupportedPlatform }

func (s *Source) Write(pcm []byte) {}

func (s *Source) Stats() (written, dropped uint64, readers int32) { return 0, 0, 0 }

func (s *Source) Close() error { return nil }
