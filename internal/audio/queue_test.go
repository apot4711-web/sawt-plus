package audio

import (
	"sync/atomic"
	"testing"
)

func TestEnqueueLatestDropsOldest(t *testing.T) {
	ch := make(chan []byte, 2)
	var dropped atomic.Uint64
	for _, s := range []string{"one", "two", "three"} {
		enqueueLatest(ch, []byte(s), &dropped)
	}
	first, second := <-ch, <-ch
	if string(first) != "two" || string(second) != "three" {
		t.Fatalf("queue = %q,%q; want two,three (oldest dropped)", first, second)
	}
	if got := dropped.Load(); got != 1 {
		t.Fatalf("dropped = %d, want 1", got)
	}
	if len(ch) != 0 {
		t.Fatalf("queue should be empty after draining, has %d", len(ch))
	}
}

func TestEnqueueLatestKeepsOrderWhenNotFull(t *testing.T) {
	ch := make(chan []byte, 3)
	var dropped atomic.Uint64
	for _, s := range []string{"a", "b", "c"} {
		enqueueLatest(ch, []byte(s), &dropped)
	}
	for _, want := range []string{"a", "b", "c"} {
		if got := string(<-ch); got != want {
			t.Fatalf("got %q, want %q", got, want)
		}
	}
	if got := dropped.Load(); got != 0 {
		t.Fatalf("dropped = %d, want 0", got)
	}
}

func TestEnqueueLatestBurstKeepsNewest(t *testing.T) {
	ch := make(chan []byte, 4)
	var dropped atomic.Uint64
	for i := 0; i < 100; i++ {
		enqueueLatest(ch, []byte{byte(i)}, &dropped)
	}
	// The four newest frames (96..99) must be the ones left in the queue.
	for want := byte(96); want <= 99; want++ {
		if got := (<-ch)[0]; got != want {
			t.Fatalf("got frame %d, want %d", got, want)
		}
	}
	if got := dropped.Load(); got != 96 {
		t.Fatalf("dropped = %d, want 96", got)
	}
}
