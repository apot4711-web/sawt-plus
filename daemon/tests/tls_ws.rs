#![cfg(unix)]
mod common;

use common::*;
use sawt_rust::cancel::Cancel;
use sawt_rust::config::{self, Config};
use sawt_rust::daemon::{Daemon, DaemonOptions, State};
use sawt_rust::tls;
use sawt_rust::ws;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

static LOCK: Mutex<()> = Mutex::new(());

fn test_options(
    source: Option<std::sync::Arc<dyn sawt_rust::audio::AudioSink>>,
    mdns_hint: Option<String>,
) -> DaemonOptions {
    DaemonOptions {
        start_hotplug: false,
        source,
        mdns_hint: Some(mdns_hint.unwrap_or_default()),
    }
}

#[test]
fn tls_ffi_layout_matches_openssl_and_pins() {
    let tmp = TempDir::new("tls");
    let (cert, key, fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(&tmp.path, &cert, &key, "tls_only", &[]);
    let addr = phone.addr();
    let cancel = Cancel::new();

    // TOFU dial observes the same fingerprint as `openssl x509 -fingerprint`.
    let (conn, observed) =
        tls::dial_tls(&addr, "", Duration::from_secs(5), &cancel).expect("TOFU dial");
    assert_eq!(observed, openssl_fingerprint(&cert));
    assert_eq!(observed, fp);
    drop(conn);

    // Explicit matching pin succeeds.
    let (conn, observed2) =
        tls::dial_tls(&addr, &fp, Duration::from_secs(5), &cancel).expect("pinned dial");
    assert_eq!(observed2, fp);
    drop(conn);

    // Wrong pin fails closed with the exact Go-compatible error prefix.
    let wrong = "b".repeat(64);
    let err = match tls::dial_tls(&addr, &wrong, Duration::from_secs(5), &cancel) {
        Ok(_) => panic!("wrong pin must fail"),
        Err(e) => e,
    };
    assert_eq!(
        err,
        format!(
            "tls: certificate fingerprint mismatch (expected {}…, got {}…): the phone's certificate changed — re-pair with a new 6-digit code",
            &wrong[..12],
            &fp[..12]
        )
    );
}

#[test]
fn tls_supports_tls12_and_tls13() {
    let tmp = TempDir::new("tlsversions");
    let (cert, key, _fp) = generate_cert(&tmp.path);
    let cancel = Cancel::new();
    // Server requiring TLS 1.3 proves TLS 1.3 is enabled client-side.
    let phone13 = start_mock_phone(&tmp.path, &cert, &key, "tls_only", &["--min-tls", "1.3"]);
    let (_conn, _) = tls::dial_tls(&phone13.addr(), "", Duration::from_secs(5), &cancel)
        .expect("TLS 1.3 handshake");
    // Server capped at TLS 1.2 proves TLS 1.2 is enabled client-side.
    let phone12 = start_mock_phone(&tmp.path, &cert, &key, "tls_only", &["--max-tls", "1.2"]);
    let (_conn, _) = tls::dial_tls(&phone12.addr(), "", Duration::from_secs(5), &cancel)
        .expect("TLS 1.2 handshake");
}

#[test]
fn wss_hello_ready_stream_ping_pong_stats() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("wssready");
    let (cert, key, fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "ready",
        &[
            "--frames",
            "12",
            "--frame-interval-ms",
            "1",
            "--expected-token",
            "",
            "--name",
            "Fake Phone",
            "--id",
            "dev-1",
            "--advertised-fp",
            &fp,
        ],
    );
    let cfg_dir = TempDir::new("wssready-cfg");
    set_xdg_config(&cfg_dir.path);
    let sink = FakeSink::new("fake-sink");
    let mut cfg = Config::new_default();
    cfg.daemon.reconnect = false;
    let d = Daemon::with_options(
        cfg,
        test_options(
            Some(sink.clone() as std::sync::Arc<dyn sawt_rust::audio::AudioSink>),
            None,
        ),
    );

    d.start_stream(&phone.addr()).expect("start stream");
    assert!(
        wait_until(Duration::from_secs(6), || {
            let st = d.status();
            st.frames >= 12 && st.clients == 2
        }),
        "timed out: status={:?} logs={:?} events={:?}",
        d.status(),
        d.logs()
            .iter()
            .map(|l| l.message.clone())
            .collect::<Vec<_>>(),
        phone.event_list()
    );
    let st = d.status();
    assert_eq!(st.state, State::Streaming);
    assert_eq!(st.transport, "wifi");
    assert_eq!(st.device, "Fake Phone");
    assert_eq!(st.device_id, "dev-1");
    assert_eq!(st.address, phone.addr());
    assert_eq!(st.rate, 48000);
    assert_eq!(st.channels, 1);
    assert_eq!(st.frame_ms, 20);
    assert_eq!(st.clients, 2);
    assert_eq!(st.rtt_ms, 7);
    assert_eq!(st.frames, 12);
    assert_eq!(st.bytes, 12 * 1920);
    assert_eq!(st.dropped, 0);
    assert!(st.active);
    assert_eq!(st.queue_depth, 0);
    assert_eq!(st.queue_capacity, 8);

    let frames = sink.frames.lock().unwrap().clone();
    assert_eq!(frames.len(), 12);
    assert!(frames.iter().all(|f| f.len() == 1920));
    assert!(frames[0].iter().any(|&b| b != 0));

    let hello = phone.event("hello").expect("hello event");
    assert_eq!(hello.get("token_ok").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(
        hello.get("client").and_then(|v| v.as_str()),
        Some("sawt/3.0.0")
    );
    assert!(phone.has_event("ping"));
    let ping_ev = phone.event("ping").expect("ping event");
    assert!(ping_ev.get("t").and_then(|v| v.as_i64()).unwrap_or(0) > 0);
    assert!(phone.has_event("pong_sent"));
    assert!(phone.has_event("stats_sent"));
    assert!(phone.has_event("frames_sent"));

    let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
    assert!(logs
        .iter()
        .any(|m| m.starts_with("pinned TLS certificate for ")));
    assert!(logs
        .iter()
        .any(|m| m == "streaming from Fake Phone (48000 Hz, 1 ch)"));

    // Ready handling persisted the device entry with the observed pin.
    let saved = config::load().expect("load saved config");
    let dev = saved
        .find_device("dev-1")
        .expect("device saved after ready");
    assert_eq!(dev.name, "Fake Phone");
    assert_eq!(dev.address, phone.addr());
    assert_eq!(dev.cert_sha256, fp);
    assert!(dev.token.is_empty());

    d.shutdown();
    drop(phone);
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn wss_advertised_fingerprint_mismatch_fails_closed() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("wssmismatch");
    let (cert, key, _fp) = generate_cert(&tmp.path);
    let wrong = "c".repeat(64);
    let phone = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "ready",
        &["--frames", "0", "--advertised-fp", &wrong],
    );
    let cfg_dir = TempDir::new("wssmismatch-cfg");
    set_xdg_config(&cfg_dir.path);
    let sink = FakeSink::new("fake-sink");
    let mut cfg = Config::new_default();
    cfg.daemon.reconnect = false;
    let d = Daemon::with_options(
        cfg,
        test_options(
            Some(sink.clone() as std::sync::Arc<dyn sawt_rust::audio::AudioSink>),
            None,
        ),
    );
    d.start_stream(&phone.addr()).expect("start stream");
    assert!(
        wait_until(Duration::from_secs(4), || d.status().state == State::Error),
        "daemon did not reach error state: {:?}",
        d.status()
    );
    let st = d.status();
    assert!(st.error.starts_with("tls: server advertised cert_sha256 "));
    assert!(st.error.contains("but presented"));
    assert_eq!(sink.frame_count(), 0);
    assert!(!phone.has_event("frames_sent"));
    d.shutdown();
    drop(phone);
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn wss_pair_uses_mdns_hint_enforces_pin_and_persists_token() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("pair");
    let (cert, key, fp) = generate_cert(&tmp.path);
    let cancel = Cancel::new();

    // Matching mDNS hint is used as the expected pin (not just TOFU).
    let phone = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "pair_ok",
        &[
            "--expected-code",
            "123456",
            "--name",
            "Paired Phone",
            "--id",
            "pair-dev",
            "--token",
            "tok-from-phone",
            "--advertised-fp",
            &fp,
        ],
    );
    let cfg_dir = TempDir::new("pair-cfg");
    set_xdg_config(&cfg_dir.path);
    let d = Daemon::with_options(Config::new_default(), test_options(None, Some(fp.clone())));
    let entry = d
        .pair(&phone.addr(), "123456", &cancel)
        .expect("pair success");
    assert_eq!(entry.token, "tok-from-phone");
    assert_eq!(entry.id, "pair-dev");
    assert_eq!(entry.name, "Paired Phone");
    assert_eq!(entry.address, phone.addr());
    assert_eq!(entry.cert_sha256, fp);
    assert_eq!(d.status().state, State::Idle);
    let ev = phone.event("pair").expect("pair message sent");
    assert_eq!(ev.get("code_ok").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(
        ev.get("client").and_then(|v| v.as_str()),
        Some("sawt/3.0.0")
    );
    assert!(d
        .logs()
        .iter()
        .any(|l| l.message == "paired with Paired Phone"));
    let saved = config::load().expect("load saved config");
    let dev = saved.find_device("pair-dev").expect("saved paired device");
    assert_eq!(dev.token, "tok-from-phone");
    assert_eq!(dev.cert_sha256, fp);
    d.shutdown();
    drop(phone);

    // Wrong mDNS hint aborts inside TLS before any pair/token data.
    let phone2 = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "pair_ok",
        &["--expected-code", "123456"],
    );
    set_xdg_config(&TempDir::new("pair-cfg2").path);
    let wrong_hint = "d".repeat(64);
    let d2 = Daemon::with_options(
        Config::new_default(),
        test_options(None, Some(wrong_hint.clone())),
    );
    let err = d2
        .pair(&phone2.addr(), "123456", &cancel)
        .expect_err("hint mismatch must fail");
    assert!(
        err.contains("certificate fingerprint mismatch"),
        "err={err}"
    );
    assert_eq!(d2.status().state, State::Error);
    assert!(
        !phone2.has_event("pair"),
        "no pair message before pin check"
    );
    d2.shutdown();
    drop(phone2);

    // Empty mDNS hint = TOFU pairing; server rejection records throttle.
    let phone3 = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "pair_reject",
        &["--retry-after", "0"],
    );
    let cfg3 = TempDir::new("pair-cfg3");
    set_xdg_config(&cfg3.path);
    let d3 = Daemon::with_options(
        Config::new_default(),
        test_options(None, Some(String::new())),
    );
    let err = d3
        .pair(&phone3.addr(), "000000", &cancel)
        .expect_err("reject must fail");
    assert_eq!(err, "pairing rejected: invalid code");
    assert_eq!(d3.status().state, State::Error);
    assert!(phone3.has_event("pair"));
    let ev = phone3.event("pair").unwrap();
    assert_eq!(ev.get("code_ok").and_then(|v| v.as_bool()), Some(false));
    // Pairing rejection was noted toward the throttle.
    let key = config::normalize_address(&phone3.addr());
    assert!(d3.pair_wait(&key).unwrap() > Duration::ZERO);
    assert!(d3
        .logs()
        .iter()
        .any(|l| l.message.starts_with("pairing failed: pairing rejected")));
    d3.shutdown();
    drop(phone3);
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn wss_verify_rediscover_dials_with_pin() {
    let tmp = TempDir::new("verify");
    let (cert, key, fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(&tmp.path, &cert, &key, "verify", &[]);
    let cancel = Cancel::new();
    let (_conn, observed) = ws::dial_wss(&phone.addr(), &fp, &cancel).expect("pinned wss");
    assert_eq!(observed, fp);
    assert!(
        wait_until(Duration::from_secs(2), || phone.has_event("verified")),
        "mock did not complete upgrade: {:?}",
        phone.event_list()
    );
}

#[test]
fn rediscover_candidate_requires_matching_pin() {
    let tmp = TempDir::new("verifypin");
    let (cert, key, fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(&tmp.path, &cert, &key, "verify", &[]);
    let cancel = Cancel::new();
    let d = Daemon::with_options(
        Config::new_default(),
        test_options(None, Some(String::new())),
    );
    let good = sawt_rust::config::DeviceEntry {
        id: "dev".into(),
        name: "Phone".into(),
        address: phone.addr(),
        cert_sha256: fp.clone(),
        ..Default::default()
    };
    assert!(d.verify_rediscover_candidate(&good, &phone.addr(), &cancel));
    let bad = sawt_rust::config::DeviceEntry {
        cert_sha256: "e".repeat(64),
        ..good.clone()
    };
    assert!(!d.verify_rediscover_candidate(&bad, &phone.addr(), &cancel));
    let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
    assert!(logs.iter().any(|m| m.contains("failed identity check")));
    let no_pin = sawt_rust::config::DeviceEntry {
        cert_sha256: String::new(),
        ..good
    };
    assert!(!d.verify_rediscover_candidate(&no_pin, "192.0.2.1:8765", &cancel));
    assert!(d
        .logs()
        .iter()
        .any(|l| l.message.contains("no pinned certificate")));
    d.shutdown();
    drop(phone);
}

#[test]
fn wss_shared_deadline_covers_upgrade_and_cancel() {
    let tmp = TempDir::new("deadline");
    let (cert, key, _fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(&tmp.path, &cert, &key, "slow_upgrade", &[]);
    let cancel = Cancel::new();
    let start = Instant::now();
    let err =
        match ws::dial_wss_with_timeout(&phone.addr(), "", &cancel, Duration::from_millis(250)) {
            Ok(_) => panic!("slow upgrade must time out"),
            Err(e) => e,
        };
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(1500),
        "HTTP upgrade ignored shared deadline: {elapsed:?}"
    );
    assert!(err.contains("timeout"), "err={err}");
    assert!(
        wait_until(Duration::from_secs(2), || phone
            .has_event("slow_upgrade_request")),
        "server never received upgrade request: {:?}",
        phone.event_list()
    );
    drop(phone);

    // Cooperative cancellation during the same shared-deadline dial.
    let phone2 = start_mock_phone(&tmp.path, &cert, &key, "slow_upgrade", &[]);
    let cancel2 = Cancel::new();
    let c = cancel2.clone();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        c.cancel();
    });
    let start = Instant::now();
    let err = match ws::dial_wss_until(
        &phone2.addr(),
        "",
        &cancel2,
        Instant::now() + Duration::from_secs(5),
    ) {
        Ok(_) => panic!("cancelled dial must fail"),
        Err(e) => e,
    };
    assert!(start.elapsed() < Duration::from_secs(1), "cancel too slow");
    assert_eq!(err, "context canceled");
    canceller.join().unwrap();
    drop(phone2);
}

#[test]
fn ws_fragmented_masked_server_frame_and_read_limit() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("ws_edge");
    let (cert, key, fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "ws_fragmented",
        &["--advertised-fp", &fp],
    );
    let cfg_dir = TempDir::new("ws-edge-cfg");
    set_xdg_config(&cfg_dir.path);
    let sink = FakeSink::new("fake-sink");
    let mut cfg = Config::new_default();
    cfg.daemon.reconnect = false;
    let d = Daemon::with_options(
        cfg,
        test_options(
            Some(sink.clone() as std::sync::Arc<dyn sawt_rust::audio::AudioSink>),
            None,
        ),
    );
    d.start_stream(&phone.addr()).unwrap();
    assert!(
        wait_until(Duration::from_secs(4), || {
            let st = d.status();
            st.frames >= 1 && st.clients == 3
        }),
        "fragmented/masked stream failed: {:?} logs={:?}",
        d.status(),
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );
    let expected: Vec<u8> = (0..1920usize).map(|i| ((i * 7 + 3) % 251) as u8).collect();
    let frames = sink.frames.lock().unwrap().clone();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0], expected);
    assert_eq!(d.status().rtt_ms, 4);
    assert!(phone.has_event("fragmented_sent"));
    assert!(phone.has_event("masked_stats_sent"));
    let hello = phone.event("hello").expect("hello");
    assert_eq!(hello.get("token_ok").and_then(|v| v.as_bool()), Some(true));
    d.shutdown();
    drop(phone);

    // Post-ready read limit is min(frame_bytes*4, 256KiB) = 7680; 8000 must
    // fail closed and never reach ProcessPCM.
    let phone2 = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "ws_oversize",
        &["--advertised-fp", &fp],
    );
    let cfg_dir2 = TempDir::new("ws-edge-cfg2");
    set_xdg_config(&cfg_dir2.path);
    let sink2 = FakeSink::new("fake-sink2");
    let mut cfg2 = Config::new_default();
    cfg2.daemon.reconnect = false;
    let d2 = Daemon::with_options(
        cfg2,
        test_options(
            Some(sink2.clone() as std::sync::Arc<dyn sawt_rust::audio::AudioSink>),
            None,
        ),
    );
    d2.start_stream(&phone2.addr()).unwrap();
    assert!(
        wait_until(Duration::from_secs(4), || {
            d2.status().state == State::Error
        }),
        "oversize frame did not error: {:?}",
        d2.status()
    );
    assert!(
        d2.status().error.contains("websocket: read limit exceeded"),
        "error={:?}",
        d2.status().error
    );
    assert_eq!(sink2.frame_count(), 0);
    d2.shutdown();
    drop(phone2);
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn ws_pair_required_stops_and_advertised_fingerprint_mismatch_fails() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("pair_required");
    let (cert, key, fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "pair_required",
        &["--advertised-fp", &fp],
    );
    let cfg_dir = TempDir::new("pair-req-cfg");
    set_xdg_config(&cfg_dir.path);
    let sink = FakeSink::new("fake-sink");
    let mut cfg = Config::new_default();
    cfg.daemon.reconnect = true;
    let d = Daemon::with_options(
        cfg,
        test_options(
            Some(sink.clone() as std::sync::Arc<dyn sawt_rust::audio::AudioSink>),
            None,
        ),
    );
    d.start_stream(&phone.addr()).unwrap();
    assert!(
        wait_until(Duration::from_secs(4), || {
            d.status().state == State::Pairing
        }),
        "pair_required did not set pairing state: {:?}",
        d.status()
    );
    let st = d.status();
    assert_eq!(st.error, "device requires pairing");
    assert_eq!(st.frames, 0);
    let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
    assert!(
        logs.iter().any(|m| m
            == &format!(
                "pairing required for {}; use the pair command",
                phone.addr()
            )),
        "{logs:?}"
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        d.status().state,
        State::Pairing,
        "pair_required must not reconnect"
    );
    let hello_count = phone
        .event_list()
        .iter()
        .filter(|e| e.get("event").and_then(|v| v.as_str()) == Some("hello"))
        .count();
    assert_eq!(hello_count, 1);
    assert_eq!(sink.frame_count(), 0);
    d.shutdown();
    drop(phone);

    // pair_required with contradictory advertised cert_sha256 fails closed.
    let wrong = "f".repeat(64);
    let phone2 = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "pair_required",
        &["--advertised-fp", &wrong],
    );
    let cfg_dir2 = TempDir::new("pair-req-cfg2");
    set_xdg_config(&cfg_dir2.path);
    let sink2 = FakeSink::new("fake-sink2");
    let mut cfg2 = Config::new_default();
    cfg2.daemon.reconnect = false;
    let d2 = Daemon::with_options(
        cfg2,
        test_options(
            Some(sink2.clone() as std::sync::Arc<dyn sawt_rust::audio::AudioSink>),
            None,
        ),
    );
    d2.start_stream(&phone2.addr()).unwrap();
    assert!(
        wait_until(Duration::from_secs(4), || {
            d2.status().state == State::Error
        }),
        "advertised mismatch did not error: {:?}",
        d2.status()
    );
    assert!(
        d2.status()
            .error
            .starts_with("tls: server advertised cert_sha256 "),
        "error={:?}",
        d2.status().error
    );
    assert_eq!(sink2.frame_count(), 0);
    d2.shutdown();
    drop(phone2);
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn wss_pair_reject_clamps_untrusted_retry_after() {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("retryextreme");
    let (cert, key, _fp) = generate_cert(&tmp.path);
    let cancel = Cancel::new();
    for (arg, min_secs, max_secs) in [
        ("--retry-after=9223372036854775807", 280, 300),
        ("--retry-after=-5", 1, 3),
    ] {
        let phone = start_mock_phone(&tmp.path, &cert, &key, "pair_reject", &[arg]);
        let cfg_dir = TempDir::new("retryextreme-cfg");
        set_xdg_config(&cfg_dir.path);
        let d = Daemon::with_options(
            Config::new_default(),
            test_options(None, Some(String::new())),
        );
        let err = d
            .pair(&phone.addr(), "000000", &cancel)
            .expect_err("pair reject must fail");
        assert_eq!(err, "pairing rejected: invalid code");
        let key = config::normalize_address(&phone.addr());
        let wait = d.pair_wait(&key).unwrap();
        assert!(
            wait >= Duration::from_secs(min_secs) && wait <= Duration::from_secs(max_secs),
            "retry_after {arg}: wait={wait:?}, want {min_secs}..={max_secs}s"
        );
        d.shutdown();
        drop(phone);
    }
    std::env::remove_var("XDG_CONFIG_HOME");
}
