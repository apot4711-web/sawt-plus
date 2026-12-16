package daemon

import (
	"encoding/json"
	"strings"
	"testing"
	"time"

	"github.com/apot4711-web/sawt-plus/internal/audio"
	"github.com/apot4711-web/sawt-plus/internal/config"
)

func TestApplyQueueStatusPopulated(t *testing.T) {
	now := time.Date(2026, 12, 16, 12, 0, 0, 0, time.UTC)
	oldest := now.Add(-240 * time.Millisecond)
	newest := now.Add(-10 * time.Millisecond)
	var st Status
	applyQueueStatus(&st, audio.QueueStats{
		Depth:    4,
		MaxDepth: 48,
		Capacity: 48,
		Dropped:  3,
		Oldest:   oldest,
		Newest:   newest,
	}, now)
	if st.QueueDepth != 4 || st.QueueMaxDepth != 48 || st.QueueCapacity != 48 || st.QueueDropped != 3 {
		t.Fatalf("queue counts = %+v", st)
	}
	if st.QueueOldestAt == nil || !st.QueueOldestAt.Equal(oldest) {
		t.Fatalf("oldest at = %v, want %v", st.QueueOldestAt, oldest)
	}
	if st.QueueNewestAt == nil || !st.QueueNewestAt.Equal(newest) {
		t.Fatalf("newest at = %v, want %v", st.QueueNewestAt, newest)
	}
	if st.QueueOldestAgeMS == nil || *st.QueueOldestAgeMS != 240 {
		t.Fatalf("oldest age = %v, want 240", st.QueueOldestAgeMS)
	}
	if st.QueueNewestAgeMS == nil || *st.QueueNewestAgeMS != 10 {
		t.Fatalf("newest age = %v, want 10", st.QueueNewestAgeMS)
	}
}

func TestApplyQueueStatusClampsNegativeAge(t *testing.T) {
	now := time.Date(2026, 12, 16, 12, 0, 0, 0, time.UTC)
	future := now.Add(2 * time.Second)
	var st Status
	applyQueueStatus(&st, audio.QueueStats{
		Depth:    1,
		MaxDepth: 1,
		Capacity: 48,
		Oldest:   future,
		Newest:   future,
	}, now)
	if st.QueueOldestAgeMS == nil || *st.QueueOldestAgeMS != 0 {
		t.Fatalf("oldest age = %v, want 0", st.QueueOldestAgeMS)
	}
	if st.QueueNewestAgeMS == nil || *st.QueueNewestAgeMS != 0 {
		t.Fatalf("newest age = %v, want 0", st.QueueNewestAgeMS)
	}
}

func TestApplyQueueStatusEmptyOmitsTimes(t *testing.T) {
	now := time.Date(2026, 12, 16, 12, 0, 0, 0, time.UTC)
	st := Status{State: StateStreaming}
	applyQueueStatus(&st, audio.QueueStats{
		MaxDepth: 12,
		Capacity: 48,
		Dropped:  2,
	}, now)
	if st.QueueDepth != 0 || st.QueueMaxDepth != 12 || st.QueueCapacity != 48 || st.QueueDropped != 2 {
		t.Fatalf("queue counts = %+v", st)
	}
	if st.QueueOldestAt != nil || st.QueueNewestAt != nil ||
		st.QueueOldestAgeMS != nil || st.QueueNewestAgeMS != nil {
		t.Fatalf("empty queue should omit timestamps/ages: %+v", st)
	}
	data, err := json.Marshal(st)
	if err != nil {
		t.Fatal(err)
	}
	js := string(data)
	for _, key := range []string{"queue_oldest_at", "queue_newest_at", "queue_oldest_age_ms", "queue_newest_age_ms"} {
		if strings.Contains(js, key) {
			t.Fatalf("empty queue JSON contains %s: %s", key, js)
		}
	}
	if !strings.Contains(js, `"queue_capacity":48`) || !strings.Contains(js, `"queue_dropped":2`) {
		t.Fatalf("missing queue fields in JSON: %s", js)
	}
}

func TestStatusPopulatesQueueStats(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	d := New(config.Default())
	defer d.Shutdown()
	oldest := time.Now().Add(-150 * time.Millisecond)
	newest := time.Now().Add(-5 * time.Millisecond)
	src := &fakeSource{queueStats: audio.QueueStats{
		Depth:    3,
		MaxDepth: 20,
		Capacity: 48,
		Dropped:  7,
		Oldest:   oldest,
		Newest:   newest,
	}}
	d.source = src

	st := d.Status()
	if st.QueueDepth != 3 || st.QueueMaxDepth != 20 || st.QueueCapacity != 48 || st.QueueDropped != 7 {
		t.Fatalf("status queue counts = %+v", st)
	}
	if st.QueueOldestAt == nil || !st.QueueOldestAt.Equal(oldest) {
		t.Fatalf("status oldest at = %v, want %v", st.QueueOldestAt, oldest)
	}
	if st.QueueNewestAt == nil || !st.QueueNewestAt.Equal(newest) {
		t.Fatalf("status newest at = %v, want %v", st.QueueNewestAt, newest)
	}
	if st.QueueOldestAgeMS == nil || *st.QueueOldestAgeMS < 150 {
		t.Fatalf("status oldest age = %v, want >= 150", st.QueueOldestAgeMS)
	}
	if st.QueueNewestAgeMS == nil || *st.QueueNewestAgeMS < 5 {
		t.Fatalf("status newest age = %v, want >= 5", st.QueueNewestAgeMS)
	}
}
