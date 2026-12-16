//go:build windows

package audio

import (
	"context"
	"fmt"
	"runtime"
	"sync"
	"sync/atomic"
	"time"
	"unsafe"

	"github.com/go-ole/go-ole"
	"github.com/moutend/go-wca/pkg/wca"

	"github.com/apot4711-web/sawt-plus/internal/config"
)

const (
	// bufferDuration is the shared-mode engine buffer in 100 ns units (60 ms).
	// It covers three 20 ms network frames plus slack for jitter.
	bufferDuration = 60 * 10000
	// waitTimeout is WAIT_TIMEOUT. Waiting with a timeout keeps Close and
	// context cancellation responsive instead of blocking forever.
	waitTimeout = 0x102
	// queueFrames is the number of 20 ms frames buffered between the network
	// reader and the audio engine before frames are dropped.
	queueFrames = 48
)

// Source writes PCM into a virtual cable's playback endpoint (VB-CABLE
// "CABLE Input") with WASAPI shared mode. Applications then record from the
// matching "CABLE Output" endpoint.
type Source struct {
	cfg    config.AudioConfig
	device Device
	match  string

	queue *frameQueue
	done  chan struct{}
	wg    sync.WaitGroup

	closeOnce sync.Once
	closed    atomic.Bool
	written   atomic.Uint64
	dropped   atomic.Uint64
	readers   atomic.Int32
}

// NewSource validates that the configured endpoint exists and is enabled.
// The actual WASAPI client is opened by Start, on its own COM thread.
func NewSource(cfg config.AudioConfig) (*Source, error) {
	devices, err := ListDevices()
	if err != nil {
		return nil, err
	}
	dev, ok := MatchDevice(devices, cfg.DeviceMatch)
	if !ok {
		return nil, MissingDeviceError(cfg.DeviceMatch, devices)
	}
	if !dev.Active {
		return nil, fmt.Errorf("audio device %q is %s; enable it in the Windows sound settings",
			dev.DisplayName(), dev.State)
	}
	return &Source{
		cfg:    cfg,
		device: dev,
		match:  cfg.DeviceMatch,
		queue:  newFrameQueue(queueFrames),
		done:   make(chan struct{}),
	}, nil
}

func (s *Source) Name() string { return s.device.DisplayName() }

func (s *Source) FIFO() string { return "" }

// Start opens the endpoint and begins rendering. Setup happens on the render
// goroutine because Core Audio objects are bound to a COM-initialised thread.
func (s *Source) Start(ctx context.Context) error {
	ready := make(chan error, 1)
	s.wg.Add(1)
	go s.run(ctx, ready)
	if err := <-ready; err != nil {
		s.wg.Wait()
		return err
	}
	return nil
}

func (s *Source) run(ctx context.Context, ready chan<- error) {
	defer s.wg.Done()

	// COM objects must be created and used on one initialised thread.
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	owned, err := comInit()
	if err != nil {
		ready <- fmt.Errorf("initialise COM: %w", err)
		return
	}
	if owned {
		defer ole.CoUninitialize()
	}

	first := true
	for {
		st, err := openStream(s.match, s.cfg)
		if err != nil {
			if first {
				ready <- err
				return
			}
			if !sleepOrDone(ctx, s.done, time.Second) {
				return
			}
			continue
		}
		if first {
			first = false
			s.readers.Store(1)
			ready <- nil
		}
		s.pump(ctx, st)
		s.readers.Store(0)
		st.close()
		if s.stopped(ctx) {
			return
		}
		// The device was invalidated or the engine failed: try once more.
		if !sleepOrDone(ctx, s.done, 500*time.Millisecond) {
			return
		}
	}
}

// pump feeds the render buffer whenever the engine asks for data. It returns
// on cancellation, Close, or a fatal WASAPI error (the caller reopens).
func (s *Source) pump(ctx context.Context, st *stream) {
	var pending []byte
	for {
		if s.closed.Load() || ctx.Err() != nil {
			return
		}
		switch wca.WaitForSingleObject(st.event, 50) {
		case 0:
		case waitTimeout:
			continue
		default:
			return
		}

		var padding uint32
		if err := st.client.GetCurrentPadding(&padding); err != nil {
			return
		}
		frames := st.bufferFrames - padding
		if frames == 0 {
			continue
		}
		want := int(frames) * st.blockAlign
		if len(pending) < want {
			pending = append(pending, s.drain(want-len(pending))...)
		}

		var data *byte
		if err := st.render.GetBuffer(frames, &data); err != nil {
			return
		}
		dst := unsafe.Slice(data, want)
		n := copy(dst, pending)
		clear(dst[n:])
		if err := st.render.ReleaseBuffer(frames, 0); err != nil {
			return
		}
		if n > 0 {
			s.written.Add(uint64(n))
			pending = pending[n:]
		}
	}
}

// drain pulls queued frames without blocking; a short result means the network
// is behind and the engine will get silence for the remainder.
func (s *Source) drain(want int) []byte {
	out := make([]byte, 0, want)
	for len(out) < want {
		frame, ok := s.queue.pop()
		if !ok {
			return out
		}
		out = append(out, frame...)
	}
	return out
}

// Write queues a PCM frame without blocking the network reader.
func (s *Source) Write(pcm []byte) {
	if s.closed.Load() || len(pcm) == 0 {
		return
	}
	frame := append([]byte(nil), pcm...)
	s.queue.push(frame)
}

func (s *Source) Stats() (written, dropped uint64, readers int32) {
	qs := s.queue.stats()
	return s.written.Load(), s.dropped.Load() + qs.Dropped, s.readers.Load()
}

func (s *Source) QueueStats() QueueStats {
	return s.queue.stats()
}

func (s *Source) Close() error {
	s.closeOnce.Do(func() {
		s.closed.Store(true)
		close(s.done)
		s.wg.Wait()
	})
	return nil
}

func (s *Source) stopped(ctx context.Context) bool {
	select {
	case <-s.done:
		return true
	default:
	}
	return ctx.Err() != nil
}

func sleepOrDone(ctx context.Context, done <-chan struct{}, d time.Duration) bool {
	timer := time.NewTimer(d)
	defer timer.Stop()
	select {
	case <-done:
		return false
	case <-ctx.Done():
		return false
	case <-timer.C:
		return true
	}
}

// stream owns one WASAPI client for a single render endpoint.
type stream struct {
	client       *wca.IAudioClient
	render       *wca.IAudioRenderClient
	event        uintptr
	bufferFrames uint32
	blockAlign   int
}

// openStream activates the matching endpoint and starts a shared-mode,
// event-driven stream. Audio is fed in the configured format (48 kHz mono
// s16le); the engine converts it to the device mix format.
func openStream(pattern string, cfg config.AudioConfig) (*stream, error) {
	device, _, err := findDeviceCOM(pattern)
	if err != nil {
		return nil, err
	}
	defer device.Release()

	var client *wca.IAudioClient
	if err := device.Activate(wca.IID_IAudioClient, wca.CLSCTX_ALL, nil, &client); err != nil {
		return nil, fmt.Errorf("open audio client: %w", err)
	}

	rate := cfg.Rate
	if rate <= 0 {
		rate = 48000
	}
	channels := cfg.Channels
	if channels <= 0 {
		channels = 1
	}
	format := &wca.WAVEFORMATEX{
		WFormatTag:      wca.WAVE_FORMAT_PCM,
		NChannels:       uint16(channels),
		NSamplesPerSec:  uint32(rate),
		NAvgBytesPerSec: uint32(rate * channels * 2),
		NBlockAlign:     uint16(channels * 2),
		WBitsPerSample:  16,
	}
	var flags uint32 = wca.AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
		wca.AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
		wca.AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY |
		wca.AUDCLNT_STREAMFLAGS_NOPERSIST
	if err := client.Initialize(wca.AUDCLNT_SHAREMODE_SHARED, flags, bufferDuration, 0, format, nil); err != nil {
		client.Release()
		return nil, fmt.Errorf("initialise audio client (%d Hz, %d ch): %w", rate, channels, err)
	}

	st := &stream{client: client, blockAlign: channels * 2}
	ok := false
	defer func() {
		if !ok {
			st.close()
		}
	}()

	if err := client.GetBufferSize(&st.bufferFrames); err != nil {
		return nil, fmt.Errorf("read buffer size: %w", err)
	}
	if st.bufferFrames == 0 {
		return nil, fmt.Errorf("audio engine returned an empty buffer")
	}

	st.event = wca.CreateEventExA(0, 0, 0, wca.EVENT_MODIFY_STATE|wca.SYNCHRONIZE)
	if st.event == 0 {
		return nil, fmt.Errorf("create audio event failed")
	}
	if err := client.SetEventHandle(st.event); err != nil {
		return nil, fmt.Errorf("set audio event: %w", err)
	}
	if err := client.GetService(wca.IID_IAudioRenderClient, &st.render); err != nil {
		return nil, fmt.Errorf("get render client: %w", err)
	}

	// Prefill silence so Start never underruns before the first frame arrives.
	var data *byte
	if err := st.render.GetBuffer(st.bufferFrames, &data); err != nil {
		return nil, fmt.Errorf("prefill audio buffer: %w", err)
	}
	if err := st.render.ReleaseBuffer(st.bufferFrames, wca.AUDCLNT_BUFFERFLAGS_SILENT); err != nil {
		return nil, fmt.Errorf("prefill audio buffer: %w", err)
	}
	if err := client.Start(); err != nil {
		return nil, fmt.Errorf("start audio client: %w", err)
	}

	ok = true
	return st, nil
}

func (st *stream) close() {
	if st.client != nil {
		_ = st.client.Stop()
	}
	if st.render != nil {
		st.render.Release()
		st.render = nil
	}
	if st.client != nil {
		st.client.Release()
		st.client = nil
	}
	if st.event != 0 {
		_ = wca.CloseHandle(st.event)
		st.event = 0
	}
}

// Available reports whether a usable playback endpoint exists.
func Available(ctx context.Context) error {
	devices, err := ListDevices()
	if err != nil {
		return err
	}
	dev, ok := MatchDevice(devices, DefaultDeviceMatch)
	if !ok {
		return MissingDeviceError(DefaultDeviceMatch, devices)
	}
	if !dev.Active {
		return fmt.Errorf("%s is %s", dev.DisplayName(), dev.State)
	}
	return nil
}
