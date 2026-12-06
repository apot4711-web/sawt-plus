# Sawt+ 2.3.2 — sawt status is read-only

- `sawt status` is now read-only: when the daemon is not running it prints
  `state: stopped` and exits 1 instead of starting a daemon in the background.
  Pass `--start` to launch it explicitly; that flag also overrides
  `SAWT_NO_AUTOSTART`. Other commands keep the hybrid auto-start.

# Sawt+ 2.3.1 — New icon and brand refresh

- New app icon: the microphone stays centred, the faint inner disc is gone and
  a cyan plus sits at the upper left. One ink; readable down to ~22 px; inside
  the 72 dp visible area so squircle and circular launchers do not crop it.
- Android adaptive foreground, monochrome layer and all legacy/round PNGs are
  regenerated from one SVG source; no app logic changed.
- The local web page uses the same mark in its header and gains a favicon;
  the Linux desktop shortcuts ship regenerated hicolor icons.
- README: IBM Plex banners (Arabic + English, text converted to outlines) with
  subtle motion, and real light/dark screenshots of the phone and web page.
- No protocol, pairing or TLS changes; same signing certificate as 2.3.0.

# Sawt+ 2.3.0 — Web settings, desktop autostart, USB app launch

- Web UI: a **Settings** dialog (gear in the top bar) now holds the theme,
  language, “Start with the computer”, auto-connect, and the preferred
  transport. The duplicate language/theme buttons left the top bar.
- Linux desktop autostart: `sawt autostart on|off|status` writes or removes
  `~/.config/autostart/sawt-plus.desktop` (XDG), which runs
  `sawt web --no-open` when the desktop session starts. Off by default;
  `status` detects a moved or replaced binary.
- New **Launch the phone app** switch (USB only) in Settings, plus
  `sawt autolaunch on|off`: when off, the daemon does not open the app on a
  cable connection; the app/service must be started manually. Wi-Fi is
  unaffected.
- `/api/autostart` backs the web switch. No protocol or pairing changes.

# Sawt+ 2.2.0 — USB without a Wi-Fi pairing, auto-transport preference

- **USB/ADB works without a prior Wi-Fi pairing.** The phone accepts a
  connection from the ADB daemon (UID `shell`/`root`) and keeps the pairing
  token as a fallback for every other UID, so a cable-only phone needs only
  USB debugging authorization.
- New auto-connect preference: `sawt autotransport auto|usb|wifi`, or
  **Preferred connection** in the web device dialog. `usb` tries the cable
  first when the daemon starts and falls back to Wi-Fi when no cable is
  attached.
- README, the advanced guide and the fastlane description no longer ask for a
  Wi-Fi pairing before using USB.
- Updating both the app and the computer binary is required for the new
  cable-only path; the token path keeps older app builds working.

# Sawt+ 2.1.4 — Web stop control, device lists, and accessibility

- App: the window stays accessibility-idle while audio flows, so
  `uiautomator dump` returns in ~3 s instead of timing out (phase 4).
- Web UI: a red power button in the top bar stops the **daemon on the computer
  only**, behind a confirmation dialog. The page shows a final banner and no
  false “daemon offline” error; the phone keeps recording and `sawt shutdown`
  behaves as before.
- Web UI: the saved Wi‑Fi pairing stays under “Saved devices” while the same
  phone streams over USB/ADB (previously count `1`, empty list).
- Web UI: the USB/ADB row appears automatically on page load and when the page
  regains focus; pressing “Scan network” is no longer required.
- Web UI: “Saved devices” explains when its saved pairings are currently
  active, and the streaming device pulses around its rounded icon tile instead
  of carrying a small status dot.
- Web UI: the confirmation uses the localized brand — «إيقاف «صوت+» على هذا
  الحاسوب؟» and `Stop “Sawt+” on this computer?`.

# Sawt+ 2.1.3 — Wi‑Fi switch, battery, and UI polish

- The `Wi‑Fi | USB/ADB` toggle is replaced by an **Allow Wi‑Fi connection**
  switch on the home screen, with a confirmation before dropping an active
  stream. USB/ADB always works while the service runs.
- `WIFI_MODE_FULL_HIGH_PERF` is held only while a Wi‑Fi client streams, and
  saving the same settings no longer restarts the listener.
- Stop is durable across app restarts; ADB frames are queued per client; the
  TLS front end survives transient `accept()` errors; a client drop no longer
  leaves a permanent error.
- The daemon writes a rotated `daemon.log`; API bodies are capped at 1 MiB;
  FIFO writes never emit a partial frame (no byte-shifted samples).
- Windows builds are unblocked (the audio backend there is still unsupported).
- Web UI: full Arabic (brand «صوت+»), red errors, no list flicker, in-place
  row updates, name resolution for manual connect, monitor failure feedback.
- App: one-tap theme/language, correct address and pairing-code order in
  Arabic, full English tagline, consistent About text.

# Sawt+ 2.1.2 — Reliability fixes

- Stop Service no longer throws `NetworkOnMainThreadException`: TLS/WebSocket
  close and mDNS teardown now run on a transport worker.
- Stop then Start quickly no longer fails with `Address already in use`: the
  ADB abstract socket is released immediately, and a restarted service waits
  for the previous teardown before rebinding.
- The ADB fallback no longer opens `MainActivity` on every retry (the ~20 s
  relaunch loop). It starts the app only when the process is not running, and
  `MainActivity` is `singleTop`.
- Fixed `stats` arriving before `ready` for new Wi-Fi clients.
- Stale adb server auto-recovery, a USB/ADB discovery hint, and a Wi-Fi
  power-save warning.

# Sawt+ 2.1.0 — Security release

## ⚠️ BREAKING — update the app and the PC binary together

- **Wi-Fi is now TLS-only (`wss://`).** The phone serves a self-signed
  certificate; the PC pins its SHA-256 fingerprint (shown in Settings →
  Certificate fingerprint). Old PC binaries cannot connect to the new app,
  and vice versa.
- **ADB now requires a prior Wi-Fi pairing.** The phone's ADB socket demands
  `TOKEN <pairing-token>` before any audio flows. If you've only ever used
  USB, pair once over Wi-Fi first (`sawt pair HOST:PORT CODE`).
- **License changed MIT → GPLv3.** The project stays open forever: anyone
  distributing it (or modified versions) must keep the source open.

## Security fixes

- Any app on the phone could previously tap the mic through the
  unauthenticated ADB socket — now closed by the token handshake.
- Pairing tokens no longer travel in cleartext (TLS everywhere on Wi-Fi).
- Certificate pinning (TOFU) on every connect; a mismatched certificate
  aborts the connection before any secret is sent.
- mDNS spoofing can no longer steal the token: rediscovery verifies identity
  with a tokenless TLS handshake; legacy pairings must re-pair once to
  establish the pin.
- Pairing-code brute force: per-address exponential backoff (2s→60s),
  5-minute lockout after 8 rejections, honors the phone's `retry_after`.
- Mic capture now restarts with backoff after interruptions (e.g. phone
  calls) instead of dying silently; `startRecording()` failures are
  contained.
- New "Unpair all" in Settings: revokes every token and drops live Wi-Fi +
  ADB sessions immediately (PCs must re-pair; also run `sawt unpair` on the
  PC or re-pair).
- Hardened internals: WebSocket read limits sized to the negotiated frame
  (was 16 MB), status broadcasts throttled to 2/sec on the audio path.

## New feature

- **USB hotplug auto-connect:** with the daemon running, plugging in a
  previously-paired phone connects automatically — no command needed.
  Unplug to disconnect. Only ever paired devices; disable with
  `auto_connect = false`.
