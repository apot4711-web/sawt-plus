//! Windows audio output through WASAPI (shared mode, event-driven) into the
//! VB-CABLE `CABLE Input` render endpoint. The COM plumbing lives in
//! `win_shim.c`; this module owns the queue, pump loop, reopen-on-change logic
//! and diagnostics.

use crate::audio::{
    self, drain_pending, fill_render_buffer, missing_device_error, AudioDiagnostics, AudioSink,
    Device, SourceStats, WriterSnapshot, WriterStats, DEFAULT_DEVICE_MATCH, WASAPI_BUFFER_MS,
};
use crate::config::AudioConfig;
use crate::queue::{FrameQueue, QueueStats, QUEUE_CAPACITY};
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_uint, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[repr(C)]
#[derive(Clone, Copy)]
struct SawtAudioDevice {
    id: [c_char; 512],
    name: [c_char; 256],
    adapter: [c_char; 256],
    state: c_int,
}

type SawtDeviceCb = Option<extern "C" fn(*mut c_void)>;

#[repr(C)]
struct SawtWasapiStream {
    _private: [u8; 0],
}

extern "C" {
    fn sawt_com_init() -> c_int;
    fn sawt_com_uninit();
    fn sawt_wasapi_list(out: *mut SawtAudioDevice, max_count: c_int) -> c_int;
    fn sawt_wasapi_open(
        device_id_utf8: *const c_char,
        sample_rate: c_int,
        channels: c_int,
        buffer_ms: c_int,
        cb: SawtDeviceCb,
        cb_ctx: *mut c_void,
        out: *mut *mut SawtWasapiStream,
        errbuf: *mut c_char,
        errlen: usize,
    ) -> c_int;
    fn sawt_wasapi_start(stream: *mut SawtWasapiStream) -> c_int;
    fn sawt_wasapi_stop(stream: *mut SawtWasapiStream) -> c_int;
    fn sawt_wasapi_close(stream: *mut SawtWasapiStream) -> c_int;
    fn sawt_wasapi_wait(stream: *mut SawtWasapiStream, timeout_ms: c_int) -> c_int;
    fn sawt_wasapi_buffer_frames(stream: *mut SawtWasapiStream, frames: *mut c_uint) -> c_int;
    fn sawt_wasapi_padding(stream: *mut SawtWasapiStream, padding: *mut c_uint) -> c_int;
    fn sawt_wasapi_render(
        stream: *mut SawtWasapiStream,
        pcm_s16le: *const u8,
        frames: c_uint,
    ) -> c_int;
    fn sawt_wasapi_stream_latency_ms(stream: *mut SawtWasapiStream, ms: *mut f64) -> c_int;
}

/// Set by the WASAPI notification callback. The pump loop observes it and
/// reopens the stream on device/service changes.
static DEVICE_CHANGED: AtomicBool = AtomicBool::new(false);

extern "C" fn device_changed_cb(_ctx: *mut c_void) {
    DEVICE_CHANGED.store(true, Ordering::SeqCst);
}

fn c_array_to_string(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn map_state(raw: c_int) -> (&'static str, bool) {
    let raw = raw as u32;
    if raw & 0x1 != 0 {
        ("active", true)
    } else if raw & 0x2 != 0 {
        ("disabled", false)
    } else if raw & 0x4 != 0 {
        ("not present", false)
    } else if raw & 0x8 != 0 {
        ("unplugged", false)
    } else {
        ("unknown", false)
    }
}

fn list_devices_inner() -> Result<Vec<Device>, String> {
    const MAX_DEVICES: usize = 64;
    let mut out: [SawtAudioDevice; MAX_DEVICES] = unsafe { std::mem::zeroed() };
    let count = unsafe { sawt_wasapi_list(out.as_mut_ptr(), MAX_DEVICES as c_int) };
    if count < 0 {
        return Err(format!("WASAPI enumerate failed: 0x{:08X}", count as u32));
    }
    let count = (count as usize).min(MAX_DEVICES);
    let mut devices = Vec::with_capacity(count);
    for slot in out.iter().take(count) {
        let id = c_array_to_string(&slot.id);
        let name = c_array_to_string(&slot.name);
        let adapter = c_array_to_string(&slot.adapter);
        let (state, active) = map_state(slot.state);
        devices.push(Device {
            id,
            name,
            adapter,
            state: state.to_string(),
            active,
        });
    }
    Ok(devices)
}

pub fn list_devices() -> Result<Vec<Device>, String> {
    unsafe {
        let hr = sawt_com_init();
        if hr < 0 {
            return Err(format!("WASAPI COM init failed: 0x{:08X}", hr as u32));
        }
        let result = list_devices_inner();
        sawt_com_uninit();
        result
    }
}

pub fn available() -> Result<(), String> {
    let devices = list_devices()?;
    let (matched, found) = audio::match_device(&devices, DEFAULT_DEVICE_MATCH);
    if !found {
        return Err(missing_device_error(DEFAULT_DEVICE_MATCH, &devices));
    }
    if !matched.active {
        return Err(format!(
            "audio device \"{}\" is {}; enable it in the Windows sound settings",
            matched.display_name(),
            matched.state
        ));
    }
    Ok(())
}

fn resolve_active_device(pattern: &str) -> Result<Device, String> {
    let devices = list_devices().map_err(|e| format!("WASAPI enumerate failed: {e}"))?;
    let (matched, found) = audio::match_device(&devices, pattern);
    if !found {
        return Err(missing_device_error(pattern, &devices));
    }
    if !matched.active {
        return Err(format!(
            "audio device \"{}\" is {}; enable it in the Windows sound settings",
            matched.display_name(),
            matched.state
        ));
    }
    Ok(matched)
}

fn with_diag<F: FnOnce(&mut AudioDiagnostics)>(diag: &Arc<Mutex<AudioDiagnostics>>, f: F) {
    let mut d = diag.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut d);
}

struct EngineCtx {
    cfg: AudioConfig,
    queue: Arc<FrameQueue>,
    stats: Arc<WriterStats>,
    readers: Arc<AtomicI32>,
    closed: Arc<AtomicBool>,
    diag: Arc<Mutex<AudioDiagnostics>>,
}

pub struct WindowsSource {
    cfg: AudioConfig,
    #[allow(dead_code)]
    device_id: String,
    device_name: String,
    device_display: String,
    queue: Arc<FrameQueue>,
    stats: Arc<WriterStats>,
    readers: Arc<AtomicI32>,
    closed: Arc<AtomicBool>,
    diag: Arc<Mutex<AudioDiagnostics>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl WindowsSource {
    pub fn new(cfg: &AudioConfig) -> Result<Self, String> {
        let devices = list_devices()?;
        let pattern = cfg.device_match.trim();
        let pattern = if pattern.is_empty() {
            DEFAULT_DEVICE_MATCH
        } else {
            pattern
        };
        let (matched, found) = audio::match_device(&devices, pattern);
        if !found {
            return Err(missing_device_error(pattern, &devices));
        }
        if !matched.active {
            return Err(format!(
                "audio device \"{}\" is {}; enable it in the Windows sound settings",
                matched.display_name(),
                matched.state
            ));
        }
        let display = matched.display_name();
        let diag = AudioDiagnostics {
            engine: "wasapi".to_string(),
            buffer_ms: WASAPI_BUFFER_MS,
            stream_latency_ms: 0.0,
            underrun_frames: 0,
            reopen_count: 0,
            last_error: String::new(),
            device: display.clone(),
        };
        Ok(Self {
            cfg: cfg.clone(),
            device_id: matched.id,
            device_name: matched.name,
            device_display: display,
            queue: Arc::new(FrameQueue::new(QUEUE_CAPACITY)),
            stats: Arc::new(WriterStats::default()),
            readers: Arc::new(AtomicI32::new(0)),
            closed: Arc::new(AtomicBool::new(false)),
            diag: Arc::new(Mutex::new(diag)),
            thread: Mutex::new(None),
        })
    }

    fn frame_bytes(&self) -> i64 {
        let rate = if self.cfg.rate > 0 {
            self.cfg.rate
        } else {
            48000
        };
        let channels = if self.cfg.channels > 0 {
            self.cfg.channels
        } else {
            1
        };
        let frame_ms = if self.cfg.frame_ms > 0 {
            self.cfg.frame_ms
        } else {
            20
        };
        rate as i64 * frame_ms as i64 / 1000 * channels as i64 * 2
    }

    pub fn start(&self) -> Result<(), String> {
        let mut guard = self.thread.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        let ctx = EngineCtx {
            cfg: self.cfg.clone(),
            queue: Arc::clone(&self.queue),
            stats: Arc::clone(&self.stats),
            readers: Arc::clone(&self.readers),
            closed: Arc::clone(&self.closed),
            diag: Arc::clone(&self.diag),
        };
        let handle = thread::spawn(move || engine_thread(ctx, tx));
        *guard = Some(handle);
        drop(guard);
        match rx.recv() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => {
                if let Some(handle) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = handle.join();
                }
                self.readers.store(0, Ordering::SeqCst);
                Err(err)
            }
            Err(_) => {
                if let Some(handle) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = handle.join();
                }
                self.readers.store(0, Ordering::SeqCst);
                Err("WASAPI engine thread exited before opening the device".to_string())
            }
        }
    }

    pub fn close(&self) -> Result<(), String> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.queue.shutdown();
        let handle = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        self.readers.store(0, Ordering::SeqCst);
        Ok(())
    }
}

impl AudioSink for WindowsSource {
    fn write(&self, pcm: &[u8]) {
        if self.closed.load(Ordering::SeqCst) || pcm.is_empty() {
            return;
        }
        self.queue.push(pcm.to_vec());
    }

    fn stats(&self) -> SourceStats {
        let qs = self.queue.stats();
        SourceStats {
            written: self.stats.bytes_written.load(Ordering::Relaxed),
            dropped: qs.dropped,
            readers: self.readers.load(Ordering::SeqCst),
        }
    }

    fn queue_stats(&self) -> QueueStats {
        self.queue.stats()
    }

    fn name(&self) -> &str {
        &self.device_name
    }

    fn writer_snapshot(&self) -> Option<WriterSnapshot> {
        let qs = self.queue.stats();
        let bytes = self.stats.bytes_written.load(Ordering::Relaxed);
        let frame_bytes = self.frame_bytes();
        let frames = if frame_bytes > 0 {
            bytes / frame_bytes as u64
        } else {
            0
        };
        Some(WriterSnapshot {
            frames_written: frames,
            write_dropped: qs.dropped,
            write_timeouts: 0,
            bytes_written: bytes,
        })
    }

    fn diagnostics(&self) -> Option<AudioDiagnostics> {
        let mut d = self.diag.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if d.device.is_empty() {
            d.device = self.device_display.clone();
        }
        Some(d)
    }

    fn start(&self) -> Result<(), String> {
        WindowsSource::start(self)
    }

    fn close(&self) -> Result<(), String> {
        WindowsSource::close(self)
    }
}

impl Drop for WindowsSource {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn sleep_interruptible(closed: &Arc<AtomicBool>, total: Duration) -> bool {
    let mut remaining = total;
    while !remaining.is_zero() {
        if closed.load(Ordering::SeqCst) {
            return true;
        }
        let chunk = remaining.min(Duration::from_millis(25));
        thread::sleep(chunk);
        remaining = remaining.saturating_sub(chunk);
    }
    closed.load(Ordering::SeqCst)
}

struct OpenStream {
    ptr: *mut SawtWasapiStream,
    latency_ms: f64,
}

fn open_stream(dev: &Device, cfg: &AudioConfig) -> Result<OpenStream, String> {
    let c_id = CString::new(dev.id.as_str())
        .map_err(|_| "audio device id contains a NUL byte".to_string())?;
    let rate = if cfg.rate > 0 { cfg.rate } else { 48000 };
    let channels = if cfg.channels > 0 { cfg.channels } else { 1 };
    let mut ptr: *mut SawtWasapiStream = ptr::null_mut();
    let mut errbuf = [0 as c_char; 512];
    let hr = unsafe {
        sawt_wasapi_open(
            c_id.as_ptr(),
            rate,
            channels,
            WASAPI_BUFFER_MS as c_int,
            Some(device_changed_cb),
            ptr::null_mut(),
            &mut ptr,
            errbuf.as_mut_ptr(),
            errbuf.len(),
        )
    };
    if hr < 0 || ptr.is_null() {
        let msg = c_array_to_string(&errbuf);
        return Err(if msg.is_empty() {
            format!("WASAPI open failed: 0x{:08X}", hr as u32)
        } else {
            format!("WASAPI open failed: 0x{:08X}: {msg}", hr as u32)
        });
    }
    let mut latency_ms = 0.0f64;
    let lhr = unsafe { sawt_wasapi_stream_latency_ms(ptr, &mut latency_ms) };
    if lhr < 0 {
        latency_ms = 0.0;
    }
    let mut buffer_frames: c_uint = 0;
    let bhr = unsafe { sawt_wasapi_buffer_frames(ptr, &mut buffer_frames) };
    if bhr < 0 {
        unsafe {
            let _ = sawt_wasapi_close(ptr);
        }
        return Err(format!("WASAPI buffer size failed: 0x{:08X}", bhr as u32));
    }
    let shr = unsafe { sawt_wasapi_start(ptr) };
    if shr < 0 {
        unsafe {
            let _ = sawt_wasapi_close(ptr);
        }
        return Err(format!("WASAPI start failed: 0x{:08X}", shr as u32));
    }
    Ok(OpenStream { ptr, latency_ms })
}

#[derive(Clone, Copy)]
enum PumpExit {
    Closed,
    Changed,
    Error(i32),
}

fn pump(ctx: &EngineCtx, stream: *mut SawtWasapiStream, pending: &mut Vec<u8>) -> PumpExit {
    let channels = if ctx.cfg.channels > 0 {
        ctx.cfg.channels
    } else {
        1
    } as usize;
    let device_frame_bytes = channels * 2;
    loop {
        if ctx.closed.load(Ordering::SeqCst) {
            return PumpExit::Closed;
        }
        if DEVICE_CHANGED.swap(false, Ordering::SeqCst) {
            return PumpExit::Changed;
        }
        let wait = unsafe { sawt_wasapi_wait(stream, 50) };
        if wait == 258 {
            continue;
        }
        if wait != 0 {
            return PumpExit::Error(wait);
        }
        if ctx.closed.load(Ordering::SeqCst) {
            return PumpExit::Closed;
        }
        if DEVICE_CHANGED.swap(false, Ordering::SeqCst) {
            return PumpExit::Changed;
        }
        let mut padding: c_uint = 0;
        let hr = unsafe { sawt_wasapi_padding(stream, &mut padding) };
        if hr < 0 {
            return PumpExit::Error(hr);
        }
        let mut buffer_frames: c_uint = 0;
        let hr = unsafe { sawt_wasapi_buffer_frames(stream, &mut buffer_frames) };
        if hr < 0 {
            return PumpExit::Error(hr);
        }
        let avail = buffer_frames.saturating_sub(padding);
        if avail == 0 {
            continue;
        }
        let need_bytes = avail as usize * device_frame_bytes;
        drain_pending(&ctx.queue, pending, need_bytes);
        let pcm_bytes = pending.len().min(need_bytes);
        let mut render = vec![0u8; need_bytes];
        let silent_frames = fill_render_buffer(pending, &mut render, device_frame_bytes);
        if silent_frames > 0 {
            with_diag(&ctx.diag, |d| {
                d.underrun_frames = d.underrun_frames.saturating_add(silent_frames);
            });
        }
        let hr = unsafe { sawt_wasapi_render(stream, render.as_ptr(), avail) };
        if hr < 0 {
            return PumpExit::Error(hr);
        }
        ctx.stats
            .bytes_written
            .fetch_add(pcm_bytes as u64, Ordering::Relaxed);
    }
}

fn engine_thread(ctx: EngineCtx, tx: mpsc::Sender<Result<(), String>>) {
    let mut tx = Some(tx);
    let com = unsafe { sawt_com_init() };
    if com < 0 {
        let msg = format!("WASAPI COM init failed: 0x{:08X}", com as u32);
        with_diag(&ctx.diag, |d| d.last_error = msg.clone());
        if let Some(t) = tx.take() {
            let _ = t.send(Err(msg));
        }
        return;
    }
    let mut first = true;
    let mut pending: Vec<u8> = Vec::new();
    loop {
        if ctx.closed.load(Ordering::SeqCst) {
            break;
        }
        DEVICE_CHANGED.store(false, Ordering::SeqCst);
        let dev = match resolve_active_device(&ctx.cfg.device_match) {
            Ok(dev) => dev,
            Err(msg) => {
                with_diag(&ctx.diag, |d| d.last_error = msg.clone());
                if first {
                    if let Some(t) = tx.take() {
                        let _ = t.send(Err(msg));
                    }
                    break;
                }
                if sleep_interruptible(&ctx.closed, Duration::from_millis(750)) {
                    break;
                }
                continue;
            }
        };
        let opened = match open_stream(&dev, &ctx.cfg) {
            Ok(opened) => opened,
            Err(msg) => {
                with_diag(&ctx.diag, |d| d.last_error = msg.clone());
                if first {
                    if let Some(t) = tx.take() {
                        let _ = t.send(Err(msg));
                    }
                    break;
                }
                if sleep_interruptible(&ctx.closed, Duration::from_millis(500)) {
                    break;
                }
                continue;
            }
        };
        let display = dev.display_name();
        with_diag(&ctx.diag, |d| {
            d.buffer_ms = WASAPI_BUFFER_MS;
            d.stream_latency_ms = opened.latency_ms;
            d.device = display;
            d.last_error.clear();
        });
        ctx.readers.store(1, Ordering::SeqCst);
        if first {
            if ctx.closed.load(Ordering::SeqCst) {
                ctx.readers.store(0, Ordering::SeqCst);
                unsafe {
                    let _ = sawt_wasapi_close(opened.ptr);
                }
                if let Some(t) = tx.take() {
                    let _ = t.send(Err("audio source closed while starting".to_string()));
                }
                break;
            }
            if let Some(t) = tx.take() {
                let _ = t.send(Ok(()));
            }
            first = false;
        }
        let exit = pump(&ctx, opened.ptr, &mut pending);
        ctx.readers.store(0, Ordering::SeqCst);
        unsafe {
            let _ = sawt_wasapi_stop(opened.ptr);
            let _ = sawt_wasapi_close(opened.ptr);
        }
        match exit {
            PumpExit::Closed => break,
            PumpExit::Changed | PumpExit::Error(_) => {
                let message = match exit {
                    PumpExit::Changed => "WASAPI device changed; reopening".to_string(),
                    PumpExit::Error(hr) => {
                        format!("WASAPI error 0x{:08X}; reopening", hr as u32)
                    }
                    PumpExit::Closed => unreachable!(),
                };
                with_diag(&ctx.diag, |d| {
                    d.reopen_count = d.reopen_count.saturating_add(1);
                    d.last_error = message;
                });
                if sleep_interruptible(&ctx.closed, Duration::from_millis(500)) {
                    break;
                }
            }
        }
    }
    if let Some(t) = tx.take() {
        let _ = t.send(Err(
            "WASAPI engine stopped before opening the device".to_string()
        ));
    }
    unsafe {
        sawt_com_uninit();
    }
}
