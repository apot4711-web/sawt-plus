package audio

import "sync/atomic"

// enqueueLatest queues frame for the audio writer and, when the queue is
// full, drops the OLDEST queued frame so the newest audio keeps flowing.
//
// Dropping the newest (the previous behaviour) leaves stale audio at the
// head of the FIFO: after a network burst fills the queue, every new frame
// is discarded while the writer plays the old ones, so the stream can stay
// up to queueFrames*20 ms behind for the rest of the session. Dropping the
// oldest bounds that to one frame and lets the queue recover.
func enqueueLatest(ch chan []byte, frame []byte, dropped *atomic.Uint64) {
	for attempt := 0; attempt < 3; attempt++ {
		select {
		case ch <- frame:
			return
		default:
		}
		// Full: discard the oldest frame and try again. The writer may
		// consume a frame between the two selects, which is why the loop
		// retries instead of assuming the queue is still full.
		select {
		case <-ch:
			dropped.Add(1)
		default:
		}
	}
	dropped.Add(1)
}
