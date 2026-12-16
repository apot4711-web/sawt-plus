package audio

import (
	"sync"
	"time"
)

// queueFrames is the number of 20 ms PCM frames buffered between the network
// reader and the audio writer. 8 frames = 160 ms bounds queued-audio latency
// (down from 48 frames = 960 ms), absorbs normal jitter, and drops the oldest
// frame on bursts; the wire protocol is unchanged.
const queueFrames = 8

// QueueStats is a snapshot of the frame queue between the network reader and
// the audio writer. Oldest and Newest are the enqueue timestamps of the frames
// currently at the head and tail of the queue; they are zero when Depth is 0.
type QueueStats struct {
	Depth    int
	MaxDepth int
	Capacity int
	Dropped  uint64
	Oldest   time.Time
	Newest   time.Time
}

type queuedFrame struct {
	data []byte
	at   time.Time
}

// frameQueue is a bounded, thread-safe FIFO of PCM frames. When full it drops
// the OLDEST frame so the newest audio keeps flowing.
//
// Dropping the newest (the previous behaviour) leaves stale audio at the
// head of the FIFO: after a network burst fills the queue, every new frame
// is discarded while the writer plays the old ones, so the stream can stay
// up to capacity*20 ms behind for the rest of the session. Dropping the
// oldest bounds that, and the default queueFrames capacity caps queued-audio
// latency at queueFrames*20 ms.
type frameQueue struct {
	mu       sync.Mutex
	buf      []queuedFrame
	head     int
	count    int
	maxDepth int
	dropped  uint64
	notify   chan struct{}
}

func newFrameQueue(capacity int) *frameQueue {
	if capacity <= 0 {
		capacity = 1
	}
	return &frameQueue{
		buf:    make([]queuedFrame, capacity),
		notify: make(chan struct{}, 1),
	}
}

// push queues frame with the current host time as its enqueue timestamp.
func (q *frameQueue) push(frame []byte) {
	q.pushAt(frame, time.Now())
}

func (q *frameQueue) pushAt(frame []byte, at time.Time) {
	q.mu.Lock()
	if q.count == len(q.buf) {
		q.buf[q.head] = queuedFrame{}
		q.head = (q.head + 1) % len(q.buf)
		q.count--
		q.dropped++
	}
	idx := (q.head + q.count) % len(q.buf)
	q.buf[idx] = queuedFrame{data: frame, at: at}
	q.count++
	if q.count > q.maxDepth {
		q.maxDepth = q.count
	}
	q.mu.Unlock()

	select {
	case q.notify <- struct{}{}:
	default:
	}
}

// pop removes the oldest frame without blocking.
func (q *frameQueue) pop() ([]byte, bool) {
	q.mu.Lock()
	defer q.mu.Unlock()
	if q.count == 0 {
		return nil, false
	}
	f := q.buf[q.head]
	q.buf[q.head] = queuedFrame{}
	q.head = (q.head + 1) % len(q.buf)
	q.count--
	return f.data, true
}

// popWait removes the oldest frame, waiting efficiently for a push or until
// done is closed. It returns ok=false when done is closed.
func (q *frameQueue) popWait(done <-chan struct{}) ([]byte, bool) {
	for {
		select {
		case <-done:
			return nil, false
		default:
		}
		if frame, ok := q.pop(); ok {
			return frame, true
		}
		select {
		case <-done:
			return nil, false
		case <-q.notify:
		}
	}
}

func (q *frameQueue) stats() QueueStats {
	q.mu.Lock()
	defer q.mu.Unlock()
	st := QueueStats{
		Depth:    q.count,
		MaxDepth: q.maxDepth,
		Capacity: len(q.buf),
		Dropped:  q.dropped,
	}
	if q.count > 0 {
		st.Oldest = q.buf[q.head].at
		st.Newest = q.buf[(q.head+q.count-1)%len(q.buf)].at
	}
	return st
}
