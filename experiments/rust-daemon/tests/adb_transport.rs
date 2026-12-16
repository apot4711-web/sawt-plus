mod common;

use common::*;
use sawt_rust::config::DeviceEntry;
use sawt_rust::daemon::{Daemon, DaemonOptions, State};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

fn write_fake_adb(dir: &Path) -> std::path::PathBuf {
    fs::create_dir_all(dir).unwrap();
    let script = dir.join("adb");
    let body = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" forward tcp:0 "*) printf '%s\n' "$FAKE_ADB_PORT" ;;
  *" shell pidof "*) if [ "$FAKE_ADB_PIDOF" = "1" ]; then echo 1234; else exit 1; fi ;;
  *" shell dumpsys package "*)
    if [ "$FAKE_ADB_GRANT" = "1" ]; then
      echo "android.permission.RECORD_AUDIO: granted=true"
      echo "android.permission.POST_NOTIFICATIONS: granted=true"
    else
      echo "not granted"
    fi
    ;;
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf '%s\tdevice product:x model:FakeModel device:y transport_id:1\n' "${FAKE_ADB_SERIAL:-SERIAL1}"
    ;;
  *" wait-for-device "*) exit 0 ;;
  *" kill-server "*) exit 0 ;;
  *" start-server "*)
    if [ "$FAKE_ADB_START_FAIL" = "1" ]; then
      echo "start failed" >&2
      exit 1
    fi
    exit 0
    ;;
  *" forward --remove "*) exit 0 ;;
  *" shell am start "*) exit 0 ;;
  *" shell pm grant "*) exit 0 ;;
  *) exit 0 ;;
esac
"#;
    fs::write(&script, body).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn toml_config(
    source_audio: &str,
    devices: &[DeviceEntry],
    reconnect: bool,
    launch_app: bool,
    auto_connect: bool,
    auto_transport: &str,
) -> String {
    let mut out = String::new();
    out.push_str("[audio]\n");
    out.push_str(&format!("  source_name = \"{source_audio}\"\n"));
    out.push_str("[daemon]\n");
    out.push_str("  web_addr = \"127.0.0.1:8787\"\n");
    out.push_str(&format!("  auto_connect = {auto_connect}\n"));
    out.push_str(&format!("  auto_transport = \"{auto_transport}\"\n"));
    out.push_str(&format!("  launch_app = {launch_app}\n"));
    out.push_str(&format!("  reconnect = {reconnect}\n"));
    out.push_str("[ui]\n  theme = \"auto\"\n");
    for d in devices {
        out.push_str("[[devices]]\n");
        if !d.id.is_empty() {
            out.push_str(&format!("  id = \"{}\"\n", d.id));
        }
        if !d.name.is_empty() {
            out.push_str(&format!("  name = \"{}\"\n", d.name));
        }
        out.push_str(&format!("  address = \"{}\"\n", d.address));
        if !d.token.is_empty() {
            out.push_str(&format!("  token = \"{}\"\n", d.token));
        }
    }
    out
}

#[test]
fn adb_transport_token_frames_reconnect_launch_and_ambiguous_token() {
    let tmp = TempDir::new("adb");
    let bin_dir = tmp.path.join("bin");
    write_fake_adb(&bin_dir);
    // Isolate from the real host adb (and any real phone/Go daemon).
    std::env::set_var("PATH", &bin_dir);
    let log_path = tmp.path.join("adb.log");
    std::env::set_var("FAKE_ADB_LOG", &log_path);

    // ---------------- Scenario 1: one saved token, reconnect, running app
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::env::set_var("FAKE_ADB_PORT", port.to_string());
    std::env::set_var("FAKE_ADB_SERIAL", "SERIAL1");
    std::env::set_var("FAKE_ADB_PIDOF", "1");
    std::env::set_var("FAKE_ADB_GRANT", "1");

    let connections = Arc::new(AtomicU64::new(0));
    let server_frames = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let token_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let listener_thread = {
        let connections = Arc::clone(&connections);
        let server_frames = Arc::clone(&server_frames);
        let token_seen = Arc::clone(&token_seen);
        thread::spawn(move || {
            // Accept two connections (initial + reconnect after 1s backoff).
            for conn_index in 0..2 {
                let (mut conn, _) = listener.accept().unwrap();
                connections.fetch_add(1, Ordering::SeqCst);
                let mut line = Vec::new();
                let mut byte = [0u8; 1];
                while byte[0] != b'\n' {
                    match conn.read(&mut byte) {
                        Ok(1) => line.push(byte[0]),
                        _ => break,
                    }
                }
                token_seen
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&line).to_string());
                let frames_to_send = if conn_index == 0 { 3 } else { 2 };
                for i in 0..frames_to_send {
                    let mut frame = vec![0u8; 1920];
                    let marker = ((conn_index + 1) * 10 + i) as u8;
                    for chunk in frame.chunks_mut(2) {
                        chunk[0] = marker;
                    }
                    server_frames.lock().unwrap().push(frame.clone());
                    let _ = conn.write_all(&frame);
                }
                if conn_index == 0 {
                    // Close to trigger reconnect backoff.
                    drop(conn);
                } else {
                    // Keep second connection open until the daemon closes it.
                    let mut tmp = [0u8; 64];
                    let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
                    loop {
                        match conn.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(_) => {}
                            Err(e)
                                if e.kind() == std::io::ErrorKind::WouldBlock
                                    || e.kind() == std::io::ErrorKind::TimedOut => {}
                            Err(_) => break,
                        }
                    }
                }
            }
        })
    };

    let cfg1_dir = TempDir::new("adb-cfg1");
    let cfg_home1 = cfg1_dir.path.join("xdg");
    fs::create_dir_all(&cfg_home1).unwrap();
    let cfg_dir1 = cfg_home1.join("sawt-plus");
    fs::create_dir_all(&cfg_dir1).unwrap();
    fs::write(
        cfg_dir1.join("config.toml"),
        toml_config(
            "sawt-plus-rust-test-adb1",
            &[DeviceEntry {
                id: "wifi-paired".into(),
                name: "Phone".into(),
                address: "192.168.1.5:8765".into(),
                token: "tok123".into(),
                cert_sha256: "a".repeat(64),
            }],
            true,
            true,
            false,
            "auto",
        ),
    )
    .unwrap();
    std::env::set_var("XDG_CONFIG_HOME", &cfg_home1);
    let cfg = sawt_rust::config::load().unwrap();
    let sink = FakeSink::new("fake-adb-sink");
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: Some(sink.clone() as Arc<dyn sawt_rust::audio::AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    d.start_stream("adb:SERIAL1").unwrap();
    assert!(
        wait_until(Duration::from_secs(8), || {
            let st = d.status();
            st.frames >= 5
                && st.state == State::Streaming
                && connections.load(Ordering::SeqCst) == 2
        }),
        "timed out: status={:?} connections={} logs={:?}",
        d.status(),
        connections.load(Ordering::SeqCst),
        d.logs()
            .iter()
            .map(|l| l.message.clone())
            .collect::<Vec<_>>()
    );
    let st = d.status();
    assert_eq!(st.transport, "adb");
    assert_eq!(st.address, "adb:SERIAL1");
    assert_eq!(st.device, "FakeModel");
    assert_eq!(st.clients, 1);
    assert_eq!(st.frames, 5);
    assert_eq!(st.bytes, 5 * 1920);
    assert_eq!(st.dropped, 0);
    assert_eq!(sink.frame_count(), 5);
    assert_eq!(
        token_seen.lock().unwrap().as_slice(),
        &["TOKEN tok123\n".to_string(), "TOKEN tok123\n".to_string()]
    );
    for sent in server_frames.lock().unwrap().iter() {
        assert_eq!(sent.len(), 1920);
    }
    let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
    assert!(logs.iter().any(|m| m == "waiting for ADB device SERIAL1"));
    assert!(logs.iter().any(|m| m == "streaming over ADB from SERIAL1"));
    assert_eq!(
        logs.iter()
            .filter(|m| *m == "Sawt+ app is already running; not relaunching it")
            .count(),
        1,
        "running hint must appear once per daemon: {logs:?}"
    );
    assert!(logs.iter().any(|m| m.starts_with("adb: adb stream:")));
    d.shutdown();
    let _ = listener_thread.join();
    let adb_log = fs::read_to_string(&log_path).unwrap();
    assert!(adb_log.contains("-s SERIAL1 wait-for-device"), "{adb_log}");
    assert!(adb_log.contains("-s SERIAL1 devices -l"), "{adb_log}");
    assert!(adb_log.contains("-s SERIAL1 shell dumpsys package com.sawtplus.app"));
    assert!(adb_log.contains("-s SERIAL1 shell pidof com.sawtplus.app"));
    assert!(adb_log.contains("-s SERIAL1 forward tcp:0 localabstract:sawt-plus"));
    assert!(adb_log.contains(&format!("-s SERIAL1 forward --remove tcp:{port}")));

    // ---------------- Scenario 2: ambiguous tokens, grant + launch app
    let _ = fs::remove_file(&log_path);
    let listener2 = TcpListener::bind("127.0.0.1:0").unwrap();
    let port2 = listener2.local_addr().unwrap().port();
    std::env::set_var("FAKE_ADB_PORT", port2.to_string());
    std::env::set_var("FAKE_ADB_SERIAL", "SERIAL2");
    std::env::set_var("FAKE_ADB_PIDOF", "0");
    std::env::set_var("FAKE_ADB_GRANT", "0");
    let sent_frame = Arc::new({
        let mut frame = vec![0u8; 1920];
        for (i, b) in frame.iter_mut().enumerate() {
            *b = ((i * 7 + 3) % 251) as u8;
        }
        frame
    });
    let received_from_daemon = Arc::new(Mutex::new(Vec::<u8>::new()));
    let server2 = {
        let sent_frame = Arc::clone(&sent_frame);
        let received_from_daemon = Arc::clone(&received_from_daemon);
        thread::spawn(move || {
            let (mut conn, _) = listener2.accept().unwrap();
            // The daemon must send nothing (no TOKEN line) when the saved
            // token is ambiguous; a short read should time out with no data.
            let _ = conn.set_read_timeout(Some(Duration::from_millis(150)));
            let mut probe = [0u8; 64];
            if let Ok(n) = conn.read(&mut probe) {
                received_from_daemon
                    .lock()
                    .unwrap()
                    .extend_from_slice(&probe[..n]);
            }
            let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
            conn.write_all(&sent_frame).unwrap();
            let mut tmp = [0u8; 64];
            loop {
                match conn.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => received_from_daemon
                        .lock()
                        .unwrap()
                        .extend_from_slice(&tmp[..n]),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
            }
        })
    };
    let cfg2_dir = TempDir::new("adb-cfg2");
    let cfg_home2 = cfg2_dir.path.join("xdg");
    let cfg_dir2 = cfg_home2.join("sawt-plus");
    fs::create_dir_all(&cfg_dir2).unwrap();
    fs::write(
        cfg_dir2.join("config.toml"),
        toml_config(
            "sawt-plus-rust-test-adb2",
            &[
                DeviceEntry {
                    id: "a".into(),
                    name: "Phone A".into(),
                    address: "192.168.1.5:8765".into(),
                    token: "tokA".into(),
                    cert_sha256: String::new(),
                },
                DeviceEntry {
                    id: "b".into(),
                    name: "Phone B".into(),
                    address: "192.168.1.6:8765".into(),
                    token: "tokB".into(),
                    cert_sha256: String::new(),
                },
            ],
            false,
            true,
            false,
            "auto",
        ),
    )
    .unwrap();
    std::env::set_var("XDG_CONFIG_HOME", &cfg_home2);
    let cfg2 = sawt_rust::config::load().unwrap();
    let sink2 = FakeSink::new("fake-adb-sink2");
    let d2 = Daemon::with_options(
        cfg2,
        DaemonOptions {
            start_hotplug: false,
            source: Some(sink2.clone() as Arc<dyn sawt_rust::audio::AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    d2.start_stream("adb:SERIAL2").unwrap();
    assert!(
        wait_until(Duration::from_secs(4), || d2.status().frames >= 1),
        "timed out: status={:?} logs={:?}",
        d2.status(),
        d2.logs()
            .iter()
            .map(|l| l.message.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        received_from_daemon.lock().unwrap().is_empty(),
        "ambiguous tokens must send no TOKEN line: {:?}",
        String::from_utf8_lossy(&received_from_daemon.lock().unwrap())
    );
    assert_eq!(sink2.frames.lock().unwrap().len(), 1);
    assert_eq!(sink2.frames.lock().unwrap()[0], *sent_frame);
    let st2 = d2.status();
    assert_eq!(st2.transport, "adb");
    assert_eq!(st2.address, "adb:SERIAL2");
    assert_eq!(st2.device, "FakeModel");
    assert_eq!(st2.clients, 1);
    let logs2: Vec<String> = d2.logs().into_iter().map(|l| l.message).collect();
    assert!(logs2.contains(
        &"ADB: no unambiguous pairing token; relying on the phone's UID trust (app 2.2.0+)"
            .to_string()
    ));
    assert!(logs2.iter().any(|m| m == "streaming over ADB from SERIAL2"));
    assert!(!logs2
        .iter()
        .any(|m| m == "Sawt+ app is already running; not relaunching it"));
    d2.shutdown();
    let _ = server2.join();
    let adb_log2 = fs::read_to_string(&log_path).unwrap();
    for perm in [
        "android.permission.RECORD_AUDIO",
        "android.permission.POST_NOTIFICATIONS",
    ] {
        assert!(
            adb_log2.contains(&format!(
                "-s SERIAL2 shell pm grant com.sawtplus.app {perm}"
            )),
            "missing grant {perm}: {adb_log2}"
        );
    }
    assert!(
        adb_log2.contains("-s SERIAL2 shell am start -n com.sawtplus.app/.MainActivity"),
        "{adb_log2}"
    );

    // ---------------- Scenario 3: hotplug appearance auto-connect (3 s)
    let _ = fs::remove_file(&log_path);
    let listener3 = TcpListener::bind("127.0.0.1:0").unwrap();
    let port3 = listener3.local_addr().unwrap().port();
    std::env::set_var("FAKE_ADB_PORT", port3.to_string());
    std::env::set_var("FAKE_ADB_SERIAL", "SERIAL3");
    std::env::set_var("FAKE_ADB_PIDOF", "1");
    std::env::set_var("FAKE_ADB_GRANT", "1");
    let token3 = Arc::new(Mutex::new(String::new()));
    let server3 = {
        let token3 = Arc::clone(&token3);
        thread::spawn(move || {
            let (mut conn, _) = listener3.accept().unwrap();
            let mut line = Vec::new();
            let mut byte = [0u8; 1];
            while byte[0] != b'\n' {
                match conn.read(&mut byte) {
                    Ok(1) => line.push(byte[0]),
                    _ => break,
                }
            }
            *token3.lock().unwrap() = String::from_utf8_lossy(&line).to_string();
            let frame = vec![0x5au8; 1920];
            let _ = conn.write_all(&frame);
            let mut tmp = [0u8; 64];
            let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
            loop {
                match conn.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
            }
        })
    };
    let cfg3_dir = TempDir::new("adb-cfg3");
    let cfg_home3 = cfg3_dir.path.join("xdg");
    let cfg_dir3 = cfg_home3.join("sawt-plus");
    fs::create_dir_all(&cfg_dir3).unwrap();
    fs::write(
        cfg_dir3.join("config.toml"),
        toml_config(
            "sawt-plus-rust-test-adb3",
            &[DeviceEntry {
                id: "paired3".into(),
                name: "Phone3".into(),
                address: "192.168.1.7:8765".into(),
                token: "tokC".into(),
                cert_sha256: "c".repeat(64),
            }],
            false,
            false,
            true,
            "auto",
        ),
    )
    .unwrap();
    std::env::set_var("XDG_CONFIG_HOME", &cfg_home3);
    let cfg3 = sawt_rust::config::load().unwrap();
    let sink3 = FakeSink::new("fake-adb-sink3");
    let d3 = Daemon::with_options(
        cfg3,
        DaemonOptions {
            start_hotplug: true,
            source: Some(sink3 as Arc<dyn sawt_rust::audio::AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    assert!(
        wait_until(Duration::from_secs(8), || {
            let st = d3.status();
            st.frames >= 1 && st.state == State::Streaming
        }),
        "hotplug did not auto-connect: status={:?} logs={:?}",
        d3.status(),
        d3.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );
    let st3 = d3.status();
    assert_eq!(st3.transport, "adb");
    assert_eq!(st3.address, "adb:SERIAL3");
    assert_eq!(st3.device, "FakeModel");
    assert_eq!(*token3.lock().unwrap(), "TOKEN tokC\n");
    let logs3: Vec<String> = d3.logs().into_iter().map(|l| l.message).collect();
    assert!(
        logs3
            .iter()
            .any(|m| m == "USB device SERIAL3 attached; auto-connecting"),
        "{logs3:?}"
    );
    assert!(logs3.iter().any(|m| m == "streaming over ADB from SERIAL3"));
    d3.shutdown();
    let _ = server3.join();

    // ---------------- RestartServer command shapes/failure
    let _ = fs::remove_file(&log_path);
    std::env::set_var("FAKE_ADB_START_FAIL", "0");
    sawt_rust::adb::restart_server().expect("restart_server success");
    let restart_log = fs::read_to_string(&log_path).unwrap();
    assert!(
        restart_log.lines().any(|l| l == "kill-server"),
        "{restart_log}"
    );
    assert!(
        restart_log.lines().any(|l| l == "start-server"),
        "{restart_log}"
    );
    std::env::set_var("FAKE_ADB_START_FAIL", "1");
    let err = sawt_rust::adb::restart_server().unwrap_err();
    assert!(err.starts_with("adb start-server:"), "{err}");
    assert!(err.contains("start failed"), "{err}");
    std::env::remove_var("FAKE_ADB_START_FAIL");

    // ---------------- Scenario 4: USB preference takeover from failed Wi-Fi
    let _ = fs::remove_file(&log_path);
    let listener4 = TcpListener::bind("127.0.0.1:0").unwrap();
    let port4 = listener4.local_addr().unwrap().port();
    std::env::set_var("FAKE_ADB_PORT", port4.to_string());
    std::env::set_var("FAKE_ADB_SERIAL", "SERIAL4");
    std::env::set_var("FAKE_ADB_PIDOF", "1");
    std::env::set_var("FAKE_ADB_GRANT", "1");
    let token4 = Arc::new(Mutex::new(String::new()));
    let server4 = {
        let token4 = Arc::clone(&token4);
        thread::spawn(move || {
            let (mut conn, _) = listener4.accept().unwrap();
            let mut line = Vec::new();
            let mut byte = [0u8; 1];
            while byte[0] != b'\n' {
                match conn.read(&mut byte) {
                    Ok(1) => line.push(byte[0]),
                    _ => break,
                }
            }
            *token4.lock().unwrap() = String::from_utf8_lossy(&line).to_string();
            let _ = conn.write_all(&vec![0x33u8; 1920]);
            let mut tmp = [0u8; 64];
            let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
            loop {
                match conn.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
            }
        })
    };
    let cfg4_dir = TempDir::new("adb-cfg4");
    let cfg_home4 = cfg4_dir.path.join("xdg");
    let cfg_dir4 = cfg_home4.join("sawt-plus");
    fs::create_dir_all(&cfg_dir4).unwrap();
    fs::write(
        cfg_dir4.join("config.toml"),
        toml_config(
            "sawt-plus-rust-test-adb4",
            &[DeviceEntry {
                id: "paired4".into(),
                name: "Phone4".into(),
                address: "192.168.1.8:8765".into(),
                token: "tokD".into(),
                cert_sha256: "d".repeat(64),
            }],
            false,
            false,
            true,
            "usb",
        ),
    )
    .unwrap();
    std::env::set_var("XDG_CONFIG_HOME", &cfg_home4);
    let cfg4 = sawt_rust::config::load().unwrap();
    let sink4 = FakeSink::new("fake-adb-sink4");
    let d4 = Daemon::with_options(
        cfg4,
        DaemonOptions {
            start_hotplug: true,
            source: Some(sink4 as Arc<dyn sawt_rust::audio::AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    // Put the daemon into the failed Wi-Fi state with a different target so
    // the hotplug watcher's USB preference must take over.
    d4.start_stream("127.0.0.1:1").unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        d4.status().state == State::Error
    }));
    assert!(
        wait_until(Duration::from_secs(8), || {
            let st = d4.status();
            st.frames >= 1 && st.state == State::Streaming && st.address == "adb:SERIAL4"
        }),
        "USB takeover did not connect: status={:?} logs={:?}",
        d4.status(),
        d4.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );
    let st4 = d4.status();
    assert_eq!(st4.transport, "adb");
    assert_eq!(st4.address, "adb:SERIAL4");
    assert_eq!(*token4.lock().unwrap(), "TOKEN tokD\n");
    let logs4: Vec<String> = d4.logs().into_iter().map(|l| l.message).collect();
    assert!(
        logs4
            .iter()
            .any(|m| m == "USB preferred: switching to SERIAL4"),
        "{logs4:?}"
    );
    assert!(logs4.iter().any(|m| m == "streaming over ADB from SERIAL4"));
    d4.shutdown();
    let _ = server4.join();

    std::env::remove_var("FAKE_ADB_PORT");
    std::env::remove_var("FAKE_ADB_SERIAL");
    std::env::remove_var("FAKE_ADB_PIDOF");
    std::env::remove_var("FAKE_ADB_GRANT");
    std::env::remove_var("FAKE_ADB_LOG");
    std::env::remove_var("XDG_CONFIG_HOME");
    let _ = tmp;
    let _ = write_fake_adb;
}
