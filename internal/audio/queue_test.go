package audio

import (
	"testing"
	"time"
)

func TestQueueDropsOldest(t *testing.T) {
	q := newFrameQueue(2)
	base := time.Date(2026, 12, 16, 10, 0, 0, 0, time.UTC)
	for i, s := range []string{"one", "two", "three"} {
		q.pushAt([]byte(s), base.Add(time.Duration(i)*time.Millisecond))
	}
	first, ok := q.pop()
	if !ok {
		t.Fatal("pop returned no frame")
	}
	second, ok := q.pop()
	if !ok {
		t.Fatal("pop returned no frame")
	}
	if string(first) != "two" || string(second) != "three" {
		t.Fatalf("queue = %q,%q; want two,three (oldest dropped)", first, second)
	}
	st := q.stats()
	if st.Dropped != 1 {
		t.Fatalf("dropped = %d, want 1", st.Dropped)
	}
	if _, ok := q.pop(); ok {
		t.Fatal("queue should be empty after draining")
	}
}

func TestQueueKeepsOrderWhenNotFull(t *testing.T) {
	q := newFrameQueue(3)
	for _, s := range []string{"a", "b", "c"} {
		q.push([]byte(s))
	}
	for _, want := range []string{"a", "b", "c"} {
		got, ok := q.pop()
		if !ok || string(got) != want {
			t.Fatalf("got %q (ok=%v), want %q", got, ok, want)
		}
	}
	if st := q.stats(); st.Dropped != 0 || st.Depth != 0 {
		t.Fatalf("stats = %+v, want empty with 0 dropped", st)
	}
}

func TestQueueBurstKeepsNewest(t *testing.T) {
	q := newFrameQueue(4)
	base := time.Date(2026, 12, 16, 10, 0, 0, 0, time.UTC)
	for i := 0; i < 100; i++ {
		q.pushAt([]byte{byte(i)}, base.Add(time.Duration(i)*time.Millisecond))
	}
	st := q.stats()
	if st.Depth != 4 || st.Capacity != 4 || st.MaxDepth != 4 || st.Dropped != 96 {
		t.Fatalf("stats = %+v; want depth 4, cap 4, max 4, dropped 96", st)
	}
	if !st.Oldest.Equal(base.Add(96 * time.Millisecond)) {
		t.Fatalf("oldest = %v, want frame 96 timestamp", st.Oldest)
	}
	if !st.Newest.Equal(base.Add(99 * time.Millisecond)) {
		t.Fatalf("newest = %v, want frame 99 timestamp", st.Newest)
	}
	// The four newest frames (96..99) must be the ones left in the queue.
	for want := byte(96); want <= 99; want++ {
		got, ok := q.pop()
		if !ok || got[0] != want {
			t.Fatalf("got frame %v (ok=%v), want %d", got, ok, want)
		}
	}
}

func TestQueueStatsDepthMaxAndEmpty(t *testing.T) {
	q := newFrameQueue(3)
	st := q.stats()
	if st.Depth != 0 || st.MaxDepth != 0 || st.Capacity != 3 || st.Dropped != 0 ||
		!st.Oldest.IsZero() || !st.Newest.IsZero() {
		t.Fatalf("initial stats = %+v", st)
	}
	t0 := time.Unix(100, 0)
	t1 := time.Unix(101, 0)
	q.pushAt([]byte("a"), t0)
	if st := q.stats(); st.Depth != 1 || st.MaxDepth != 1 || !st.Oldest.Equal(t0) || !st.Newest.Equal(t0) {
		t.Fatalf("after one push stats = %+v", st)
	}
	q.pushAt([]byte("b"), t1)
	if st := q.stats(); st.Depth != 2 || st.MaxDepth != 2 || !st.Oldest.Equal(t0) || !st.Newest.Equal(t1) {
		t.Fatalf("after two pushes stats = %+v", st)
	}
	if _, ok := q.pop(); !ok {
		t.Fatal("pop failed")
	}
	if st := q.stats(); st.Depth != 1 || st.MaxDepth != 2 || !st.Oldest.Equal(t1) || !st.Newest.Equal(t1) {
		t.Fatalf("after pop stats = %+v (max depth must persist)", st)
	}
	if _, ok := q.pop(); !ok {
		t.Fatal("pop failed")
	}
	if st := q.stats(); st.Depth != 0 || st.MaxDepth != 2 || !st.Oldest.IsZero() || !st.Newest.IsZero() {
		t.Fatalf("empty stats = %+v", st)
	}
}

func TestQueuePopWaitWakesOnPush(t *testing.T) {
	q := newFrameQueue(2)
	done := make(chan struct{})
	type result struct {
		frame []byte
		ok    bool
	}
	res := make(chan result, 1)
	go func() {
		frame, ok := q.popWait(done)
		res <- result{frame, ok}
	}()
	time.Sleep(20 * time.Millisecond)
	q.push([]byte("wake"))
	select {
	case r := <-res:
		if !r.ok || string(r.frame) != "wake" {
			t.Fatalf("popWait = %q, %v; want wake, true", r.frame, r.ok)
		}
	case <-time.After(time.Second):
		t.Fatal("popWait did not wake on push")
	}
}

func TestQueuePopWaitStopsOnDone(t *testing.T) {
	q := newFrameQueue(2)
	done := make(chan struct{})
	res := make(chan bool, 1)
	go func() {
		_, ok := q.popWait(done)
		res <- ok
	}()
	time.Sleep(20 * time.Millisecond)
	close(done)
	select {
	case ok := <-res:
		if ok {
			t.Fatal("popWait returned a frame after done was closed")
		}
	case <-time.After(time.Second):
		t.Fatal("popWait did not exit on done")
	}
}
