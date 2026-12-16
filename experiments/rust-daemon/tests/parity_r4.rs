mod common;

use common::*;
use sawt_rust::api::{Server, ServerHandle, FAVICON_SVG, INDEX_HTML};
use sawt_rust::audio::AudioSink;
use sawt_rust::autostart::{self, Probe};
use sawt_rust::browser;
use sawt_rust::config::Config;
use sawt_rust::crypto::{hex_lower, sha256};
use sawt_rust::daemon::{Daemon, DaemonOptions, State, Status};
use sawt_rust::desktop;
use sawt_rust::dsp;
use sawt_rust::json::parse;
use sawt_rust::protocol::{self, FrameReader, Message};
use sawt_rust::queue::{FrameQueue, QUEUE_CAPACITY};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

static TEST_LOCK: Mutex<()> = Mutex::new(());

const GOLDEN_HELP: &str = r#"Sawt+ - use an Android device as a wireless microphone

Usage:
  sawt [command]

Commands:
  daemon              Run the headless daemon and local web API in this terminal
  shutdown            Stop a daemon running in the background
  web [--no-open]     Open the browser interface (starts the daemon if needed)
  status [--json] [--start]  Show state; --start launches the daemon
  logs [-n N]         Show recent daemon log lines
  discover            Scan for Wi-Fi and USB/ADB devices
  pair TARGET CODE    Pair by host:port and code (also accepts a sawtplus:// URI)
  pair --no-connect   Pair only, do not start streaming
  unpair [TARGET]     Forget a saved pairing (default: current device)
  connect [TARGET]    Connect and stream (target: host:port, name, or adb:SERIAL)
  disconnect, stop    Stop streaming
  gain 1.5x           Set input level (0..8, or 0%..800%)
  mute [on|off]       Mute or unmute the microphone (default: toggle)
  audio [list]        List host audio devices (Windows: VB-CABLE "CABLE Input")
  audio device NAME   Choose the Windows playback endpoint to write into
  audio test [-d N]   Play a short tone to verify the audio path (daemon stopped)
  doctor [--json]     Check the host: audio, daemon, adb, browser, session, autostart
  autotransport MODE  Auto-connect preference: auto, usb, or wifi
  autostart [on|off]  Start the daemon with the desktop session (XDG autostart)
  autolaunch [on|off] Launch the phone app over USB when it is not running
  adb <cmd>           USB/ADB: devices, pair, connect, disconnect, run, install
  desktop [action]    Linux shortcuts: install, remove, status [--desktop]
  version             Print the version
  help                Show this help

Most commands start the headless daemon automatically if it is not running;
status stays read-only unless you pass --start.
The daemon log is at ~/.config/sawt-plus/daemon.log.

Environment:
  SAWT_NO_AUTOSTART         set to 1 to require an explicit daemon
  ANDROID_SERIAL            ADB serial for the USB/ADB transport
"#;

const TOKEN: &str = "r4-token-0123456789abcdef0123456789";

// ---------------------------------------------------------------------------
// Protocol / queue / DSP parity
// ---------------------------------------------------------------------------

#[test]
fn protocol_golden_json_framing_and_adb_token_parity() {
    // Frame shape: 48 kHz mono s16le, 20 ms = 960 samples = 1920 bytes, 50 fps.
    assert_eq!(protocol::SAMPLE_RATE, 48_000);
    assert_eq!(protocol::CHANNELS, 1);
    assert_eq!(protocol::FRAME_MS, 20);
    assert_eq!(protocol::FRAME_SAMPLES, 960);
    assert_eq!(protocol::FRAME_BYTES, 1_920);
    assert_eq!(protocol::FRAMES_PER_SEC, 50);
    assert_eq!(protocol::SAMPLE_RATE / 1000 * protocol::FRAME_MS, 960);
    assert_eq!(960 * 2, 1920);

    let hello = protocol::hello("tok", "sawt/2.3.2");
    assert_eq!(
        protocol::encode(&hello).unwrap(),
        r#"{"type":"hello","version":1,"token":"tok","client":"sawt/2.3.2"}"#
    );
    let pair = protocol::pair("123456", "sawt/2.3.2");
    assert_eq!(
        protocol::encode(&pair).unwrap(),
        r#"{"type":"pair","version":1,"code":"123456","client":"sawt/2.3.2"}"#
    );
    assert_eq!(
        protocol::encode(&protocol::ping(1234)).unwrap(),
        r#"{"type":"ping","t":1234}"#
    );
    assert_eq!(
        protocol::encode(&protocol::pong(1234)).unwrap(),
        r#"{"type":"pong","t":1234}"#
    );

    let ready = Message {
        msg_type: "ready".into(),
        version: 1,
        id: "dev-1".into(),
        name: "Phone".into(),
        rate: 48_000,
        channels: 1,
        format: "s16le".into(),
        frame_ms: 20,
        clients: 1,
        cert_sha256: "abcd".into(),
        ..Default::default()
    };
    assert_eq!(
        protocol::encode(&ready).unwrap(),
        r#"{"type":"ready","version":1,"id":"dev-1","name":"Phone","rate":48000,"channels":1,"format":"s16le","frame_ms":20,"clients":1,"cert_sha256":"abcd"}"#
    );
    let pair_required = Message {
        msg_type: "pair_required".into(),
        version: 1,
        cert_sha256: "abcd".into(),
        ..Default::default()
    };
    assert_eq!(
        protocol::encode(&pair_required).unwrap(),
        r#"{"type":"pair_required","version":1,"cert_sha256":"abcd"}"#
    );
    let paired = Message {
        msg_type: "paired".into(),
        version: 1,
        id: "dev-1".into(),
        name: "Phone".into(),
        token: "tok".into(),
        cert_sha256: "abcd".into(),
        ..Default::default()
    };
    assert_eq!(
        protocol::encode(&paired).unwrap(),
        r#"{"type":"paired","version":1,"id":"dev-1","name":"Phone","token":"tok","cert_sha256":"abcd"}"#
    );
    let stats = Message {
        msg_type: "stats".into(),
        version: 1,
        rtt_ms: 42,
        dropped: 3,
        clients: 2,
        gain: 0.5,
        mute: true,
        level: 0.125,
        frames: 100,
        bytes: 192_000,
        ..Default::default()
    };
    assert_eq!(
        protocol::encode(&stats).unwrap(),
        r#"{"type":"stats","version":1,"rtt_ms":42,"dropped":3,"clients":2,"gain":0.5,"mute":true,"level":0.125,"frames":100,"bytes":192000}"#
    );
    let error = Message {
        msg_type: "error".into(),
        error: "invalid code".into(),
        retry_after: 5,
        ..Default::default()
    };
    assert_eq!(
        protocol::encode(&error).unwrap(),
        r#"{"type":"error","error":"invalid code","retry_after":5}"#
    );

    // Every field, Go struct order, and omitempty default omissions.
    let all = Message {
        msg_type: "stats".into(),
        version: 1,
        id: "id".into(),
        name: "name".into(),
        token: "tok".into(),
        code: "123456".into(),
        client: "sawt/2.3.2".into(),
        rate: 48_000,
        channels: 1,
        format: "s16le".into(),
        frame_ms: 20,
        pairing: true,
        rtt_ms: 7,
        dropped: 2,
        clients: 3,
        gain: 1.5,
        mute: true,
        level: 0.25,
        frames: 9,
        bytes: 17_280,
        error: "oops".into(),
        retry_after: 4,
        t: 1_234_567_890,
        cert_sha256: "abcd".into(),
    };
    let all_golden = r#"{"type":"stats","version":1,"id":"id","name":"name","token":"tok","code":"123456","client":"sawt/2.3.2","rate":48000,"channels":1,"format":"s16le","frame_ms":20,"pairing":true,"rtt_ms":7,"dropped":2,"clients":3,"gain":1.5,"mute":true,"level":0.25,"frames":9,"bytes":17280,"error":"oops","retry_after":4,"t":1234567890,"cert_sha256":"abcd"}"#;
    assert_eq!(protocol::encode(&all).unwrap(), all_golden);
    assert_eq!(protocol::decode(all_golden.as_bytes()).unwrap(), all);

    for (msg, encoded) in [
        (hello.clone(), protocol::encode(&hello).unwrap()),
        (pair.clone(), protocol::encode(&pair).unwrap()),
        (ready.clone(), protocol::encode(&ready).unwrap()),
        (
            pair_required.clone(),
            protocol::encode(&pair_required).unwrap(),
        ),
        (paired.clone(), protocol::encode(&paired).unwrap()),
        (stats.clone(), protocol::encode(&stats).unwrap()),
        (error.clone(), protocol::encode(&error).unwrap()),
    ] {
        assert_eq!(protocol::decode(encoded.as_bytes()).unwrap(), msg);
    }
    // Default/zero fields are omitted just like Go `omitempty`.
    assert_eq!(
        protocol::encode(&Message::default()).unwrap(),
        r#"{"type":""}"#
    );

    // FrameReader: clean EOF between frames, partial frame is UnexpectedEof.
    let frame = vec![7u8; protocol::FRAME_BYTES];
    let mut reader = FrameReader::new(std::io::Cursor::new(frame.clone()));
    assert_eq!(reader.read_frame().unwrap().unwrap(), frame);
    assert!(reader.read_frame().unwrap().is_none());
    let mut reader = FrameReader::new(std::io::Cursor::new(vec![1u8; 100]));
    let err = reader.read_frame().unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(err.to_string(), "partial frame: got 100 of 1920 bytes");

    // ADB auth line formatting.
    assert_eq!(protocol::adb_auth_line(None), "");
    assert_eq!(protocol::adb_auth_line(Some("")), "");
    assert_eq!(
        protocol::adb_auth_line(Some("deadbeef")),
        "TOKEN deadbeef\n"
    );
}

#[test]
fn queue_and_dsp_status_parity() {
    assert_eq!(QUEUE_CAPACITY, 8);
    assert_eq!(QUEUE_CAPACITY * protocol::FRAME_MS as usize, 160);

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
    let now = base + Duration::from_millis(2000);
    assert_eq!(st.oldest_age_ms(now), Some(160));
    assert_eq!(st.newest_age_ms(now), Some(20));
    assert_eq!(st.oldest_age_ms(base), Some(0));
    for want in 92..100u8 {
        assert_eq!(q.pop().unwrap().data, vec![want]);
    }
    assert!(q.pop().is_none());

    // Equal-rate continuation after a burst stays bounded at 7*20 ms age.
    let q = FrameQueue::new(QUEUE_CAPACITY);
    for i in 0..24u64 {
        q.push_at(vec![i as u8], base + Duration::from_millis(i * 20));
    }
    for (next_pop, i) in (16u64..).zip(24..40u64) {
        assert_eq!(q.pop().unwrap().data, vec![next_pop as u8]);
        let at = base + Duration::from_millis(i * 20);
        q.push_at(vec![i as u8], at);
        let s = q.stats();
        assert_eq!(s.depth, 8);
        assert_eq!(s.max_depth, 8);
        assert_eq!(s.capacity, 8);
        assert_eq!(s.dropped, 16);
        let age = at.saturating_duration_since(s.oldest.unwrap());
        assert!(age <= Duration::from_millis(140), "age={age:?}");
    }

    // Status JSON uses the exact Go queue keys and omits empty optional ages.
    let since = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let oldest = since + Duration::from_millis(10);
    let newest = since + Duration::from_millis(150);
    let status = Status {
        state: State::Streaming,
        device: "Phone".into(),
        device_id: "dev-1".into(),
        address: "192.168.1.5:8765".into(),
        transport: "wifi".into(),
        source: "sawt-plus".into(),
        rate: 48_000,
        channels: 1,
        frame_ms: 20,
        clients: 1,
        rtt_ms: 7,
        frames: 100,
        bytes: 192_000,
        dropped: 2,
        gain: 1.0,
        mute: false,
        since,
        last_frame_at: Some(newest),
        active: true,
        error: String::new(),
        queue_depth: 8,
        queue_max_depth: 8,
        queue_capacity: 8,
        queue_dropped: 92,
        queue_oldest_at: Some(oldest),
        queue_newest_at: Some(newest),
        queue_oldest_age_ms: Some(160),
        queue_newest_age_ms: Some(20),
    };
    let v = parse(&status.to_json()).unwrap();
    for key in [
        "queue_depth",
        "queue_max_depth",
        "queue_capacity",
        "queue_dropped",
        "queue_oldest_at",
        "queue_newest_at",
        "queue_oldest_age_ms",
        "queue_newest_age_ms",
    ] {
        assert!(v.get(key).is_some(), "missing status key {key}");
    }
    assert_eq!(v.get("queue_depth").unwrap().as_i64(), Some(8));
    assert_eq!(v.get("queue_max_depth").unwrap().as_i64(), Some(8));
    assert_eq!(v.get("queue_capacity").unwrap().as_i64(), Some(8));
    assert_eq!(v.get("queue_dropped").unwrap().as_i64(), Some(92));
    assert_eq!(v.get("queue_oldest_age_ms").unwrap().as_i64(), Some(160));
    assert_eq!(v.get("queue_newest_age_ms").unwrap().as_i64(), Some(20));
    let empty = Status {
        queue_oldest_at: None,
        queue_newest_at: None,
        queue_oldest_age_ms: None,
        queue_newest_age_ms: None,
        ..status
    };
    let empty_json = empty.to_json();
    for key in [
        "queue_oldest_at",
        "queue_newest_at",
        "queue_oldest_age_ms",
        "queue_newest_age_ms",
    ] {
        assert!(!empty_json.contains(key), "{key} should be omitted");
    }

    // Gain/mute DSP parity and the 3 s active window.
    let mut pcm = Vec::new();
    for s in [100i16, -100, 1000, -1000, 32000, -32000] {
        pcm.extend_from_slice(&s.to_le_bytes());
    }
    let mut scaled = pcm.clone();
    dsp::apply_gain(&mut scaled, 1.5);
    let mut scaled_samples = Vec::new();
    let mut k = 0usize;
    while k + 1 < scaled.len() {
        scaled_samples.push(i16::from_le_bytes([scaled[k], scaled[k + 1]]));
        k += 2;
    }
    assert_eq!(scaled_samples, vec![150, -150, 1500, -1500, 32767, -32768]);
    let mut unchanged = pcm.clone();
    dsp::apply_gain(&mut unchanged, 1.0);
    assert_eq!(unchanged, pcm);
    assert_eq!(dsp::silence(48_000, 1, 20), vec![0u8; 1920]);
    assert!(dsp::rms(&scaled) > 0.0);

    let sink = FakeSink::new("parity-r4-sink");
    let mut cfg = Config::new_default();
    cfg.audio.gain = 2.0;
    cfg.audio.mute = false;
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: Some(Arc::clone(&sink) as Arc<dyn AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    let mut frame = vec![0u8; 1920];
    frame[0..2].copy_from_slice(&100i16.to_le_bytes());
    frame[2..4].copy_from_slice(&(-100i16).to_le_bytes());
    d.process_pcm(&mut frame);
    let st = d.status();
    assert_eq!(st.frames, 1);
    assert_eq!(st.bytes, 1920);
    assert!(st.active, "fresh frame must be active");
    assert_eq!(st.queue_capacity, 8);
    {
        let frames = sink.frames.lock().unwrap();
        assert_eq!(frames[0][0..2], 200i16.to_le_bytes());
        assert_eq!(frames[0][2..4], (-200i16).to_le_bytes());
    }
    d.set_mute(true);
    let mut muted = vec![0x7fu8; 1920];
    d.process_pcm(&mut muted);
    {
        let frames = sink.frames.lock().unwrap();
        assert!(frames[1].iter().all(|&b| b == 0), "mute must zero PCM");
    }
    thread::sleep(Duration::from_millis(3200));
    assert!(!d.status().active, "3 s active window must expire");
    d.shutdown();
}

// ---------------------------------------------------------------------------
// Autostart / desktop / browser golden parity
// ---------------------------------------------------------------------------

#[test]
fn autostart_golden_render_and_detection_tiers() {
    let z = "/usr/bin/sawt";
    let xdg = format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Sawt+\nName[ar]=صوت+\nComment=Start the Sawt+ daemon when the desktop session starts\nComment[ar]=تشغيل خادم صوت+ عند بدء جلسة سطح المكتب\nExec=\"{z}\" daemon\nTryExec={z}\nIcon=sawt-plus\nTerminal=false\nNoDisplay=true\nCategories=AudioVideo;Audio;\n"
    );
    assert_eq!(String::from_utf8(autostart::render(z)).unwrap(), xdg);
    let systemd = format!(
        "[Unit]\nDescription=Sawt+ audio daemon\nDocumentation=https://github.com/apot4711-web/sawt-plus\nAfter=pipewire.service pipewire.socket wireplumber.service\nWants=pipewire.socket\nStartLimitIntervalSec=60\nStartLimitBurst=3\n\n[Service]\nType=simple\nExecStart=\"{z}\" daemon\nRestart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n"
    );
    assert_eq!(
        String::from_utf8(autostart::render_systemd(z)).unwrap(),
        systemd
    );
    let openrc = format!(
        "#!/sbin/openrc-run\n# Sawt+ user service. Generated by `sawt autostart on`.\ndescription=\"Sawt+ audio daemon\"\ncommand='{z}'\ncommand_args=\"daemon\"\ncommand_background=\"true\"\npidfile=\"${{XDG_RUNTIME_DIR:-/tmp}}/sawt-plus.pid\"\n"
    );
    assert_eq!(
        String::from_utf8(autostart::render_openrc(z)).unwrap(),
        openrc
    );
    let dinit = format!(
        "# Sawt+ user service. Generated by `sawt autostart on`.\ntype = process\ncommand = \"{z}\" daemon\nrestart = on-failure\n"
    );
    assert_eq!(
        String::from_utf8(autostart::render_dinit(z)).unwrap(),
        dinit
    );
    // Quoting rules are inherited from the Go render helpers.
    let quoted = String::from_utf8(autostart::render("/tmp/a b/$x%/sawt")).unwrap();
    assert!(quoted.contains("Exec=\"/tmp/a b/\\$x%%/sawt\" daemon\n"));
    assert!(quoted.contains("TryExec=/tmp/a b/$x%/sawt\n"));
    let systemd_quoted = String::from_utf8(autostart::render_systemd("/tmp/a%b/$x/sawt")).unwrap();
    assert!(systemd_quoted.contains("ExecStart=\"/tmp/a%%b/$$x/sawt\" daemon\n"));
    assert_eq!(
        autostart::manual_line(z, "hyprland"),
        "exec-once = /usr/bin/sawt daemon"
    );
    assert_eq!(
        autostart::manual_line(z, "sway"),
        "exec /usr/bin/sawt daemon"
    );
    assert_eq!(autostart::manual_line(z, "i3"), "exec /usr/bin/sawt daemon");
    assert_eq!(autostart::manual_line(z, "river"), "/usr/bin/sawt daemon");
    assert_eq!(
        autostart::manual_line("/opt/a b/sawt", "Hyprland"),
        "exec-once = \"/opt/a b/sawt\" daemon"
    );

    let make_probe =
        |linux: bool, tools: Vec<&'static str>, run_ok: bool, pam: bool, desktop: &str| Probe {
            linux,
            getenv: {
                let desktop = desktop.to_string();
                Box::new(move |k| {
                    if k == "XDG_CURRENT_DESKTOP" {
                        desktop.clone()
                    } else {
                        String::new()
                    }
                })
            },
            look_path: Box::new(move |name| tools.contains(&name)),
            run: Box::new(move |_, _| {
                if run_ok {
                    Ok(())
                } else {
                    Err("unreachable".to_string())
                }
            }),
            pam_has_openrc: Box::new(move || pam),
            config_home: Box::new(|| Ok("/tmp".to_string())),
        };

    // Linux-only gate.
    let det = autostart::detect_with(&make_probe(false, vec![], true, true, "KDE"), z);
    assert_eq!(det.layer, autostart::LAYER_NONE);
    assert_eq!(det.reason, "desktop autostart is supported on Linux only");
    assert_eq!(det.manual, "");

    // Detection preference: systemd -> OpenRC (only with pam_openrc) -> dinit -> XDG -> manual.
    let det = autostart::detect_with(
        &make_probe(
            true,
            vec!["systemctl", "rc-update", "dinitctl"],
            true,
            true,
            "KDE",
        ),
        z,
    );
    assert_eq!(det.layer, autostart::LAYER_SYSTEMD);
    assert_eq!(det.reason, "systemd user manager is reachable");

    let det = autostart::detect_with(
        &make_probe(true, vec!["rc-update", "dinitctl"], true, true, "KDE"),
        z,
    );
    assert_eq!(det.layer, autostart::LAYER_OPENRC);
    assert_eq!(det.reason, "OpenRC user services with pam_openrc");

    // rc-update present without pam_openrc falls through to dinit.
    let det = autostart::detect_with(
        &make_probe(true, vec!["rc-update", "dinitctl"], true, false, "KDE"),
        z,
    );
    assert_eq!(det.layer, autostart::LAYER_DINIT);
    assert_eq!(det.reason, "dinit user instance is reachable");

    // OpenRC without pam_openrc and no dinit: XDG reason carries the PAM note.
    let det = autostart::detect_with(&make_probe(true, vec!["rc-update"], true, false, "KDE"), z);
    assert_eq!(det.layer, autostart::LAYER_XDG);
    assert_eq!(
        det.reason,
        "OpenRC user services need pam_openrc in the PAM stack; using XDG"
    );

    let det = autostart::detect_with(&make_probe(true, vec![], true, false, "KDE"), z);
    assert_eq!(det.layer, autostart::LAYER_XDG);
    assert_eq!(det.reason, "XDG autostart for KDE");
    assert_eq!(det.manual, "");

    // Manual-only compositors get exact startup lines and no files.
    for (desktop, want_reason, want_manual) in [
        (
            "Hyprland",
            "Hyprland does not read XDG autostart without a session manager",
            "exec-once = /usr/bin/sawt daemon",
        ),
        (
            "sway",
            "sway does not read XDG autostart without a session manager",
            "exec /usr/bin/sawt daemon",
        ),
        (
            "i3",
            "i3 does not read XDG autostart without a session manager",
            "exec /usr/bin/sawt daemon",
        ),
        (
            "river",
            "river does not read XDG autostart without a session manager",
            "/usr/bin/sawt daemon",
        ),
    ] {
        let det = autostart::detect_with(&make_probe(true, vec![], true, false, desktop), z);
        assert_eq!(det.layer, autostart::LAYER_NONE);
        assert_eq!(det.reason, want_reason);
        assert_eq!(det.manual, want_manual);
    }
    let det = autostart::detect_with(&make_probe(true, vec![], true, false, ""), z);
    assert_eq!(det.layer, autostart::LAYER_NONE);
    assert_eq!(
        det.reason,
        "no supported per-user service mechanism and no XDG-capable desktop session"
    );
    assert_eq!(det.manual, "/usr/bin/sawt daemon");
}

#[test]
fn desktop_golden_render_arabic_and_icon_bytes() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("parity-r4-desktop");
    let saved = ProcessEnvGuard::new(&tmp.path);
    let bin = tmp.path.join("bin/sawt");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, b"#!/bin/sh\n").unwrap();
    let bin_s = bin.to_string_lossy().into_owned();
    let entries = desktop::entries();
    assert_eq!(entries.len(), 2);
    let start = String::from_utf8(desktop::render(&entries[0], "/usr/bin/sawt")).unwrap();
    assert_eq!(
        start,
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Sawt+ — Start\nName[ar]=صوت+ — تشغيل\nComment=Start the Sawt+ daemon in the background (no browser)\nComment[ar]=تشغيل خادم صوت+ في الخلفية دون فتح المتصفح\nExec=\"/usr/bin/sawt\" web --no-open\nTryExec=/usr/bin/sawt\nIcon=sawt-plus\nTerminal=false\nCategories=AudioVideo;Audio;\nKeywords=sawt;phone;microphone;audio;\nKeywords[ar]=صوت+;هاتف;لاقط الصوت;ميكروفون;\nStartupNotify=false\nNoDisplay=false\n"
    );
    let ui = String::from_utf8(desktop::render(&entries[1], "/usr/bin/sawt")).unwrap();
    assert_eq!(
        ui,
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Sawt+ — Interface\nName[ar]=صوت+ — الواجهة\nComment=Open the Sawt+ browser interface (starts the daemon if needed)\nComment[ar]=فتح واجهة صوت+ في المتصفح (يشغّل الخادم إذا لم يكن يعمل)\nExec=\"/usr/bin/sawt\" web\nTryExec=/usr/bin/sawt\nIcon=sawt-plus\nTerminal=false\nCategories=AudioVideo;Audio;\nKeywords=sawt;phone;microphone;audio;\nKeywords[ar]=صوت+;هاتف;لاقط الصوت;ميكروفون;\nStartupNotify=false\nNoDisplay=false\n"
    );
    assert_eq!(
        desktop::quote_exec_arg("/tmp/a b/50%/$x\"/sawt"),
        "\"/tmp/a b/50%%/\\$x\\\"/sawt\""
    );

    let res = desktop::install(&bin_s, false).unwrap();
    assert_eq!(res.written.len(), 2);
    assert_eq!(res.icons.len(), 5);
    let root = env!("CARGO_MANIFEST_DIR");
    let expected_hashes = [
        (
            48,
            "5607761b4637dd998eb863a02b80efd2b232ce92bfd8d51cef3534d949a76ccc",
        ),
        (
            64,
            "a4b5bd90b6e629c892b668a32a42c843c2c5c409a215fbdbfe2117b3f31143dc",
        ),
        (
            128,
            "edd035a00f61a6bb4186cbad538bad2cbaada1ca84fc3411c449d3c749ce5024",
        ),
        (
            256,
            "ad056cb698775e31f942f2801d05fd79e725d562e7a0e0aa0e62979f60cc8671",
        ),
        (
            512,
            "8a9889b7769dc32dddcccdd32be15e81fac5b206c0fe31767cc6f30e5c669498",
        ),
    ];
    for (size, hash) in expected_hashes {
        let installed = tmp.path.join(format!(
            "data/icons/hicolor/{size}x{size}/apps/sawt-plus.png"
        ));
        let source = Path::new(root)
            .join("../../internal/desktop/icons")
            .join(format!("sawt-plus-{size}.png"));
        let got = fs::read(&installed).unwrap();
        assert_eq!(got, fs::read(&source).unwrap(), "icon {size} differs");
        assert_eq!(hex_lower(&sha256(&got)), hash, "icon {size} sha256");
    }
    let app_start =
        fs::read_to_string(tmp.path.join("data/applications/sawt-plus-start.desktop")).unwrap();
    assert_eq!(
        app_start,
        String::from_utf8(desktop::render(&entries[0], &bin_s)).unwrap()
    );
    desktop::remove().unwrap();
    drop(saved);
}

#[test]
fn browser_golden_override_quotes_fallback_display_errors() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("parity-r4-browser");
    let saved = ProcessEnvGuard::new(&tmp.path);

    assert_eq!(
        browser::split_args("firefox --new-tab %s").unwrap(),
        vec!["firefox", "--new-tab", "%s"]
    );
    assert_eq!(
        browser::split_args("\"my browser\" --flag 'two words' back\\ slash").unwrap(),
        vec!["my browser", "--flag", "two words", "back slash"]
    );
    assert!(browser::split_args("\"unterminated").is_err());
    assert_eq!(
        browser::split_browser_list(" one : \"my browser\" %s : : two "),
        vec!["one", "\"my browser\" %s", "two"]
    );
    assert_eq!(
        browser::browser_candidates(),
        vec![
            vec!["xdg-open"],
            vec!["gio", "open"],
            vec!["kde-open5"],
            vec!["kde-open"],
            vec!["gnome-open"],
            vec!["sensible-browser"],
            vec!["x-www-browser"],
            vec!["wslview"],
        ]
    );

    env::set_var("BROWSER", "\"my browser\" --new-tab %s:firefox");
    let (explicit, fallback) = browser::browser_commands("http://127.0.0.1:9/?token=t");
    assert_eq!(explicit.len(), 2);
    assert_eq!(explicit[0].name, "my browser");
    assert_eq!(
        explicit[0].args,
        vec!["--new-tab", "http://127.0.0.1:9/?token=t"]
    );
    assert_eq!(explicit[1].name, "firefox");
    assert_eq!(explicit[1].args, vec!["http://127.0.0.1:9/?token=t"]);
    assert_eq!(fallback[0].name, "xdg-open");
    assert_eq!(fallback[0].args, vec!["http://127.0.0.1:9/?token=t"]);
    assert_eq!(fallback[1].name, "gio");
    assert_eq!(
        fallback[1].args,
        vec!["open", "http://127.0.0.1:9/?token=t"]
    );
    assert_eq!(fallback.last().unwrap().name, "wslview");

    // Display required.
    env::set_var("DISPLAY", "");
    env::set_var("WAYLAND_DISPLAY", "");
    assert_eq!(
        browser::open_browser("http://example.invalid").unwrap_err(),
        "no graphical session: DISPLAY and WAYLAND_DISPLAY are unset"
    );

    // Explicit $BROWSER is a hard override: no fallback behind the user's back.
    env::set_var("DISPLAY", ":0");
    env::set_var("BROWSER", "definitely-missing-browser-r4");
    assert_eq!(
        browser::open_browser("http://example.invalid").unwrap_err(),
        "$BROWSER is set but none of its entries were found"
    );
    let bin = tmp.path.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fail = bin.join("false");
    fs::write(&fail, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&fail, fs::Permissions::from_mode(0o755)).unwrap();
    env::set_var("PATH", &bin);
    env::set_var("BROWSER", "false");
    assert_eq!(
        browser::open_browser("http://example.invalid").unwrap_err(),
        "$BROWSER is set but none of its entries opened the URL (tried false)"
    );

    // Fallback chain: failing xdg-open/gio then working kde-open5.
    env::remove_var("BROWSER");
    for name in ["xdg-open", "gio"] {
        let p = bin.join(name);
        fs::write(&p, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert_eq!(
        browser::open_browser("http://example.invalid").unwrap_err(),
        "tried xdg-open, gio, but none of them opened the URL"
    );
    let ok = bin.join("kde-open5");
    fs::write(&ok, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&ok, fs::Permissions::from_mode(0o755)).unwrap();
    browser::open_browser("http://example.invalid").unwrap();

    // No openers at all.
    let empty = tmp.path.join("empty-bin");
    fs::create_dir_all(&empty).unwrap();
    env::set_var("PATH", &empty);
    assert_eq!(
        browser::open_browser("http://example.invalid").unwrap_err(),
        "no browser opener found (install xdg-utils or set $BROWSER)"
    );
    drop(saved);
}

// ---------------------------------------------------------------------------
// CLI / doctor / API golden parity
// ---------------------------------------------------------------------------

struct CliEnv {
    tmp: TempDir,
    cfg_home: PathBuf,
    home: PathBuf,
    rt: PathBuf,
    bin: PathBuf,
    token: String,
}

impl CliEnv {
    fn new(tag: &str) -> Self {
        let tmp = TempDir::new(tag);
        let cfg_home = tmp.path.join("cfg");
        let home = tmp.path.join("home");
        let rt = tmp.path.join("rt");
        let bin = tmp.path.join("bin");
        for d in [&cfg_home, &home, &rt, &bin] {
            fs::create_dir_all(d).unwrap();
        }
        let token = "parity-cli-token-0123456789abcdef012".to_string();
        let env = Self {
            tmp,
            cfg_home,
            home,
            rt,
            bin,
            token,
        };
        env.write_config(
            &format!("127.0.0.1:{}", free_local_port()),
            "sawt-plus-parity-r4",
            Some(&env.token),
        );
        env
    }

    fn config_dir(&self) -> PathBuf {
        self.cfg_home.join("sawt-plus")
    }

    fn write_config(&self, web_addr: &str, source_name: &str, token: Option<&str>) {
        let dir = self.config_dir();
        fs::create_dir_all(&dir).unwrap();
        let body = format!(
            "[audio]\n  source_name = \"{source_name}\"\n  description = \"Sawt+ Parity R4\"\n[daemon]\n  web_addr = \"{web_addr}\"\n  auto_connect = false\n  auto_transport = \"auto\"\n  launch_app = false\n  reconnect = false\n[ui]\n  theme = \"auto\"\n"
        );
        fs::write(dir.join("config.toml"), body).unwrap();
        if let Some(token) = token {
            fs::write(dir.join("api.token"), format!("{token}\n")).unwrap();
        }
    }

    fn write_fake(&self, name: &str, body: &str) -> PathBuf {
        let path = self.bin.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn cli(&self, args: &[&str], extra: &[(&str, &str)]) -> Output {
        self.cli_with(args, extra, None)
    }

    fn cli_with(&self, args: &[&str], extra: &[(&str, &str)], cwd: Option<&Path>) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sawt"));
        cmd.args(args)
            .env_clear()
            .env("PATH", &self.bin)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.cfg_home)
            .env("XDG_RUNTIME_DIR", &self.rt)
            .env("TZ", "UTC")
            .env("SAWT_NO_AUTOSTART", "1");
        for (k, v) in extra {
            cmd.env(k, v);
        }
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        cmd.output().expect("run sawt")
    }
}

fn out_stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}
fn out_stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}
fn out_code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

fn assert_not_unknown(o: &Output, label: &str) {
    let err = out_stderr(o);
    assert!(
        !err.contains("unknown command"),
        "{label} was not recognized: {err}"
    );
}

#[test]
fn cli_golden_help_version_usage_codes_status_and_aliases() {
    let env = CliEnv::new("parity-r4-cli");
    env.write_fake("adb", "#!/bin/sh\nexit 0\n");

    let noargs = env.cli(&[], &[]);
    assert_eq!(out_code(&noargs), 0);
    assert_eq!(out_stdout(&noargs), GOLDEN_HELP);
    for flag in ["help", "--help", "-h"] {
        let o = env.cli(&[flag], &[]);
        assert_eq!(out_code(&o), 0, "{flag}");
        assert_eq!(out_stdout(&o), GOLDEN_HELP, "{flag}");
        assert_eq!(out_stderr(&o), "", "{flag}");
    }
    for flag in ["version", "--version", "-v"] {
        let o = env.cli(&[flag], &[]);
        assert_eq!(out_code(&o), 0, "{flag}");
        assert_eq!(out_stdout(&o), "sawt 2.3.2\n", "{flag}");
    }
    let unknown = env.cli(&["nope"], &[]);
    assert_eq!(out_code(&unknown), 2);
    assert_eq!(out_stderr(&unknown), "unknown command \"nope\"\n\n");
    assert_eq!(out_stdout(&unknown), GOLDEN_HELP);

    // status stopped: read-only, exit 1, exact human + JSON.
    let web_addr = fs::read_to_string(env.config_dir().join("config.toml"))
        .unwrap()
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("web_addr = \"")?
                .strip_suffix("\"")
                .map(str::to_string)
        })
        .unwrap();
    let stopped = env.cli(&["status"], &[]);
    assert_eq!(out_code(&stopped), 1);
    assert_eq!(
        out_stdout(&stopped),
        format!(
            "state:      stopped\ndaemon:     not running\nweb:        {web_addr}\nhint:       sawt daemon   (or: sawt status --start)\n"
        )
    );
    let stopped_json = env.cli(&["status", "--json"], &[]);
    assert_eq!(out_code(&stopped_json), 1);
    assert_eq!(
        out_stdout(&stopped_json),
        "{\"state\":\"stopped\",\"daemon\":false}\n"
    );
    assert!(!env.config_dir().join("daemon.lock").exists());

    // Exact usage / exit codes before any network/daemon action.
    let pair = env.cli(&["pair"], &[]);
    assert_eq!(out_code(&pair), 2);
    assert_eq!(
        out_stderr(&pair),
        "usage: sawt pair HOST:PORT CODE\n   or: sawt pair 'sawtplus://pair?host=...&port=...&code=...'\n"
    );
    let gain = env.cli(&["gain"], &[]);
    assert_eq!(out_code(&gain), 2);
    assert_eq!(out_stderr(&gain), "usage: sawt gain 1.5x\n");
    let bad_gain = env.cli(&["gain", "nope"], &[]);
    assert_eq!(out_code(&bad_gain), 2);
    assert!(out_stderr(&bad_gain).contains("invalid gain"));
    let audio = env.cli(&["audio", "wat"], &[]);
    assert_eq!(out_code(&audio), 2);
    assert_eq!(
        out_stderr(&audio),
        "unknown audio subcommand \"wat\"\n\nusage: sawt audio [list | device NAME]\n"
    );
    let audio_dev = env.cli(&["audio", "device"], &[]);
    assert_eq!(out_code(&audio_dev), 2);
    assert_eq!(
        out_stderr(&audio_dev),
        "usage: sawt audio device \"CABLE Input\"\n"
    );
    let autostart = env.cli(&["autostart", "wat"], &[]);
    assert_eq!(out_code(&autostart), 2);
    assert_eq!(
        out_stderr(&autostart),
        "usage: sawt autostart [on|off|status]\n"
    );
    let desktop = env.cli(&["desktop", "wat"], &[]);
    assert_eq!(out_code(&desktop), 2);
    assert_eq!(
        out_stderr(&desktop),
        "unknown desktop action \"wat\" (use install, remove, or status)\n"
    );
    let adb = env.cli(&["adb"], &[]);
    assert_eq!(out_code(&adb), 2);
    assert_eq!(
        out_stderr(&adb),
        "usage: sawt adb [devices|pair|connect|disconnect|run|install]\n"
    );
    let adb_pair = env.cli(&["adb", "pair", "host:5555"], &[]);
    assert_eq!(out_code(&adb_pair), 2);
    assert_eq!(
        out_stderr(&adb_pair),
        "usage: sawt adb pair HOST:PORT CODE\n"
    );
    let adb_connect = env.cli(&["adb", "connect"], &[]);
    assert_eq!(out_code(&adb_connect), 2);
    assert_eq!(
        out_stderr(&adb_connect),
        "usage: sawt adb connect HOST:PORT\n"
    );
    let adb_install = env.cli(&["adb", "install"], &[]);
    assert_eq!(out_code(&adb_install), 2);
    assert_eq!(
        out_stderr(&adb_install),
        "usage: sawt adb install path/to/app.apk\n"
    );
    let adb_unknown = env.cli(&["adb", "wat"], &[]);
    assert_eq!(out_code(&adb_unknown), 2);
    assert_eq!(out_stderr(&adb_unknown), "unknown adb command \"wat\"\n");

    // Daemon-required guard message.
    let logs = env.cli(&["logs"], &[]);
    assert_eq!(out_code(&logs), 1);
    assert!(out_stderr(&logs).contains("daemon is not running; start it with: sawt daemon"));

    // Full canonical command + alias set is present. Bad config makes every
    // command that loads config exit 1 before network/device side effects.
    let bad = CliEnv::new("parity-r4-badcfg");
    fs::create_dir_all(bad.config_dir()).unwrap();
    fs::write(bad.config_dir().join("config.toml"), "[audio\n bad").unwrap();
    for (label, args) in [
        ("daemon", vec!["daemon"]),
        ("serve", vec!["serve"]),
        ("discover", vec!["discover"]),
        ("scan", vec!["scan"]),
        ("ls", vec!["ls"]),
        ("pair", vec!["pair", "192.0.2.1:8765", "123456"]),
        ("unpair", vec!["unpair"]),
        ("forget", vec!["forget"]),
        (
            "connect",
            vec!["connect", "--timeout", "10ms", "127.0.0.1:1"],
        ),
        ("run", vec!["run", "--timeout", "10ms", "127.0.0.1:1"]),
        ("disconnect", vec!["disconnect"]),
        ("stop", vec!["stop"]),
        ("status", vec!["status"]),
        ("logs", vec!["logs"]),
        ("log", vec!["log"]),
        ("gain", vec!["gain", "1.5x"]),
        ("mute", vec!["mute", "on"]),
        ("audio", vec!["audio", "list"]),
        ("doctor", vec!["doctor", "--json"]),
        ("autotransport", vec!["autotransport", "auto"]),
        ("auto-transport", vec!["auto-transport", "auto"]),
        ("autostart", vec!["autostart", "wat"]),
        ("autolaunch", vec!["autolaunch", "off"]),
        ("auto-launch", vec!["auto-launch", "off"]),
        ("adb", vec!["adb"]),
        ("desktop", vec!["desktop", "wat"]),
        ("web", vec!["web", "--no-open"]),
    ] {
        let o = bad.cli(&args, &[]);
        assert_not_unknown(&o, label);
    }
    for (label, args) in [("build", vec!["build"]), ("install", vec!["install"])] {
        let o = bad.cli_with(&args, &[], Some(&bad.tmp.path));
        assert_not_unknown(&o, label);
        assert_eq!(out_code(&o), 1, "{label}");
    }
    // shutdown/quit are safe without a daemon (free isolated port/token).
    for label in ["shutdown", "quit"] {
        let o = env.cli(&[label], &[]);
        assert_eq!(out_code(&o), 0, "{label}: {}", out_stderr(&o));
        assert_eq!(out_stdout(&o), "daemon is not running\n");
    }
}

#[test]
fn cli_live_usage_codes_and_command_aliases() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let proc_env = TempDir::new("parity-r4-live-proc");
    let _env_guard = ProcessEnvGuard::new(&proc_env.path);

    let mut cfg = Config::new_default();
    cfg.audio.source_name = "sawt-plus-parity-live".to_string();
    let (d, handle, port) = start_test_server(cfg, TOKEN);
    let env = CliEnv::new("parity-r4-live");
    env.write_config(
        &format!("127.0.0.1:{port}"),
        "sawt-plus-parity-live",
        Some(TOKEN),
    );

    let st = env.cli(&["status", "--json"], &[]);
    assert_eq!(out_code(&st), 0, "{}", out_stderr(&st));
    let v = parse(out_stdout(&st).trim()).unwrap();
    assert_eq!(v.get("state").unwrap().as_str(), Some("idle"));
    assert_eq!(
        v.get("source").unwrap().as_str(),
        Some("sawt-plus-parity-live")
    );
    assert_eq!(v.get("queue_capacity").unwrap().as_i64(), Some(8));

    let gain = env.cli(&["gain", "1.5x"], &[]);
    assert_eq!(out_code(&gain), 0, "{}", out_stderr(&gain));
    assert_eq!(out_stdout(&gain), "gain set to 1.50x\n");
    let mute_bad = env.cli(&["mute", "wat"], &[]);
    assert_eq!(out_code(&mute_bad), 2);
    assert_eq!(out_stderr(&mute_bad), "usage: sawt mute [on|off|toggle]\n");
    let mute_on = env.cli(&["mute", "on"], &[]);
    assert_eq!(out_code(&mute_on), 0);
    assert_eq!(out_stdout(&mute_on), "muted\n");
    let mute_toggle = env.cli(&["mute"], &[]);
    assert_eq!(out_code(&mute_toggle), 0);
    assert_eq!(out_stdout(&mute_toggle), "unmuted\n");

    let unpair = env.cli(&["unpair"], &[]);
    assert_eq!(out_code(&unpair), 2);
    assert_eq!(out_stderr(&unpair), "usage: sawt unpair [TARGET]\n");
    let forget = env.cli(&["forget"], &[]);
    assert_eq!(out_code(&forget), 2);
    assert_eq!(out_stderr(&forget), "usage: sawt unpair [TARGET]\n");

    for alias in ["autotransport", "auto-transport"] {
        let bad = env.cli(&[alias, "bogus"], &[]);
        assert_eq!(out_code(&bad), 2, "{alias}");
        assert_eq!(
            out_stderr(&bad),
            "usage: sawt autotransport [auto|usb|wifi]\n",
            "{alias}"
        );
        let set = env.cli(&[alias, "usb"], &[]);
        assert_eq!(out_code(&set), 0, "{alias}: {}", out_stderr(&set));
        assert_eq!(out_stdout(&set), "auto transport set to usb\n");
    }
    for alias in ["autolaunch", "auto-launch"] {
        let bad = env.cli(&[alias, "wat"], &[]);
        assert_eq!(out_code(&bad), 2, "{alias}");
        assert_eq!(
            out_stderr(&bad),
            "usage: sawt autolaunch [on|off]\n",
            "{alias}"
        );
        let set = env.cli(&[alias, "off"], &[]);
        assert_eq!(out_code(&set), 0, "{alias}: {}", out_stderr(&set));
        assert_eq!(out_stdout(&set), "USB auto-launch disabled\n");
    }

    // connect timeout uses the daemon status polling contract (exit 1).
    let connect = env.cli(&["connect", "--timeout", "100ms", "127.0.0.1:1"], &[]);
    assert_eq!(out_code(&connect), 1, "{}", out_stderr(&connect));
    assert!(
        out_stderr(&connect).contains("timed out waiting for stream"),
        "{}",
        out_stderr(&connect)
    );

    for alias in ["disconnect", "stop"] {
        let o = env.cli(&[alias], &[]);
        assert_eq!(out_code(&o), 0, "{alias}: {}", out_stderr(&o));
        assert_eq!(out_stdout(&o), "disconnected\n");
    }
    for alias in ["logs", "log"] {
        let o = env.cli(&[alias], &[]);
        assert_eq!(out_code(&o), 0, "{alias}: {}", out_stderr(&o));
        assert!(!out_stdout(&o).trim().is_empty());
    }
    let logs_json = env.cli(&["logs", "--json"], &[]);
    assert_eq!(out_code(&logs_json), 0);
    assert!(matches!(
        parse(out_stdout(&logs_json).trim()).unwrap(),
        sawt_rust::json::Value::Array(_)
    ));
    let web = env.cli(&["web", "--no-open"], &[]);
    assert_eq!(out_code(&web), 0, "{}", out_stderr(&web));
    assert_eq!(
        out_stdout(&web),
        format!("http://127.0.0.1:{port}/?token={TOKEN}\n")
    );

    handle.stop();
    d.shutdown();
    drop(env);
    drop(_env_guard);
}

#[test]
fn doctor_json_schema_and_goarch() {
    let env = CliEnv::new("parity-r4-doctor");
    env.write_fake(
        "pactl",
        "#!/bin/sh\nif [ \"$1\" = \"info\" ]; then printf 'Server Name: PulseAudio (on PipeWire)\\n'; exit 0; fi\nexit 1\n",
    );
    env.write_fake("adb", "#!/bin/sh\nexit 0\n");
    env.write_fake("xdg-open", "#!/bin/sh\nexit 0\n");
    env.write_fake("systemctl", "#!/bin/sh\nexit 1\n");
    let extra = [
        ("XDG_SESSION_TYPE", "wayland"),
        ("XDG_CURRENT_DESKTOP", "KDE"),
        ("DISPLAY", ":0"),
    ];
    let out = env.cli(&["doctor", "--json"], &extra);
    assert_eq!(
        out_code(&out),
        0,
        "stderr={} stdout={}",
        out_stderr(&out),
        out_stdout(&out)
    );
    let v = parse(out_stdout(&out).trim()).unwrap();
    let expected_arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" | "i686" => "386",
        "powerpc64" => {
            if cfg!(target_endian = "big") {
                "ppc64"
            } else {
                "ppc64le"
            }
        }
        other => other,
    };
    assert_eq!(v.get("version").unwrap().as_str(), Some("2.3.2"));
    assert_eq!(v.get("os").unwrap().as_str(), Some("linux"));
    assert_eq!(v.get("arch").unwrap().as_str(), Some(expected_arch));
    assert_eq!(v.get("ok").unwrap().as_bool(), Some(true));
    let checks = match v.get("checks").unwrap() {
        sawt_rust::json::Value::Array(items) => items,
        _ => panic!("checks not array"),
    };
    let names: Vec<&str> = checks
        .iter()
        .map(|c| c.get("name").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "config",
            "audio",
            "daemon",
            "adb",
            "session",
            "browser",
            "autostart",
            "systemd",
            "runtime",
        ]
    );
    for c in checks {
        for key in ["name", "status", "detail"] {
            assert!(
                c.get(key).and_then(|x| x.as_str()).is_some(),
                "doctor check missing {key}"
            );
        }
    }
    let human = env.cli(&["doctor"], &extra);
    assert_eq!(out_code(&human), 0);
    assert!(
        out_stdout(&human).starts_with(&format!("sawt 2.3.2 (linux/{expected_arch})\n\n")),
        "{}",
        out_stdout(&human)
    );
    assert!(out_stdout(&human).ends_with("\nno blocking problems\n"));
}

// ---------------------------------------------------------------------------
// API golden surface (auth/cookie/origin/content-type/body cap/static/no token)
// ---------------------------------------------------------------------------

struct HttpResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
    fn json(&self) -> sawt_rust::json::Value {
        parse(&self.text()).expect("json response")
    }
}

fn http_request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> HttpResp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(body) = body {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if let Some(body) = body {
        stream.write_all(body).unwrap();
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header end");
    let head = String::from_utf8_lossy(&raw[..pos]).to_string();
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let mut resp_headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            resp_headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    HttpResp {
        status,
        headers: resp_headers,
        body: raw[pos + 4..].to_vec(),
    }
}

fn start_test_server(cfg: Config, token: &str) -> (Daemon, ServerHandle, u16) {
    let sink = FakeSink::new("fake-parity-r4-sink");
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: Some(Arc::clone(&sink) as Arc<dyn AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    let server = Server::new(d.clone(), token);
    let mut last = String::new();
    for _ in 0..8 {
        let port = free_local_port();
        match server.start(&format!("127.0.0.1:{port}")) {
            Ok(handle) => return (d, handle, port),
            Err(e) => last = e,
        }
    }
    panic!("start parity server: {last}");
}

#[test]
fn api_golden_token_cookie_origin_content_type_cap_static_and_no_token_logs() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("parity-r4-api");
    let _env = ProcessEnvGuard::new(&tmp.path);
    let (d, handle, port) = start_test_server(Config::new_default(), TOKEN);
    let auth = format!("Bearer {TOKEN}");
    let cookie = format!("sawt_api={TOKEN}");

    let wrong = http_request(port, "GET", "/?token=wrong-token", &[], None);
    assert_eq!(wrong.status, 401);
    assert_eq!(wrong.text(), "invalid API token; run: sawt web\n");
    assert!(!wrong.text().contains(TOKEN));

    let exchange = http_request(port, "GET", &format!("/?token={TOKEN}&lang=ar"), &[], None);
    assert_eq!(exchange.status, 303);
    assert_eq!(exchange.header("location"), Some("/?lang=ar"));
    assert_eq!(
        exchange.header("set-cookie"),
        Some(format!("sawt_api={TOKEN}; Path=/; HttpOnly; SameSite=Strict").as_str())
    );
    assert!(!exchange.text().contains(TOKEN));
    for (k, v) in &exchange.headers {
        if !k.eq_ignore_ascii_case("set-cookie") {
            assert!(!v.contains(TOKEN), "token leaked in header {k}");
        }
    }

    let unauth = http_request(port, "GET", "/api/status", &[], None);
    assert_eq!(unauth.status, 401);
    assert_eq!(
        unauth.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(
        unauth.text().trim(),
        r#"{"error":"unauthorized; open the UI with: sawt web"}"#
    );
    let bearer = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(bearer.status, 200);
    assert_eq!(bearer.header("cache-control"), Some("no-store"));
    assert_eq!(bearer.json().get("state").unwrap().as_str(), Some("idle"));
    let cookie_ok = http_request(port, "GET", "/api/status", &[("Cookie", &cookie)], None);
    assert_eq!(cookie_ok.status, 200);

    let cross = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &auth), ("Origin", "http://evil.example")],
        None,
    );
    assert_eq!(cross.status, 403);
    assert_eq!(cross.text(), "cross-origin requests are not allowed\n");
    let same = format!("http://127.0.0.1:{port}");
    let same_origin = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &auth), ("Origin", same.as_str())],
        None,
    );
    assert_eq!(same_origin.status, 200);

    let wrong_ct = http_request(
        port,
        "POST",
        "/api/gain",
        &[("Authorization", &auth), ("Content-Type", "text/plain")],
        Some(br#"{"gain":1}"#),
    );
    assert_eq!(wrong_ct.status, 415);
    assert_eq!(wrong_ct.text(), "expected application/json\n");
    let mut big = b"{\"gain\":1,\"pad\":\"".to_vec();
    big.extend(std::iter::repeat_n(b'x', (1 << 20) + 64));
    big.extend_from_slice(b"\"}");
    let cap = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(&big),
    );
    assert_eq!(cap.status, 400);
    assert!(cap.text().contains("too large"), "{}", cap.text());
    let gain = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"gain":99}"#),
    );
    assert_eq!(gain.status, 200);
    assert_eq!(d.status().gain, 8.0);

    // Embedded UI bytes are exact Go assets, hashes and headers match.
    assert_eq!(INDEX_HTML.len(), 105_922);
    assert_eq!(
        hex_lower(&sha256(INDEX_HTML)),
        "b8a8350412822b59d890f14b839c8f312b6c4f4c691949ee6304a89f864e9df8"
    );
    assert_eq!(FAVICON_SVG.len(), 947);
    assert_eq!(
        hex_lower(&sha256(FAVICON_SVG)),
        "333baca921ddc2a89f023619105d142ef5f6f5b8b6e4fa15ccbce66527a69340"
    );
    for path in ["/", "/index.html", "/deep/spa/route?lang=ar"] {
        let r = http_request(port, "GET", path, &[], None);
        assert_eq!(r.status, 200, "{path}");
        assert_eq!(r.body, INDEX_HTML, "{path}");
        assert_eq!(r.header("content-type"), Some("text/html; charset=utf-8"));
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(r.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(
            r.header("content-security-policy"),
            Some("default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; media-src 'self'; connect-src 'self' ws:")
        );
    }
    let fav = http_request(port, "GET", "/favicon.svg", &[], None);
    assert_eq!(fav.status, 200);
    assert_eq!(fav.body, FAVICON_SVG);
    assert_eq!(fav.header("content-type"), Some("image/svg+xml"));

    // Token never leaks into logs or error responses.
    let logs = sawt_rust::daemon::logs_to_j(&d.logs()).compact();
    assert!(!logs.contains(TOKEN), "API token leaked into logs");
    for r in [wrong, unauth, cap] {
        assert!(!r.text().contains(TOKEN));
        for (k, v) in &r.headers {
            assert!(!v.contains(TOKEN), "token leaked in header {k}");
        }
    }
    for entry in d.logs() {
        assert!(!entry.message.contains(TOKEN));
    }

    handle.stop();
    d.shutdown();
    drop(_env);
    drop(tmp);
}

struct ProcessEnvGuard {
    saved: Vec<(&'static str, Option<String>)>,
}

impl ProcessEnvGuard {
    fn new(tmp: &Path) -> Self {
        let keys = [
            "XDG_CONFIG_HOME",
            "XDG_RUNTIME_DIR",
            "HOME",
            "XDG_DATA_HOME",
            "SAWT_DESKTOP_DIR",
            "SAWT_NO_CACHE_REFRESH",
            "XDG_CURRENT_DESKTOP",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "BROWSER",
            "PATH",
        ];
        let mut saved = Vec::new();
        for k in keys {
            saved.push((k, env::var(k).ok()));
        }
        let cfg = tmp.join("cfg");
        let home = tmp.join("home");
        let rt = tmp.join("rt");
        let data = tmp.join("data");
        for d in [&cfg, &home, &rt, &data] {
            fs::create_dir_all(d).unwrap();
        }
        env::set_var("XDG_CONFIG_HOME", &cfg);
        env::set_var("XDG_RUNTIME_DIR", &rt);
        env::set_var("HOME", &home);
        env::set_var("XDG_DATA_HOME", &data);
        env::set_var("SAWT_DESKTOP_DIR", tmp.join("Desktop"));
        env::set_var("SAWT_NO_CACHE_REFRESH", "1");
        env::set_var("XDG_CURRENT_DESKTOP", "KDE");
        env::remove_var("DISPLAY");
        env::remove_var("WAYLAND_DISPLAY");
        env::remove_var("BROWSER");
        Self { saved }
    }
}

impl Drop for ProcessEnvGuard {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            match v {
                Some(v) => env::set_var(k, v),
                None => env::remove_var(k),
            }
        }
    }
}
