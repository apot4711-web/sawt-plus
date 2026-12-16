use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

/// Capacity matches the Go daemon after the queue bound: 8 frames = 160 ms.
pub const QUEUE_CAPACITY: usize = 8;

#[derive(Debug, Clone)]
pub struct QueuedFrame {
    pub data: Vec<u8>,
    pub at: Instant,
    pub wall: SystemTime,
}

#[derive(Debug, Clone)]
pub struct QueueStats {
    pub depth: usize,
    pub max_depth: usize,
    pub capacity: usize,
    pub dropped: u64,
    pub oldest: Option<Instant>,
    pub newest: Option<Instant>,
    pub oldest_wall: Option<SystemTime>,
    pub newest_wall: Option<SystemTime>,
}

impl QueueStats {
    /// Age in milliseconds, clamped to zero if `now` is before the timestamp.
    pub fn oldest_age_ms(&self, now: Instant) -> Option<u64> {
        self.oldest
            .map(|at| now.saturating_duration_since(at).as_millis() as u64)
    }

    /// Age in milliseconds, clamped to zero if `now` is before the timestamp.
    pub fn newest_age_ms(&self, now: Instant) -> Option<u64> {
        self.newest
            .map(|at| now.saturating_duration_since(at).as_millis() as u64)
    }
}

struct Inner {
    buf: VecDeque<QueuedFrame>,
    max_depth: usize,
    dropped: u64,
    shutdown: bool,
}

/// Bounded, thread-safe FIFO of PCM frames. When full, pushes drop the OLDEST
/// frame so the newest audio keeps flowing while queued latency stays bounded.
pub struct FrameQueue {
    inner: Mutex<Inner>,
    cv: Condvar,
    capacity: usize,
}

impl FrameQueue {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            inner: Mutex::new(Inner {
                buf: VecDeque::with_capacity(capacity),
                max_depth: 0,
                dropped: 0,
                shutdown: false,
            }),
            cv: Condvar::new(),
            capacity,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[allow(dead_code)]
    pub fn push(&self, frame: Vec<u8>) {
        self.push_at(frame, Instant::now());
    }

    pub fn push_at(&self, frame: Vec<u8>, at: Instant) {
        self.push_at_wall(frame, at, SystemTime::now());
    }

    pub fn push_at_wall(&self, frame: Vec<u8>, at: Instant, wall: SystemTime) {
        let mut inner = self.lock();
        if inner.shutdown {
            return;
        }
        if inner.buf.len() == self.capacity {
            inner.buf.pop_front();
            inner.dropped += 1;
        }
        inner.buf.push_back(QueuedFrame {
            data: frame,
            at,
            wall,
        });
        if inner.buf.len() > inner.max_depth {
            inner.max_depth = inner.buf.len();
        }
        drop(inner);
        self.cv.notify_one();
    }

    #[allow(dead_code)]
    pub fn pop(&self) -> Option<QueuedFrame> {
        self.lock().buf.pop_front()
    }

    /// Waits for a frame, or returns `None` once shutdown has been requested.
    pub fn pop_wait(&self) -> Option<QueuedFrame> {
        let mut inner = self.lock();
        loop {
            if inner.shutdown {
                return None;
            }
            if let Some(frame) = inner.buf.pop_front() {
                return Some(frame);
            }
            inner = self.cv.wait(inner).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn shutdown(&self) {
        let mut inner = self.lock();
        inner.shutdown = true;
        drop(inner);
        self.cv.notify_all();
    }

    /// Allows the queue to be used again after a Source restart (Go's source
    /// uses a fresh `done` channel per Start while keeping its queue).
    pub fn reopen(&self) {
        let mut inner = self.lock();
        inner.shutdown = false;
    }

    pub fn stats(&self) -> QueueStats {
        let inner = self.lock();
        QueueStats {
            depth: inner.buf.len(),
            max_depth: inner.max_depth,
            capacity: self.capacity,
            dropped: inner.dropped,
            oldest: inner.buf.front().map(|f| f.at),
            newest: inner.buf.back().map(|f| f.at),
            oldest_wall: inner.buf.front().map(|f| f.wall),
            newest_wall: inner.buf.back().map(|f| f.wall),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    const FRAME_INTERVAL: Duration = Duration::from_millis(20);

    #[test]
    fn drops_oldest_and_counts_drop() {
        let q = FrameQueue::new(2);
        let base = Instant::now();
        for (i, s) in ["one", "two", "three"].iter().enumerate() {
            q.push_at(
                s.as_bytes().to_vec(),
                base + Duration::from_millis(i as u64),
            );
        }
        let first = q.pop().unwrap();
        let second = q.pop().unwrap();
        assert_eq!(first.data, b"two");
        assert_eq!(second.data, b"three");
        assert_eq!(q.stats().dropped, 1);
        assert!(q.pop().is_none());
    }

    #[test]
    fn keeps_order_when_not_full() {
        let q = FrameQueue::new(3);
        for s in ["a", "b", "c"] {
            q.push(s.as_bytes().to_vec());
        }
        for want in ["a", "b", "c"] {
            assert_eq!(q.pop().unwrap().data, want.as_bytes());
        }
        let st = q.stats();
        assert_eq!(st.dropped, 0);
        assert_eq!(st.depth, 0);
    }

    #[test]
    fn burst_of_100_keeps_newest_8_and_counts_92_drops() {
        let q = FrameQueue::new(QUEUE_CAPACITY);
        let base = Instant::now();
        for i in 0..100u64 {
            q.push_at(vec![i as u8], base + Duration::from_millis(i * 20));
        }
        let st = q.stats();
        assert_eq!(st.depth, 8);
        assert_eq!(st.max_depth, 8);
        assert_eq!(st.capacity, 8);
        assert_eq!(st.dropped, 92);
        assert_eq!(st.oldest, Some(base + Duration::from_millis(92 * 20)));
        assert_eq!(st.newest, Some(base + Duration::from_millis(99 * 20)));
        for want in 92..100u8 {
            let got = q.pop().unwrap();
            assert_eq!(got.data, vec![want]);
        }
        assert!(q.pop().is_none());
    }

    #[test]
    fn stats_track_depth_max_and_empty() {
        let q = FrameQueue::new(3);
        let st = q.stats();
        assert_eq!(st.depth, 0);
        assert_eq!(st.max_depth, 0);
        assert_eq!(st.capacity, 3);
        assert_eq!(st.dropped, 0);
        assert!(st.oldest.is_none());
        assert!(st.newest.is_none());
        assert!(st.oldest_wall.is_none());
        assert!(st.newest_wall.is_none());

        let base = Instant::now();
        let t0 = base + Duration::from_secs(100);
        let t1 = base + Duration::from_secs(101);
        q.push_at(b"a".to_vec(), t0);
        let st = q.stats();
        assert_eq!(st.depth, 1);
        assert_eq!(st.max_depth, 1);
        assert_eq!(st.oldest, Some(t0));
        assert_eq!(st.newest, Some(t0));
        q.push_at(b"b".to_vec(), t1);
        let st = q.stats();
        assert_eq!(st.depth, 2);
        assert_eq!(st.max_depth, 2);
        assert_eq!(st.oldest, Some(t0));
        assert_eq!(st.newest, Some(t1));
        q.pop();
        let st = q.stats();
        assert_eq!(st.depth, 1);
        assert_eq!(st.max_depth, 2);
        assert_eq!(st.oldest, Some(t1));
        assert_eq!(st.newest, Some(t1));
        q.pop();
        let st = q.stats();
        assert_eq!(st.depth, 0);
        assert_eq!(st.max_depth, 2);
        assert!(st.oldest.is_none());
        assert!(st.newest.is_none());
    }

    #[test]
    fn ages_are_computed_from_passed_now_and_clamped() {
        let q = FrameQueue::new(8);
        let base = Instant::now();
        q.push_at(b"old".to_vec(), base + Duration::from_millis(100));
        q.push_at(b"new".to_vec(), base + Duration::from_millis(400));
        let st = q.stats();
        let now = base + Duration::from_millis(550);
        assert_eq!(st.oldest_age_ms(now), Some(450));
        assert_eq!(st.newest_age_ms(now), Some(150));
        assert_eq!(st.oldest_age_ms(base), Some(0));
        assert_eq!(st.newest_age_ms(base), Some(0));

        let empty = FrameQueue::new(8).stats();
        assert_eq!(empty.oldest_age_ms(now), None);
        assert_eq!(empty.newest_age_ms(now), None);
    }

    #[test]
    fn pop_wait_wakes_on_push() {
        let q = Arc::new(FrameQueue::new(2));
        let (tx, rx) = mpsc::channel();
        let worker = Arc::clone(&q);
        let handle = thread::spawn(move || {
            let frame = worker.pop_wait();
            let _ = tx.send(frame.map(|f| f.data));
        });
        thread::sleep(Duration::from_millis(20));
        q.push(b"wake".to_vec());
        let got = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(got, Some(b"wake".to_vec()));
        handle.join().unwrap();
    }

    #[test]
    fn pop_wait_stops_on_shutdown_and_reopens() {
        let q = Arc::new(FrameQueue::new(2));
        let (tx, rx) = mpsc::channel();
        let worker = Arc::clone(&q);
        let handle = thread::spawn(move || {
            let frame = worker.pop_wait();
            let _ = tx.send(frame.is_some());
        });
        thread::sleep(Duration::from_millis(20));
        q.shutdown();
        let got = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(!got);
        handle.join().unwrap();
        // After reopen, pushes are accepted again.
        q.reopen();
        q.push(b"again".to_vec());
        assert_eq!(q.pop().unwrap().data, b"again");
    }

    #[test]
    fn equal_rate_after_burst_stays_bounded_at_8() {
        let q = FrameQueue::new(QUEUE_CAPACITY);
        let base = Instant::now();
        const BURST: u64 = 100;
        for i in 0..BURST {
            q.push_at(vec![i as u8], base + FRAME_INTERVAL * i as u32);
        }

        let max_age = Duration::from_millis((QUEUE_CAPACITY as u64 - 1) * 20);
        let start_pop = BURST - QUEUE_CAPACITY as u64;
        for (next_pop, i) in (start_pop..).zip(BURST..BURST + 64) {
            let got = q.pop().unwrap();
            assert_eq!(got.data, vec![next_pop as u8]);

            let pushed_at = base + FRAME_INTERVAL * i as u32;
            q.push_at(vec![i as u8], pushed_at);
            let st = q.stats();
            assert_eq!(st.depth, QUEUE_CAPACITY);
            assert_eq!(st.max_depth, QUEUE_CAPACITY);
            assert_eq!(st.capacity, QUEUE_CAPACITY);
            assert_eq!(st.dropped, BURST - QUEUE_CAPACITY as u64);
            let age = pushed_at.saturating_duration_since(st.oldest.unwrap());
            assert!(age <= max_age, "oldest logical age {age:?} > {max_age:?}");
        }
    }
}
