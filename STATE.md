# Project State

> Restructured 2026-10-26 (user-approved): this file opens with a
> current-state snapshot, then recent session notes (sessions 33–21).
> Older history — sessions 20 and earlier, plus the early
> decision/done/verified lists — moved verbatim to STATE.archive.md.
> Nothing was deleted; the archive is the same history, only relocated.

## Current state (Sawt+ 2.3.2, 2026-12-06)

- Released: **2.3.2** (versionCode 13, versionName 2.3.2), 2026-12-06 —
  the `sawt status` change (read-only by default, `--start` to launch).
  No other code changes; same signing cert. APK `153e03b5…`, binary
  `f119c415…` (`sawt 2.3.2`):
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.3.2>.
- Previous: **2.3.1** (versionCode 12, versionName 2.3.1), 2026-12-06 —
  the branding release (new icon in the app, web + favicon, desktop
  shortcuts; IBM Plex README banners; real screenshots). No app logic,
  protocol or TLS changes; same signing cert, installs over 2.3.0. APK
  `1cfdb7ab…`, binary `1eb904fa…` (`sawt 2.3.1`):
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.3.1>.
- Previous release: **2.3.0** (versionCode 10, versionName 2.3.0), 2026-12-06:
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.3.0>.
  Same signing cert as 2.2.0 (debug key), so it installs over 2.2.0 with no
  re-pair. APK SHA-256 `b5df455e…d53380e8`, Linux binary
  `cbb72dff…ca69bf1d` (`sawt 2.3.0`). The release APK is installed on the
  phone (versionCode 10). At handoff no USB cable is attached (`adb devices`
  is empty), so the daemon is streaming over Wi-Fi.
- 2.3.0 adds: the web **Settings** dialog (theme, language, “Start with the
  computer”, auto-connect, preferred transport, and **Launch the phone app**
  over USB), the desktop XDG autostart (`sawt autostart on|off|status`,
  `~/.config/autostart/sawt-plus.desktop`, off by default), and the settings
  UI polish. Details in `docs/release-notes/v2.3.0.md`.
- Branding (2026-12-06, Session 65): `main` at `b7b15b1` carries the new
  mic+cyan-plus icon (app, web + favicon, desktop), IBM Plex SVG banners
  with SMIL motion, and real light/dark README screenshots. The published
  2.3.0 APK and binary still carry the old icon; the new mark ships with
  the next release. The repo stays `versionCode 10`; only the debug build
  installed on the phone is 12 (launcher cache bust).
- Machine settings (2026-12-06): desktop autostart **enabled** (the user
  turned it on and a real reboot started the daemon), `AutoConnect` on,
  `AutoTransport` `usb`, `LaunchApp` on. `bin/sawt` was rebuilt at 2.3.0 for
  the autostart/desktop shortcuts. **Wi‑Fi power save is ON again after the
  reboot** (the temporary `iw` change did not persist); the current Wi‑Fi
  stream shows high RTT.
- Previous release: **2.2.0** (versionCode 9), 2026-12-05 — USB/ADB without a
  prior Wi‑Fi pairing, the `auto_transport` preference and the USB takeover;
  details in `docs/release-notes/v2.2.0.md`.
- Older: **2.1.4** (versionCode 8), 2026-12-05 — the top-bar power button,
  device-list fixes and the accessibility-idle app fix.
- What it is: an Android phone becomes a microphone for a Linux PC over two
  equal transports — Wi‑Fi (TLS, cert pinning) and USB/ADB; neither is a
  fallback. Phone server port 8765;
  PC web UI on 127.0.0.1:8787. Protocol: WebSocket text control + binary
  `s16le` 48 kHz mono 20 ms frames; virtual mic via a PipeWire source.
- 2.1.2 fixed, over 2.1.1: Stop Service no longer crashes (TLS close off
  the main thread), quick Stop→Start works (ADB socket release + teardown
  wait), the ~20 s app-relaunch loop is gone (singleTop + AppRunning
  guard), ready is sent before stats for new Wi-Fi clients, stale-adb
  auto-restart and discovery warnings (USB debugging, PC Wi-Fi power save).
- Note 2026-10-26: the older "STATE.md stays local and is git-ignored"
  line under User preferences below is superseded — STATE.md is now
  maintained on GitHub at the user's direction. AGENTS.md is likewise
  present on GitHub since the 2026-10-26 phone-UI rule update.

## Resume here (read this first in a new session)
1. `source .toolchain/env.sh`, then `go build ./... && go test ./...`; the tree
   is green as of `main` after Session 65 (branding pushed).
2. `apk/sawt-plus-2.3.1.apk` and `bin/sawt-linux-amd64` are the 2.3.1
   release, tagged `v2.3.1` (`be0422b`) and published at
   <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.3.1>. `main` is
   three commits ahead of the tag: `d0478ad` (release docs), `5e3c4c1`
   (`sawt status` read-only + `--start`) and `7959fc5` (baseline docs).
   `bin/sawt` is a gitignored local build used by the desktop shortcuts and the
   autostart entry. The phone runs the 2.3.1 APK (versionCode 12).
3. Remaining work, in the order the user cares about:
   - **Wi‑Fi 10-minute baseline test** — still pending. Re-check
     `iw dev <if> get power_save` first (it read `on` at the last check, even
     after the user's fix; a NetworkManager change only applies on reconnect).
   - The `sawt status` change on `main` is not in the 2.3.1 artifacts; a 2.3.2
     release would ship it (no other pending code).
   - Security/battery items from the flaw review remain open (non-blocking).
   - Optional: revisit the ص brand-mark idea (`assets/logo-concepts`).
   - Windows audio backend and the darwin `x/net` link failure stay out of
     scope (Sessions 35/36).
4. Live-testing recipe that works: the in-app browser opens
   `http://127.0.0.1:8787/?token=…` (get it from `sawt web --no-open`) and
   `evaluate`/screenshots drive the page; for the phone use
   `adb exec-out screencap -p` plus the vision tool.
5. The user granted full phone control on 2026-12-03 (see Standing rules).

## Standing rules

- No commit, push, or release without the user's explicit approval.
- No release until a full end-to-end test passes (fresh pairing + audio +
  reconnect). Exception: 2.1.3 shipped 2026-12-03 without a fresh pairing at
  the user's request — the protocol, TLS certificate and tokens were
  unchanged; install-over-upgrade + Wi‑Fi streaming were verified instead.
- The user drives all phone UI interaction (taps, Stop/Start, pairing,
  settings). The agent never taps or automates the phone UI and verifies
  from the host only: `adb logcat`, `dumpsys`, daemon API, CLI.
  Exception: on 2026-11-22 the user explicitly granted ADB taps for the
  fix campaign (used once for Stop and once for Start, focus-checked first).
  Exception: on 2026-12-03 the user granted full phone control for the
  phase-3-ب test (switch, settings sheet, dialogs; results verified from the
  host).
- The daemon runs when the user starts it manually, or when the user explicitly
  enables the off-by-default desktop autostart (`sawt autostart on`). No
  autostart is enabled at install time.
- USB hotplug auto-connect works only for previously-paired phones.
- License GPLv3. Project status: experimental beta; the user is currently
  its only user.
- Read this file first at session start; update it after every milestone,
  failure, or blocker. Ask before downloads, installs, or changes outside
  the repository.

## Open items

- Fix campaign: batch A (reliability), B (audio) and C (platforms) are done
  and verified on the phone (Session 36). Still open from the flaw review:
  security/battery items, and the full e2e release test. No release until it
  passes.
- Wi-Fi audio gaps: separate issue (PC power save + packet loss). A
  10-minute baseline test was proposed; awaiting the user's call.
- Logo: **done (Session 65)**. The adopted mark is the existing mic with
  no inner disc plus a cyan plus at the upper left; it now drives the app
  icon, the web brand and favicon, the desktop icons and the README
  banners. The ص-based explorations and the icon diagnostics exist only
  as local drafts under `assets/logo-concepts/` (untracked, not part of
  the repo). The published 2.3.0 artifacts still carry the old icon; the
  new mark ships with the next release.
- FreeBSD: now **compiles** (`GOOS=freebsd go build ./cmd/sawt`), untested at
  runtime because there is no BSD host.
- Windows: the daemon now **compiles** for Windows (config lock, detach and
  pipe writes are split by build tag), but there is no Windows audio backend
  yet, so it cannot deliver sound. The user wants the exact same experience as
  Linux (browser web UI, same flow) and is researching Virtual Cables himself.
- README screenshots: real light/dark captures from the user's phone and
  browser are in `assets/media/` and used by both READMEs (Session 65).

## Recent sessions

## Session 66 (2026-12-06) — release 2.3.2 + repo tidy

### Done
- **2.3.2 released** (versionCode 13): `sawt status` is read-only and
  `--start` launches the daemon; no app/protocol changes. APK `153e03b5…`,
  binary `f119c415…`, CI run `47695971438`:
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.3.2>. The APK was
  installed on the phone (13 / 2.3.2, `0 FATAL`).
- Repo tidy: the design drafts under `assets/logo-concepts/` (704 KB of SVGs
  and preview PNGs) were removed from git and are now local only
  (`.gitignore`); the stale `/STATE.md` ignore line was replaced (STATE.md is
  published on purpose).
- Audit on GitHub: one branch (`main`), tags v2.0.0–v2.3.2, no tracked
  secrets (scan clean), no stray build output. The only large tracked files
  are the release APK and the static binary that the release workflow needs.

### Next
- Nothing scheduled; the project is in a released, clean state.

## Session 65 (2026-12-06) — phase ٨: logo, banners and README shots (done)

### Done
- Found that `assets/logo-concepts/` holds only `01`–`05` + `preview*`;
  concepts `06`–`11` and `preview2`–`5` are absent from disk and git
  (never committed). `11-sad-mic-v2.svg` must be rebuilt from the
  Session 28 description if it is ever needed.
- Checked the Arabic letter with Droid Arabic Kufi via `pango-view`
  (`/tmp/opencode/sad/kufi.png`): the isolated ص has the loop on the
  **right** and the descender sweeping left below the baseline. The
  GPT-written mark's orientation is therefore correct; mirroring it
  would produce a wrong letter.
- Image generation: tried four prompts (A–D) via `generate_image`; all
  failed because the OpenCode API image models bill from balance, and
  the balance is empty. No files were produced; the `round1/` folder is
  empty. The user's own GPT/Gemini quota also ran out.
- Hand-built SVG explorations in local drafts (`assets/logo-concepts/round3/`, not committed):
  `sheet.svg`, `sheet2.svg`, `sheet3.svg`, `sheet4.svg`, `options.svg`
  plus their PNG renders. `options.png` compares three directions at
  large size, 48/32 px and four colorways on navy/light.
- Working direction (single ink, no duotone): ص loop as a rounded
  square; descending bowl; mic capsule **inside** the loop with
  negative-space grille slits; plus detached at the upper left, aligned
  above the bowl; even optical gaps around the capsule.
- Follow-up per the user: a variant of the **current launcher mic**
  with the inner disc removed and a plus added at the upper left
  (`current-icon-v2.svg`, `current-icon-v3.svg`). The plus must stay
  inside the 72 dp visible circle or circle-mask launchers crop it;
  mic scaled 0.84 and shifted to (60,58) to balance. Three plus
  colours compared: off-white `#E6EDF7`, cyan `#22D3EE`, emerald
  `#34D399`; holds down to ~22 px. Verdict: cyan plus, but the mic must
  stay exactly where it was — no rescale, no shift (`current-icon-v4.svg`).
  With the mic centred, a corner plus falls outside the 72 dp visible
  circle, so a circular-mask launcher crops it; the alternative is a
  smaller plus (arm ~6) tucked at (35,35).

### Implemented (adopted)
- `assets/brand/logo.svg` (square) and `logo-round.svg` (circle) are the
  single source: navy `#0B1220` tile, rx 24/108, mic unchanged at
  `translate(27,27) scale(2.25)`, cyan plus centred at (34,34) at 90 %
  scale (arms 16.2×5.76) so it survives the launcher's 72 dp crop.
- Android: `ic_launcher_foreground.xml` (disc removed, plus added),
  `ic_launcher_monochrome.xml` (all white, plus included), and all legacy
  `mipmap-*/ic_launcher[_round].png` regenerated from the SVGs (8-bit).
- Web: `#i-logo` symbol in the sprite, `.brand-icon` renders the 44 px
  tile (no emerald container), `internal/web/dist/favicon.svg` added and
  linked in `<head>`. CSP unchanged.
- Desktop: `internal/desktop/icons/sawt-plus-{48,64,128,256,512}.png`
  regenerated from the same SVG.
- Verified: `go build ./... && go test ./...` green; `:app:assembleDebug
  --offline` BUILD SUCCESSFUL; APK `res/mipmap-xxxhdpi-v4/*` hashes equal
  the working-tree PNGs; the web brand renders correctly at 44 px
  (browser screenshot). `bin/sawt` rebuilt with the new embed; the
  running daemon (PID 82709) still holds the old page until restarted.

### README screenshots (2026-12-06)
- The user captured light/dark pairs on the phone (Arabic, English) and in
  the browser (Arabic, English). Each pair is merged into one image with a
  diagonal seam from the top-right to the bottom-left: light upper-left,
  dark lower-right. Built with ImageMagick (white triangle mask +
  `CopyOpacity`; the browser PNGs are RGBA, so the mask needs `-alpha off`
  before compositing).
- Phone images crop the 130 px status bar. **No redaction**: the user
  decided the private IP, the 9-minute pairing code and the device serial
  are not secrets. The Arabic pair shows a composite code (`522 087`)
  because the two shots came 20 minutes apart; the user accepted it.
- Saved `assets/media/hero.png` / `hero-en.png` (1080×2270) and
  `web-ui.png` / `web-ui-en.png` (1284×728); both READMEs now use them
  (hero width 360, web-ui 88%).
- `how-it-works` was dropped by the user (the diagram was drawn and
  rejected as unnecessary); its placeholder comment was removed from
  both READMEs.

### Committed
- `2673d75` feat(brand): the new icon across app, web and desktop;
  `b7b15b1` docs(brand): IBM Plex banners, real README screenshots and the
  PLAN/STATE updates. Both pushed to `main` and verified with `gh`
  (remote HEAD `b7b15b1`, banner md5 identical).
- A reviewer pass before committing caught: `versionCode 12` conflicting
  with the 2.3.0 docs (reverted to 10), stale PLAN/STATE claims, and
  references to untracked drafts (now marked local-only). The published
  2.3.0 artifacts intentionally still carry the old icon.

### Release 2.3.1 (2026-12-06)
- `app/build.gradle` 12 / 2.3.1 and `internal/version` 2.3.1; release APK
  built offline, zipaligned, signed with the debug keystore (cert
  `b3504a96…`), binary rebuilt static; `SHA256SUMS` regenerated.
- `be0422b` tagged `v2.3.1`, pushed; CI run `47692425258` succeeded and
  published <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.3.1>
  with `sawt-plus.apk` `1cfdb7ab…`, `sawt-linux-amd64` `1eb904fa…`,
  source zip and `SHA256SUMS` (digests match the local files).
- Release APK installed over the local debug build (same versionCode 12,
  same key): reports 2.3.1, `0 FATAL`, and it carries the new icon.
- Wi‑Fi power save: the system `conf.d` setting alone never applied
  because NetworkManager reads it at startup. Fixed persistently with
  `nmcli connection modify "أستغفر الله" 802-11-wireless.powersave 2`
  plus a reconnect; `iw` now reports `Power save: off`.

### `sawt status` decision (2026-12-06)
- The user chose the recommended option: read-only by default, explicit
  `--start`. `runStatus` no longer calls `ensureDaemon`; it checks the daemon
  itself, prints `state: stopped` (JSON `{"state":"stopped","daemon":false}`)
  and exits 1. `--start` calls `ensureDaemonForce(true)`, which ignores
  `SAWT_NO_AUTOSTART`. Other commands keep the hybrid auto-start.
- Help text and CHANGELOG (Unreleased) updated. Ships in the next release.

### Wi‑Fi 10-minute baseline (2026-12-06)
- Power save off (`nmcli ... powersave 2` on the connection), streamed over
  Wi‑Fi to `192.168.181.23:8765` for 10 minutes, sampling every 5 s.
- **Result:** 120/120 samples `streaming`; the frame counter advanced ~50/s
  throughout (no audio stall); no disconnect, no daemon log event during the
  window. Control RTT averaged **279 ms**, min 10 ms, spikes to 6.5 s
  (29 samples >200 ms, 13 >500 ms) but audio frames kept flowing.
- `dropped` counts unread PipeWire output (it tracks frames, ~99% with no
  consumer), not network loss.
- Restored the preferred transport to **usb** and switched the live stream
  back to the cable afterwards.
- Conclusion: the link is stable; the remaining jitter is 2.4 GHz congestion
  (channel 8). 5 GHz is the next lever if audio latency needs to improve.

### Next
- Next release can include the `sawt status` change. The ص brand-mark idea
  remains available.

### Launcher icon fix (final, 2026-12-06)
- Two separate defects found from device screenshots:
  1. The plus at (27,27) sat outside the launcher's central-72dp visible
     crop, so the corner mask cut it. Moved to (34,34) and scaled to 90%.
  2. The vertical bar was written with 180° SVG arcs (`A2.88,2.88 …`);
     Android's parser collapsed the degenerate chord and rendered only
     horizontal nubs. Both plus bars are now cubic Béziers, and
     the local draft `assets/logo-concepts/round3/plus-path-check.png` (untracked) shows the broken
     arc version next to the fixed one.
- `versionCode` 10 → 12 (versionName still 2.3.0) to invalidate the
  launcher icon cache; reinstall + `am force-stop com.android.launcher`
  refreshed it. Confirmed on the device: cyan plus fully visible, mic
  unchanged in the centre.
- Note: `app/build.gradle` now holds `versionCode 12`; the next release
  must use a higher code (and a real version bump).

### Applied on the device (2026-12-06)
- Debug APK installed over the 2.3.0 release (same key, now versionCode
  12); the daemon auto-connected over USB/ADB and is `streaming`,
  `0 FATAL`.
- Daemon restarted from the rebuilt `bin/sawt`; `GET /favicon.svg` returns
  200 `image/svg+xml`, the served page contains the `#i-logo` symbol, and
  the live page shows the new brand mark in Arabic/RTL with 0 console
  errors.
- `sawt desktop install` refreshed the installed hicolor icons (48–512);
  `desktop status` reports all `ok`.
- The launcher icon and the tab favicon were confirmed by the user.

### Note
- Wi-Fi power save: the user reports phase-٨ item 1 fixed, but
  `iw dev wlp0s29u1u3 get power_save` still reported `on` at check time
  (2.4 GHz, channel 1). Re-check after the next reconnect.

## Session 64 (2026-12-06) — release 2.3.0

### Done
- `app/build.gradle`: `versionCode 10`, `versionName '2.3.0'`;
  `internal/version.Version = "2.3.0"`. The app code is unchanged from 2.2.0.
- Built `apk/sawt-plus-2.3.0.apk` (offline `assembleRelease`, `zipalign -p 4`,
  debug-keystore signature) and `bin/sawt-linux-amd64`; same certificate
  `b3504a96…`.
- Removed the 2.2.0 APK; updated `SHA256SUMS`, `AGENTS.md`, CHANGELOG heading,
  and added `docs/release-notes/v2.3.0.md`.
- Committed `798f6a7` (feature) and `1bcd941` (release), tagged `v2.3.0`, and
  pushed. GitHub Actions run `47637545058` succeeded and published
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.3.0>.
- Installed the release APK over 2.2.0: versionCode 10 / 2.3.0, `0 FATAL`;
  streaming over USB/ADB.

### Verified
- `apksigner verify --print-certs` → same SHA-256 cert as 2.1.2–2.2.0.
- `aapt2 dump badging` → `versionCode 10`, `versionName 2.3.0`.
- `zipalign -c -p 4` clean; `sha256sum -c SHA256SUMS` passes.
- APK `b5df455e…d53380e8`, binary `cbb72dff…ca69bf1d`; downloaded release assets
  match the local files exactly.
- `go build ./...`, `go vet ./...`, `go test ./...`, `node --check` green.

### Next
- Phase ٨ (logo) and the Wi‑Fi 10-minute baseline test.

## Session 63 (2026-12-05/06) — phase 7: desktop autostart + web Settings

### Decisions
- Desktop only, XDG only, off by default. No systemd unit and no Niri/Hyprland
  handling in this phase.
- The web gets a gear → **Settings** dialog with theme, language, “Start with
  the computer”, auto-connect and preferred transport. The duplicate
  language/theme buttons leave the top bar; the device dialog keeps only
  device actions.

### Done
- New `internal/autostart`: `Status/Enable/Disable`, one XDG entry
  `~/.config/autostart/sawt-plus.desktop` running `<absolute sawt> web
  --no-open`, atomic write, removes only that file, detects a moved binary.
- `internal/desktop`: exported `QuoteExecArg`/`EscapeTryExec` for reuse.
- CLI `sawt autostart on|off|status` (works without a daemon).
- API `GET/PUT /api/autostart`.
- `Daemon.LaunchApp` (default `true`) gates `m.StartApp` in the ADB path; CLI
  `sawt autolaunch on|off`. USB/ADB only — Wi-Fi never launches the app.
- Web: gear button + settings dialog; language/theme selects, autostart
  switch, auto-connect switch, **Launch the phone app** switch (USB only) and
  preferred transport select; moved out of the device dialog; RTL/English
  labels; scroll reset on open.
- Settings polish: the redundant footer “Close” is gone (single X in a fixed
  header), the body is the only scroll area, the appearance row is a two-column
  grid, and the scrollbar is a thin themed thumb (WebKit + Firefox). At
  800×600 the dialog fits without scrolling; a 10 px gap separates the
  auto-connect row from the two-column connection grid below it.
- Theme consistency: the settings selects and the off switch were using the
  blue-gray surface tokens; they now use primary-tinted backgrounds, borders
  and thumbs in both light and dark themes, matching the site identity.
- Docs: README/README.en, `docs/advanced*` “Start with the computer”,
  CHANGELOG 2.3.0 unreleased, PLAN phase 7, AGENTS autostart rule, STATE.
- Version stays 2.2.0 until the 2.3.0 release.

### Verified
- `internal/autostart` tests: disabled by default, enable/disable, unrelated
  files untouched, moved-binary detection, Exec quoting.
- `sawt autostart on|off|status`: file written/removed at
  `/home/abo-da7m/.config/autostart/sawt-plus.desktop`;
  `desktop-file-validate` clean; `status` correct.
- Exec line run manually after stopping the daemon → daemon started and
  streamed over USB/ADB.
- Web (KDE, Arabic): settings opens from the gear; theme light↔dark, language
  ar↔en, autostart on→off writes/removes via the API, auto-connect and
  transport (auto→usb) persist; 0 console errors; screenshot checked.
- Settings polish: the dialog fits at 800×600 with no scrollbar, the single X
  and Escape close it, the footer Close is gone, and the autostart toggle still
  works after the restructure.
- Theme check: in light mode the settings selects and the off switch are now
  primary-tinted (not blue-gray), and the dark mode matches; screenshots taken
  in both.
- LaunchApp: with it **off**, `am force-stop` left the app/service stopped and
  the daemon logged “USB auto-launch is disabled in settings”; with it **on**,
  the app was launched, the service started, and streaming resumed. The web
  switch and `sawt autolaunch` both persist the value.
- `go build ./...`, `go vet ./...`, `go test ./...`, `node --check` green.
- Real reboot/login (2026-12-06): the XDG entry started the daemon; with the
  cable attached, the daemon auto-connected over USB and launched the app
  (implicit launch at the time), then streamed. This closes the autostart
  verification.

### Next
- Released in **2.3.0** (Session 64); phase ٨ remains.

## Session 62 (2026-12-05) — release 2.2.0

### Done
- `app/build.gradle`: `versionCode 9`, `versionName '2.2.0'`;
  `internal/version.Version = "2.2.0"`.
- Built `apk/sawt-plus-2.2.0.apk` (offline `assembleRelease`, excluding the
  three lintVital tasks, `zipalign -p 4`, signed with the debug keystore) and
  `bin/sawt-linux-amd64` (`CGO_ENABLED=0`, `-trimpath`, `-ldflags="-s -w"`).
  Same certificate `b3504a96…`.
- Removed the 2.1.4 APK; updated `SHA256SUMS`, `AGENTS.md`, and the CHANGELOG
  heading. `docs/release-notes/v2.2.0.md` is the release body.
- Committed `5a00b32` (feature) and `dd5b4fc` (release), tagged `v2.2.0`, and
  pushed. GitHub Actions run `47565157873` succeeded and published
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.2.0>.
- Installed the release APK over the debug build: versionCode 9 /
  versionName 2.2.0, `0 FATAL`; the daemon streamed over USB/ADB with
  `rtt 0 ms`.

### Verified
- `apksigner verify --print-certs` → same SHA-256 cert as 2.1.2/2.1.3/2.1.4.
- `aapt2 dump badging` → `versionCode 9`, `versionName 2.2.0`.
- `zipalign -c -p 4` clean; `sha256sum -c SHA256SUMS` passes.
- APK `332215d5…5ba0356`, binary `28114f3d…493368b`; downloaded release assets
  match the local files exactly.
- `go build ./...`, `go vet ./...`, `go test ./...`, `node --check` green.

### Next
- Phase ٧ (autostart scope), phase ٨ (logo), and the Wi‑Fi power-save fix.

## Session 61 (2026-12-05) — phase 5: USB without a Wi‑Fi pairing + auto-transport preference

### Decisions (user)
- Trust adbd UIDs **2000 (shell) and 0 (root)**; no in-app switch (the USB
  debugging authorization prompt is the gate).
- Drop any wireless-ADB-specific feature (it uses the same Wi‑Fi and is not
  faster).
- Version **2.2.0**.
- Transport preference: wait rather than switch mid-stream; take over when the
  stream is idle or failed.

### App (`AdbServer.java`)
- On `accept()`, read `LocalSocket.getPeerCredentials()`; a peer with UID 2000
  or 0 is accepted without a token. Any other UID must still present a valid
  `TOKEN`; if the credentials cannot be read, the token path is used.
- Logs the accepted/rejected UID. Protocol remains backward compatible: an old
  client still sends `TOKEN`, and the trusted path ignores it.

### Daemon / CLI
- `adbToken()` sends a token only when exactly one pairing exists; zero or
  several pairings send none and rely on the phone's UID trust.
- `streamADB()` logs the tokenless path; no more "pair over Wi-Fi first" error.
- New `Daemon.AutoTransport` (`auto|usb|wifi`, default `auto`):
  - `auto`: Wi‑Fi at daemon start, USB on cable appearance while idle (old
    behaviour).
  - `usb`: try the cable first at start, fall back to Wi‑Fi when none is
    attached; hotplug accepts any authorized cable, even with no pairing.
  - `wifi`: never auto-connect ADB.
- `sawt autotransport [auto|usb|wifi]` and a **Preferred connection** select
  in the web device dialog (`/api/config`, persisted in `config.toml`).
- USB takeover on idle/failed streams (does not interrupt an active stream).
  An explicit Disconnect is remembered until the cable is replugged or the user
  connects again.
- A bare `adb:` target (e.g. `sawt adb run` with no serial) now resolves the
  attached serial and model in `streamADB`, so the active status address matches
  the discovered row and the same phone no longer appears twice (active +
  available).

### Docs
- README (ar/en), `docs/advanced*`, fastlane full descriptions, CHANGELOG
  (2.2.0 unreleased). The old “pair over Wi‑Fi first” wording is gone from the
  source docs.

### Verified
- Debug APK (versionCode 9 / 2.2.0) installed over 2.1.4; `0 FATAL`.
- Tokenless path: moved `config.toml` aside (zero devices) → `sawt adb run`
  streamed over ADB; daemon log showed the UID-trust message; config restored.
- `sawt autotransport auto|usb|wifi` + daemon restart with both Wi‑Fi and cable
  available → `wifi`, `wifi`, `adb` respectively. Final preference: **usb**.
- `sawt disconnect` with the cable attached stayed `idle` for 7 s (no
  auto-reconnect); `sawt adb run` reconnected.
- Web select: options localized (`تلقائي`, `USB/ADB أولًا`, `Wi‑Fi فقط`),
  changes persist, 0 console errors.
- After the bare-`adb:` fix, scanning while the cable streams shows:
  Active `RMX3710 · adb:WKTK6XLZTCMZAI6P`, Available `0`, Saved `1`
  (the Wi‑Fi pairing). The phone is no longer listed twice.
- `go build ./...`, `go vet ./...`, `go test ./...`, `node --check` green.
- UID policy unit tests (shell/root trusted, -1/1000/10001/10234 rejected)
  compiled and ran with the cached JUnit jars. They are **not** in the Gradle
  build because offline dependency resolution failed; the device-level
  different-UID rejection test was not run (needs a second app).

### Next
- Released in **2.2.0** (Session 62), then phase ٧ (autostart scope).

## Session 60 (2026-12-05) — release 2.1.4

### Done
- `app/build.gradle`: `versionCode 8`, `versionName '2.1.4'`;
  `internal/version.Version = "2.1.4"`.
- `CHANGELOG.md`: `# Unreleased` became
  `# Sawt+ 2.1.4 — Web stop control, device lists, and accessibility`; new
  `docs/release-notes/v2.1.4.md` (English + Arabic).
- `AGENTS.md`: ready artifact is now `apk/sawt-plus-2.1.4.apk`.
- Built `apk/sawt-plus-2.1.4.apk`: `assembleRelease` (offline, excluding
  `lintVitalRelease`, `lintVitalAnalyzeRelease`, `lintVitalReportRelease`),
  `zipalign -p 4`, signed with `~/.android/debug.keystore`. Same certificate
  `b3504a96…`; SHA-256 `e1a8372b…f58d0208f`.
- Rebuilt `bin/sawt-linux-amd64` (`CGO_ENABLED=0`, `-trimpath`,
  `-ldflags="-s -w"`); it reports `sawt 2.1.4`; SHA-256
  `ddf24ec6…98ab5290`.
- Removed the old 2.1.3 APK from `apk/` and updated `SHA256SUMS`.
- Installed the release APK over the debug build: versionCode 8 /
  versionName 2.1.4, `0 FATAL`; the service streamed over USB/ADB
  (`rtt 15 ms`) after the install.
- Committed, tagged `v2.1.4` (`2f0aff7`), and pushed. GitHub Actions run
  `47558483916` succeeded and published
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.1.4> with
  `sawt-plus.apk`, `sawt-linux-amd64`, `sawt-plus-source.zip`, and
  `SHA256SUMS`.

### Verified
- `apksigner verify --print-certs` → same SHA-256 certificate as 2.1.2/2.1.3.
- `aapt2 dump badging` → `versionCode 8`, `versionName 2.1.4`, targetSdk 35.
- `zipalign -c -p 4` clean; `sha256sum` matches `SHA256SUMS`.
- Phone: versionCode 8, versionName 2.1.4; `adb logcat -b crash` has
  `0 FATAL`; daemon status `streaming` over `adb:` with `rtt 15 ms`.
- `go build ./...`, `go vet ./...`, `go test ./...` green before packaging.
- Downloaded the published assets and compared hashes: `sawt-plus.apk`
  `e1a8372b…f58d0208f` and `sawt-linux-amd64` `ddf24ec6…98ab5290`, exactly the
  local files. The release body is `docs/release-notes/v2.1.4.md`.

### Next
- Verify the GitHub Release assets and hashes after CI, then decide phase ٧
  (autostart scope), phase ٥ (USB without prior pairing), and phase ٨ (logo).

## Session 59 (2026-12-05) — the USB/ADB row now appears without pressing “Scan network”

### Symptom (user)
- With the phone streaming over Wi-Fi, the USB/ADB cable device was missing from
  the “Available devices” list.

### Cause
- The page only filled `ui.discovered` from the “Scan network” button or from
  an SSE `devices` event. A fresh load started empty, and the daemon pushes no
  ADB hotplug event, so the cable row stayed absent while Wi-Fi streamed.

### Fix (`internal/web/dist/index.html`)
- Added `quietDiscover(timeout)`: it calls `/api/devices` and updates the
  available list with no toast and no button state. It runs on page load, on
  `visibilitychange` when the page becomes visible, and on window `focus`,
  throttled to once per 4 s. `refreshAfterDisconnect()` now reuses it.
- The daemon's `Discover` leaves the state untouched while streaming, so the
  quiet scan does not disturb audio.

### Verified
- Fresh page load while Wi-Fi was streaming: “Available devices” showed
  `RMX3710 · adb:WKTK6XLZTCMZAI6P · USB/ADB` (count 1) within ~2 s, while the
  active Wi-Fi row stayed and the badge remained “streaming”; 0 console errors.
- `node --check` clean, `go build ./...` / `go test ./...` green.

### Committed
- The web change and the state/changelog docs were committed as `1ef9abd`
  (web) and `b8f575f` (docs), then this note was committed on top; all pushed
  to `origin/main`.

### Note
- “Saved devices” kept the total saved-pairing counter while the active saved
  row lived under “Active devices”, so it could show `1` with no row. To
  explain that instead of leaving a blank list, `renderDevices()` now shows
  `savedActiveHint` (Arabic: «الأجهزة المحفوظة متصلة الآن؛ تجدها في الأجهزة
  النشطة.» / English: “Saved devices are connected now; they are listed under
  Active devices.”) whenever saved pairings exist but all of them are active.
  The cable case still shows the saved Wi-Fi row normally, without the hint.

## Session 58 (2026-12-05) — fix: the saved Wi-Fi pairing vanished while USB/ADB was active

### Symptom (user)
- With the cable connected, “Saved devices” showed the count `1` but no row.

### Cause
- `sameDevice()` in `internal/web/dist/index.html` matched by device `id`
  alone. The saved Wi-Fi entry and the active ADB row are the same phone, so
  `groupDevices()` treated the saved pairing as the active device and skipped
  it, while the counter still used `ui.saved.length`.

### Fix
- `sameDevice()` now also compares the transport (default `wifi`) when matching
  by id; addresses still match on their own. A saved Wi-Fi pairing therefore
  stays under “Saved devices” while the same phone streams over USB/ADB, and
  still moves to “Active” while it streams over Wi-Fi.
- `openDeviceDialog()` stores `transport` in `ui.dialog`, so clicking the saved
  Wi-Fi row resolves the dialog to that saved entry, not to the active ADB row
  with the same id.

### Verified
- Browser simulation with ADB-active data: Active shows the `USB/ADB` row;
  Saved shows `Sawt+ · 192.168.181.23:8765 · محفوظ`, count `1`; the saved row's
  dialog resolves as `saved` (Wi-Fi address), not active.
- Wi-Fi-active data still moves the saved row to Active (Saved list empty, as
  designed); 0 console errors; `go build ./...` / `go test ./...` green.
- **Real cable test (host side, 2026-12-05):** `sawt adb run` → the page's
  Active list showed the `USB/ADB` row while Saved still showed
  `Sawt+ · 192.168.181.23:8765 · محفوظ` with count `1`; clicking that row
  resolved to the saved Wi-Fi entry (`kind: saved`, `transport: wifi`).
  `sawt connect Sawt+` returned to Wi-Fi and the saved row moved to Active
  again. 0 console errors.

### Note
- `/api/saved` still marks the Wi-Fi entry `active` by device id while ADB
  streams (`internal/daemon/daemon.go:SavedDevices`). The page no longer relies
  on that flag for grouping; aligning the API later is optional.

## Session 57 (2026-12-05) — phase 10: stop the daemon from the web (done, committed)

### Scope
- Daemon-only stop, as rescoped in Session 55. The phone service and the
  protocol are untouched; no app build and no lock-step release.

### Placement (user request during execution)
- First built as a full card at the bottom of the page; the user asked for the
  button in the **top bar corner** with a **modal popup** after pressing, so
  the card was removed and the final design is:
  - a red power `icon-btn` (`#shutdownBtn`) in `.app-actions`, after the theme
    button; localized `aria-label`/`title` (Arabic and English);
  - a dedicated `role="alertdialog"` scrim (`#shutdownDialog`) with cancel,
    close, scrim-click and Escape handling, focus on Cancel, and body scroll
    lock.
- The dialog text says explicitly that the phone keeps recording until the
  user stops it in the app or from its notification.
- Follow-up (user, same session): the Arabic dialog now says
  «إيقاف «صوت+» على هذا الحاسوب؟» with the Arabic brand inside guillemets,
  and English uses “Sawt+”.
- Follow-up 2 (user, same session): the small presence dot inside the active
  device tile is **removed**. Instead the rounded tile itself pulses:
  `.device[data-state="streaming"] .device-icon.active` runs `device-pulse`,
  a `--primary` halo growing from 2 px / 38 % to 7 px / 10 % around the 16 px
  radius. (The top bar was left as the original translucent glass; the user
  did not mean it.)

### Behaviour (`internal/web/dist/index.html`, served from `go:embed`)
- Confirm → `POST /api/shutdown` (the existing endpoint), double-press guarded
  by `ui.shuttingDown` + disabled buttons.
- After the 200 response: close the EventSource (`ui.events.close()`), stop
  polling and the uptime timer, stop monitor audio, set the badge to idle,
  hide/disable the power button, and show the existing top banner with
  «أُغلق الخادم، يمكنك إغلاق التبويب.» / "The daemon is closed. You can close
  this tab.".
- `EventSource.onerror`, `startPolling` and the initial status catch ignore
  failures once `ui.shuttingDown` is true, so an intentional stop shows no
  «الديمون غير متصل» banner and starts no polling.
- On a failed request the dialog closes, the button is re-enabled, and an
  error toast is shown.

### Docs
- `docs/advanced.md` / `docs/advanced.ar.md`: one paragraph under “Running and
  pairing” pointing to the top-bar power button and stating that only the
  computer daemon closes (`sawt shutdown` is equivalent).

### Verified (in-app Chromium, daemon built from this tree)
- Arabic and English: power button in the top bar, red colour, localized
  label/title; dialog title/text correct (`إيقاف «صوت+» على هذا الحاسوب؟` and
  `Stop “Sawt+” on this computer?`); **0 console errors** in both.
- No `.presence` node exists any more; the active tile runs `device-pulse` and
  its computed halo changes over time (≈2 px / 38 % → 7 px / 10 %), visible in
  both themes in element screenshots.
- Dialog focus lands on Cancel; Cancel, scrim/Escape and the close button
  close it; Cancel returns focus.
- Confirm: the `/api/shutdown` call returns, the dialog closes, the page shows
  the final banner, badge `idle`, no offline class, no polling, EventSource
  closed, and host checks show the daemon process gone and **8787 closed**.
- Restarting `bin/sawt web --no-open` reconnected the phone automatically
  (`streaming`, `rtt 11 ms`), so the phone service had kept running.
- `go build ./...`, `go vet ./...`, `go test ./...` green; `node --check` on
  both inline scripts clean.

### Next
- Pending decisions ٥ (USB without prior pairing) and ٧ (autostart scope), then
  phase ٨ (logo). Sessions 56/57 changes are committed (`b7ce2e9`, `1ef9abd`,
  `b8f575f`); next release is 2.1.4 with explicit approval.

## Session 56 (2026-12-05) — phase 4: accessibility-idle fix (done, live-verified)

### Root cause (confirmed in AOSP docs)
- `uiautomator dump` calls `UiAutomation.waitForIdle(1000, 10000)`: it needs
  **1000 ms without accessibility events** before it reads the tree, and it
  aborts with `could not get idle state` after 10 s.
- Every `TextView.setText` emits a content-changed accessibility event. While
  audio flows, `ServiceState.frames` changes every 20 ms and the 500 ms poller
  re-rendered the `source_info` line on every tick, so the window never went
  quiet for a full second.
- All other views were already guarded (`setTextIfChanged`,
  `setColorIfChanged`, guarded `setChecked`/`setValue`/`setEnabled`/
  `setVisibility`), so the counter line is the only periodic emitter.

### Change (`app/src/main/java/com/sawtplus/app/MainActivity.java`)
- Extracted `renderStats()`: renders `source_info` (source · frames · dropped)
  only when the text actually changed **and** at least 1500 ms passed since the
  last write (`STATS_INTERVAL_MS`).
- With the 500 ms poller this yields a ~1.5 s counter cadence, leaving a
  1500 ms quiet window (> the 1000 ms uiautomator needs, 500 ms margin).
  Status/address/code/clients/error still render on the 500 ms poll and
  immediately when their value changes.
- `POLL_INTERVAL_MS` constant added; `SystemClock` import.

### Verified
- `./gradlew :app:assembleDebug --offline` → BUILD SUCCESSFUL.
- `go build ./...`, `go vet ./...`, `go test ./...` green (no Go changes).
- **Live on the phone (2026-12-05, debug APK installed, daemon streaming):**
  - Before the fix, with the 2.1.3 build and a live stream:
    `adb shell uiautomator dump` → `ERROR: could not get idle state` after
    **12.6 s**, and `BufferQueueProducer` showed `fps=1.99` (a redraw every
    500 ms).
  - After the fix: the dump returns in **2.9 s**, and the redraw rate is
    `fps=0.66` (`dur≈1500 ms`) — exactly the throttled cadence.
  - Two dumps 5 s apart both parsed the app window and the counter advanced
    `frames: 2968` → `frames: 3346`, so the numbers stay visibly live.
  - `adb logcat -b crash | grep -c FATAL` = `0`; the service stayed up and the
    daemon logged no reconnect during the test.

### Next
- Phase ١٠ as rescoped (daemon-only stop button in the web UI).

## Session 55 (2026-12-05) — phase 10 rescoped: stop the PC daemon only

### Decision (user)
- The user rejected the Session 53 scope: stopping the phone service from the
  web page is not part of this idea. Phase ١٠ now means **shut down the daemon
  on the computer only**; the phone keeps recording until the user stops it in
  the app or from the notification.
- Still no remote-start button.

### Why this is simpler
- `POST /api/shutdown` already exists and works (`internal/api/server.go`,
  `sawt shutdown`). No new protocol message, no `stop_service`, no changes to
  `WifiServer`/`AdbServer`/`RecordService`, and therefore **no app+binary
  lock-step release**.
- The only real work is the page: button + confirmation, call the endpoint,
  show a final state, and suppress the `EventSource.onerror` banner/polling
  that would otherwise report "daemon offline" right after an intentional stop.
- Wording must say the phone is unaffected, so nobody thinks the mic stopped.

### Also checked
- The page has no `shutdown` call today (only `setTimeout` hits); the existing
  banner path is `connectEvents` in `internal/web/dist/index.html`.
- `user_stopped` is set only by the app's Stop button
  (`MainActivity.java:372`), which is why a remote stop would have needed the
  phone-side work that is now dropped.

### Files
- `PLAN.md` phase ١٠, §5 decision row and the bottom checklist.
- No code changed in this session.

### Next
- Phase ٤ (UI indicator / `uiautomator`), then phase ١٠ as rescoped.

## Session 54 (2026-12-03) — phase 3-د: the device list after Disconnect

### Fix
- `disconnectDevice()` now fires `refreshAfterDisconnect()` without blocking the
  dialog: it re-reads `/api/status`, reloads `/api/saved`, then runs a quiet
  `/api/devices?timeout=2s` and re-renders. The device therefore returns to
  "Available devices" on its own instead of staying hidden until "Search
  network" is pressed.
- Silent failures are ignored (the list simply keeps its previous content).

### Verified
- `node --check` on the page's inline scripts: clean.
- Rebuilt the daemon and confirmed the served page contains the new code
  (`curl -sL` on the tokenised URL, HTTP 200); `go build`/`go test` green.
- Not yet exercised with a real device: the phone was not reachable from the
  PC (USB unplugged, Wi-Fi port closed). The user will try Disconnect once the
  phone is connected.

### Follow-up (the user still saw the bug)
- The first fix re-rendered too early: `Status().Active` stays true for the
  3 s active window after the last frame, and `Disconnect()` did not clear
  `LastFrameAt`. The page therefore re-rendered the same "active" row, and a
  second click (now >3 s later) moved it.
- Fixed at both layers: `Daemon.Disconnect()` clears `LastFrameAt` before
  `setState(StateIdle)`, `renderStatus` includes `active` in its change key,
  and `refreshAfterDisconnect` polls up to 2 s until `active` is false before
  re-grouping. Added `TestDisconnectClearsActive`.

### Verified
- `TestDisconnectClearsActive` passes; `go test ./...` green; the served page
  contains the new logic; `node --check` clean.
- Still needs the live phone check.

### Live check (browser, 2026-12-03)
- Opened the page with the token, no console errors. Clicked the active
  device → Disconnect: the row moved out at once, Active shows 0, the phone
  appears under "Saved" (paired) and the ADB device under "Available".
- The earlier "needs a second click" behaviour is gone.

### Wi-Fi diagnosis (same session)
- After the rebuild the daemon connected, stalled for ~10 s and reconnected;
  the log shows repeated `i/o timeout` handshakes and `stream closed:
  i/o timeout`.
- The phone kept showing "1 connected" and its frame counter kept rising, so
  the app was sending; the PC side is where the link stalls.
- PC link: USB adapter `rtw88_8821au`, 2.4 GHz channel 10 (2457 MHz), signal
  drifting -52…-64 dBm, rx bitrate 26 Mbit/s, 154 tx failures, 448 rx drops,
  and **power save is ON** (the CLI warns about exactly this). A 5 GHz SSID
  (`Zain_H155-383_0880`, ch 36) is visible.
- Not caused by the 3-د changes (they only touch Disconnect, the status key and
  the page). Next step needs the user: disable power save (sudo) and/or move
  both devices to 5 GHz.

### Next
- Fix the Wi-Fi link (power save / 5 GHz), then phase ٤ (UI indicator).

## Session 53 (2026-12-03) — plan additions: web control of the phone service

### Request
- The user wants the web page to stop the phone service and shut it down
  completely, and believes an autostart switch already exists.

### Facts checked
- The web UI has **no** autostart switch and no shutdown control at all.
- The daemon already exposes `POST /api/shutdown`, but the embedded page never
  calls it.
- Nothing lets the computer stop `RecordService` on the phone; stopping is
  app-only today.

### Plan changes
- New **phase ١٠**: one confirmed "stop Sawt+ completely" button that first
  sends a new `stop_service` message to the phone (authenticated transport,
  runs the existing `ACTION_STOP` path), then shuts the daemon down, so the
  page itself closes. The user explicitly does **not** want a remote-start
  button. The daemon must suppress ADB auto-reconnect after an intentional
  stop. *(Superseded 2026-12-05: phase ١٠ is now the daemon only — see
  Session 55.)*
- **Phase ٧** now says explicitly that the web/CLI autostart switches are not
  implemented yet, and that autostart will default to **XDG autostart** so it
  works on distributions without systemd; a user systemd unit is optional.
- **Phase ٤** gained a real bug found while using the page: after
  "Disconnect" the device does not return to "Available devices" until the
  user presses "Search network". The fix is to refresh status/saved
  immediately and run a short silent discovery after a disconnect.

### Answers given
- No systemd is required for anything that exists today: the daemon is a
  plain process and audio depends on PipeWire/PulseAudio only.
- The web page has no autostart switch and never calls the existing
  `/api/shutdown`.

## Session 52 (2026-12-03) — phase 9: desktop shortcuts (implemented, installed)

### Design
- Two entries like Syncthing: **«صوت+ — تشغيل»** runs `sawt web --no-open`
  (starts the detached daemon, opens nothing) and **«صوت+ — الواجهة»** runs
  `sawt web` (starts it when needed and opens the browser).
- New package `internal/desktop` (install/remove/status) and the CLI command
  `sawt desktop install [--desktop] | remove | status`; help text updated.
- Icon PNGs are embedded with `go:embed`, so the downloaded single binary can
  install them; no sibling asset files are required.

### Robustness for future updates
- The entries store the absolute real path (`EvalSymlinks`), so they work when
  `sawt` is not in `PATH`. `desktop status` compares the installed bytes with
  what install would write and reports `outdated` after the binary moves;
  re-running install fixes it.
- `TryExec` makes launchers grey the entry out instead of failing silently if
  the binary is deleted.
- Writes are atomic (temp file + rename) and only touch `sawt-plus*` names.
  Remove is idempotent and deletes nothing else.
- Icons are installed at 48/64/128/256/512 px under hicolor, so DEs without SVG
  support still work; `--desktop` copies are 0755 and marked trusted with `gio`
  when available; desktop/icon caches are refreshed (`update-desktop-database`,
  `gtk-update-icon-cache`, `kbuildsycoca6/5` on KDE), all best-effort.
- Arabic and English names/comments; no autostart.
- `bin/sawt` is now the local build used by the shortcuts and is gitignored;
  `bin/sawt-linux-amd64` remains the released 2.1.3 artifact.

### Verified
- `go test ./internal/desktop/` covers quoting (spaces, `%`, `"`, `$`,
  Arabic), rendering, install/status/remove, the `--desktop` mode and the
  moved-binary case; `go build ./...`, `go vet ./...`, `go test ./...` green.
- Sandbox install in a temporary HOME: 4 shortcuts + 5 icons, modes correct,
  `desktop-file-validate` clean.
- Real install on this machine (user request): entries in
  `~/.local/share/applications` and `~/Desktop`, icons in
  `~/.local/share/icons/hicolor`, `sawt desktop status` all `ok`,
  `gtk-launch sawt-plus-start` returned 0.

### Note
- The daemon was in its ADB wait loop (phone unplugged): `adb wait-for-device`
  is killed every 2 min by design and `status` shows `error` meanwhile. Not
  related to this phase.

### Next
- Phase ٤ (UI indicator/uiautomator), then the pending decisions (٥, ٧) and
  phase ٨ for the final icon.

## Session 51 (2026-12-03) — phase 3-ج: Arabic README and terminology

### Done
- `README.md`: «ميكروفون» → «لاقط الصوت» in all 10 places except one
  deliberate definition on the first mention («لاقط صوت (ميكروفون)»), matching
  `about_body`. Footer and hero heading now use the app tagline
  «هاتفك، لاقط صوت لحاسوبك».
- `assets/banner-ar.svg`: `<title>`, `<desc>` and the visible line now read
  «Sawt+ — هاتفك لاقط صوت لحاسوبك» / «هاتفك لاقط صوت لحاسوبك»; README `alt`
  matches. The new line is shorter than the old one, so the 26 px text still
  fits the 1200 px banner.
- `docs/advanced.ar.md`: the five «ميكروفون» places now say «لاقط الصوت»
  (heading «اختيار لاقط الصوت», mute row, the background-service sentence).
- `fastlane/metadata/android/ar/`: full and short descriptions updated.
- `Wi-Fi` → `Wi‑Fi` (U+2011) in Arabic prose; code blocks, URLs and the ASCII
  protocol diagram were left untouched.
- ADB is no longer framed as secondary: the requirements table, the USB note
  and the FAQ now present the two transports as equal and explain the
  one-time pairing as the security gate for the ADB socket, not a hierarchy.
  The Wi-Fi-first pairing itself is unchanged (phase ٥ would remove it).

### Follow-up (same day, user request): brand and English parity
- The Arabic banner now shows «صوت+» only (66 px, RTL, baseline 136) instead of
  the Latin wordmark; the tagline moved to y=204 to keep clearance. `<title>`
  keeps both names («صوت+ (Sawt+) — …») so search and screen readers still
  find Sawt+. Rendered with ImageMagick and checked: no clipping or overlap.
- `assets/banner-en.svg`: title and visible line are now
  "Your phone, a microphone for your computer" (the `app_subtitle` wording);
  README.en `alt`, `<h3>` and footer match. Rendered and checked.
- English now frames ADB exactly like the Arabic: network table, USB note and
  the FAQ question/answer, `docs/advanced.md` pairing step, and the en-US
  fastlane requirements. The word "microphone" stays in English text (correct
  there); the protocol and the one-time pairing are unchanged.
- Legacy `assets/banner.svg` stays untouched (unused, kept for compatibility).

### Decisions
- README keeps its three `<!-- IMAGE SLOT -->` placeholders: the referenced
  `assets/media/*.png` were never added, and no fabricated screenshots are
  allowed. They get real Arabic-UI captures later (phase ٨).
- The ASCII diagram in README stays English (`Phone microphone`) because
  Arabic inside a `text` code block breaks its alignment.

### Verified
- `grep` finds no stray «ميكروفون» in the Arabic files (only the definition).
- `xml.dom.minidom` parses both banners; README anchors unchanged and
  `docs/advanced.ar.md#حاسوب-لينكس` still resolves.
- `git diff` touches only Arabic docs, the Arabic banner and fastlane Arabic;
  `README.en.md` and `docs/advanced.md` are untouched.

## Session 50 (2026-12-03) — plan gap: the desktop shortcut was never a phase

### Done
- While reviewing "what is left", found that the desktop shortcut and the
  daemon icon variant only existed as item 9 in the Session 38/40 notes; they
  were never carried into `PLAN.md` and did not block 2.1.3.
- Added **phase ٩** to `PLAN.md`: `contrib/sawt-plus.desktop`, one shared SVG
  icon, an explicit `sawt desktop install|remove`, no autostart, and an
  outside-repo write that needs approval at execution time.

### Next
- Phase ٣-ج (Arabic README/terminology), or phase ٩ if the user prefers it
  first.

## Session 49 (2026-12-03) — release 2.1.3 (app + binary + GitHub Release)

### Decision
- The user approved the full recommended release: bump to 2.1.3, build the
  release APK and the Linux binary, update `apk/`, `bin/`, `SHA256SUMS` and the
  notes, commit, tag `v2.1.3`, push, and publish with `gh`.
- The user noted that `gh` is authenticated on this machine (account
  `apot4711-web`), so GitHub releases can be created/checked directly instead
  of waiting on CI.

### Done
- `app/build.gradle`: `versionCode 7`, `versionName '2.1.3'`.
- `internal/version/version.go`: `Version = "2.1.3"` (the binary reports
  `sawt 2.1.3`).
- `CHANGELOG.md` + `docs/release-notes/v2.1.3.md` (English + Arabic sections):
  Wi‑Fi switch and confirmation, per-client high-perf lock, idempotent reload,
  durable Stop, ADB queue, log rotation, 1 MiB body cap, FIFO frame fix,
  Windows build unblock, web UI Arabic polish, one-tap theme/language.
- `AGENTS.md`: ready artifact is now `apk/sawt-plus-2.1.3.apk`.
- Built `apk/sawt-plus-2.1.3.apk`: `assembleRelease -x lintVital*` (offline),
  `zipalign -p 4`, signed with `~/.android/debug.keystore`. Signed by the same
  certificate as 2.1.2 (`b3504a96…aa9e78`), non-debuggable, `SHA-256
  f7257b1a…0d3b5c20`. The old 2.1.2 APK was removed from `apk/`.
- Rebuilt `bin/sawt-linux-amd64` with `CGO_ENABLED=0`, `-trimpath`,
  `-ldflags="-s -w"` (`SHA-256 854a4a0a…8debb039`); `SHA256SUMS` updated.
- Installed the release APK over the debug build on the phone (versionCode 7),
  launched it, saw 0 `FATAL`, and confirmed a Wi‑Fi stream with the 2.1.3 CLI.
- Pushed `main` (`d97e0ef`) and annotated tag `v2.1.3`. GitHub Actions run
  `47123519546` succeeded and created
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.1.3> with
  `sawt-plus.apk` (`eb2d9546…`), `sawt-linux-amd64` (`854a4a0a…`),
  `sawt-plus-source.zip`, and `SHA256SUMS`; the asset hashes match the local
  artifacts.

### Verified
- `go build ./...`, `go vet ./...`, `go test ./...` green before packaging.
- `:app:assembleRelease` BUILD SUCCESSFUL (53 s, lint tasks excluded because
  the offline cache lacks the lint artifacts).
- `apksigner verify --print-certs` → SHA-256
  `b3504a9678cd616de0bbdc28f8a3b1c2ff617914fb8b089b39ff617738aa9e78`.
- `aapt2 dump badging` → `versionCode='7'`, `versionName='2.1.3'`.
- `sawt connect Sawt+` after the install → `streaming` over Wi‑Fi.

### Review round (before tagging)
- `reviewer` checked the diff; three real issues were fixed and the APK rebuilt:
  - the confirm dialog used `ServiceState.clients`, which also counts ADB
    sinks, so it could claim a Wi‑Fi stream would drop when only USB/ADB was
    connected. Added `ServiceState.wifiClients` (set in
    `WifiServer.authenticate`/`cleanup`) and the dialog now checks it.
  - `releaseStreamingWifiLock` re-checks `clients` inside the same monitor as
    `acquireStreamingWifiLock`, closing a TOCTOU window that could drop the
    high-perf lock while a new client was authenticating.
  - stale snapshot lines in `PLAN.md` (2.1.2 artifact, head commit) and the
    "Wi‑Fi first, USB/ADB second" wording in `STATE.md` were corrected;
    `CHANGELOG.md` grammar fixed.
- Phone check of the fix: with only an ADB client streaming, turning the
  switch off **did not** show the dialog, closed 8765, and the ADB stream
  continued (`transport: adb`, 1 connected). Turning it back on reopened
  8765; `0 FATAL`. New APK `SHA-256 eb2d9546…0849bc7` installed over 2.1.3.

### Next
- Phase ٣-ج (Arabic README/terminology). Nothing else is pending from 2.1.3.

## Session 48 (2026-12-03) — phase 3-ب: Wi‑Fi switch on the home screen (implemented, not committed)

### Decision
- User reversed the 2026-12-02 plan: the control stays on the **home screen**
  (one tap) instead of the settings sheet, and asked for the idle battery cost
  to be addressed. Agreed: compact switch + smart Wi‑Fi lock.
- `PLAN.md` §3-ب rewritten accordingly (home screen, lock per active client).

### Done
- `activity_main.xml`: removed `transportGroup`/`transportWifi`/`transportAdb`;
  added the `wifiSwitch` row + helper under the address block.
- `MainActivity`: `wifiSwitch` listener (no-op when unchanged), confirm dialog
  only when `clients > 0`, `applyWifiPreference` / `confirmDisableWifi` /
  `syncWifiSwitch`; `updateUi` syncs the switch from the preference.
- `RecordService`: `ACTION_RELOAD` is now idempotent via
  `applyTransportPreference` + `appliedDeviceName`; device-name changes still
  restart Wi‑Fi (the name is captured inside `WifiServer`).
- `WifiServer`: `WIFI_MODE_FULL_HIGH_PERF` is acquired when the first client
  authenticates and released when the last leaves
  (`acquireStreamingWifiLock` / `releaseStreamingWifiLock`); `MulticastLock`
  stays for discovery, so an idle listener no longer keeps the radio hot.
- `strings.xml` ar/en: `settings_wifi_allow`, `settings_wifi_allow_hint`,
  `wifi_off_title`, `wifi_off_message`, `wifi_off_confirm`; removed the old
  `transport*` keys.
- `docs/advanced.md` + `docs/advanced.ar.md`: home-screen description updated.

### Verified
- `./gradlew :app:assembleDebug --offline` → BUILD SUCCESSFUL (6 s).
- `go build ./...`, `go vet ./...`, `go test ./...` green.

### Phone test (2026-12-03, user granted full control)
- Installed the debug APK (`adb install -r -d`, 6.7 MB), `0 FATAL`.
- **Arabic helper line fixed**: it starts with the Latin "USB/ADB", so
  `firstStrong` made the paragraph LTR and left-aligned. Added
  `android:textDirection="locale"` + `android:textAlignment="viewStart"` to
  that TextView; screenshot confirms it is right-aligned and reads
  «USB/ADB يعمل دائمًا ما دامت الخدمة تعمل». (ColorOS "Risks detected"
  appeared once; tapped Ignore, known non-Sawt+ dialog.)
- **Off during streaming**: the confirmation dialog appears with
  «سيُقطع اتصال Wi‑Fi الحالي؛ يبقى USB/ADB يعمل.». Cancel left the stream
  intact; confirm closed `8765` (host: connection refused) and the daemon
  logged `stream closed`. `sawt adb run` still streamed over the cable.
- **On again**: `8765` open, new code `328 807`, `sawt connect Sawt+` →
  `streaming` over Wi‑Fi.
- **Idempotent reload**: saving the same device name during streaming did not
  disconnect; the daemon stayed `streaming`, 1 connected.
- **Idle lock**: with no client, `dumpsys wifi` reported balanced
  acquired/released high-perf and low-latency counts and no active streaming
  lock; only the Multicaster (mDNS) remained.

### Caveat
- After a long idle period the first TLS handshake once timed out
  (`context deadline exceeded`) and the daemon's retry recovered. If this
  repeats in normal use, the fallback is to hold `WIFI_MODE_FULL` while the
  listener is on and upgrade to HIGH_PERF only while a client streams.

### Next
- Phase ٣-ج (README/Arabic terminology), then a final pass and the 2.1.3
  decision.

## Session 47 (2026-12-03) — plan addition: README Arabic terminology (٣-ج)

### Decision / plan
- User asked to add «تعريب README» (Arabic terminology) to the plan. Added as
  **phase ٣-ج** inside `PLAN.md` §3, after ٣-ب, with five tasks and five success
  criteria (no change to English docs or command names).
- Surveyed current state: «ميكروفون» appears 10× in `README.md`, 5× in
  `docs/advanced.ar.md`, 3× in `assets/banner-ar.svg`, and in
  `fastlane/metadata/android/ar/{short,full}_description.txt`. App strings
  (`values-ar/strings.xml`) already use «لاقط الصوت» with one deliberate
  «(ميكروفون)» in `about_body`.
- Updated the phase-3 status line and the bottom checklist in `PLAN.md`.

### Next
- ٣-ب still comes first, then ٣-ج. Nothing else changed; no code touched.

## Session 46 (2026-12-02/03) — phase 3-أ: web UI polish (done, not committed)

Scope: only ٣-أ (the user deferred ٣-ب). File: `internal/web/dist/index.html`
(+212/−54). The page is embedded with `go:embed`, so a daemon rebuild is
required to see it.

### Done
- Brand localized: `brand` key «صوت+» / `Sawt+` in the `h1`; `pageTitle` for
  `<title>`; `footer` («لوحة تحكم محلية»); Arabic `autoConnectHint` now says
  «صوت+». Tagline is «هاتفك لاقط صوت لحاسوبك» / "Your phone, a microphone for
  your computer".
- Active-row tag no longer repeats the header state ("streaming" pill). It now
  names the transport (Wi-Fi / USB/ADB) and its colour follows the real state:
  green streaming, amber connecting/pairing/discovering, red error.
- List flicker removed: `renderGroup`/`deviceRow` are keyed
  (`kind:id/address`) and update text in place; `row-in` now animates only a
  genuinely new row. Presence dot pulses slowly only while streaming
  (reduced-motion still disables it).
- Bidi: device names use `<bdi>` (+ CSS isolate) and the dialog title uses
  `dir="auto"`, so the name renders `Sawt+`, never `+Sawt`, in Arabic.
- Manual connect resolves a typed device name/ID against active, saved and
  discovered devices and sends its address; an unknown bare name shows a
  message instead of a DNS failure. Addresses/hostnames still pass through.
- Monitor: `ctx.resume()` is awaited in try/catch; failure shows
  «تعذّر تشغيل الاستماع» and opens no WebSocket; the context is closed in
  `onclose` too. Success state is set only after resume.
- Removed the long «الأجهزة المحفوظة متصلة الآن…» sentence: the saved group is
  simply empty while its counter shows the real number.
- Skipped PLAN item 9 (`id, kind, name, state`): no `t("…")` call site exists
  for them in the file.

### Verified (in-app Chromium, daemon rebuilt from this tree at /tmp/opencode)
- Arabic: `h1` «صوت+», tagline, footer, `<title>`; English: `Sawt+` and the
  English tagline. 0 console errors in both.
- Node identity of a row survives repeated `renderDevices()`/`renderStatus()`
  (no list rebuild), and `row-in` is removed after the entry animation.
- Tag colours measured: streaming `rgb(16,56,43)` / `rgb(52,211,153)`,
  connecting `rgb(59,42,10)` / `rgb(251,191,36)`,
  error `rgb(63,29,36)` / `rgb(254,205,211)`; tag text is the transport.
- Manual connect: "Sawt+" → saved address; "RMX3710" → `adb:…` address;
  unknown bare name → message, no connect call; `IP:PORT` unchanged.
- Monitor failure (stubbed AudioContext) → status + toast, `ui.monitor.ws`
  false.
- `go build ./...`, `go vet ./...`, `go test ./...`,
  `./gradlew :app:assembleDebug --offline` all green.

### State / next
- Committed and pushed to `origin/main`: `415e9d9` (web UI) and `68b6558`
  (STATE + PLAN). The tree was clean after the push.
- The running test daemon (`/tmp/opencode/sawt daemon`, PID changed) was
  restarted with the new build; the phone service is stopped, so it correctly
  shows `error` + reconnect backoff. No phone UI action was taken.
- Phase ٣-ب (Wi-Fi switch in settings) is untouched; docs changes belong to it.

## Session 45 (2026-12-02) — decisions after phase 2: transport switch, web UI list, auto-start request

### Done
- Phase 1/2 work committed and pushed: `e0258e5` (app UI fixes) and
  `9ead989` (STATE + PLAN), `e90f167..9ead989` on `origin/main`.
- User decisions recorded in `PLAN.md`:
  1. **Transport switch approved** (phase 3-ب): the binary `Wi‑Fi | USB/ADB`
     toggle leaves the main screen (Start/Stop, status chip and address stay)
     and becomes a switch **«السماح بالاتصال عبر Wi‑Fi»** in the settings
     sheet, with the helper line «USB/ADB يعمل دائمًا ما دامت الخدمة تعمل»
     and a confirmation dialog when switching off during a live Wi‑Fi
     stream. `ACTION_RELOAD` must stop restarting Wi‑Fi when the value did not
     change. Same `transport` pref, no migration.
  2. **Web UI wording** (phase 3-أ): the brand is localized — «صوت+» in Arabic,
     `Sawt+` in English — in the `h1`, footer, `<title>` and
     `autoConnectHint`; tagline «هاتفك لاقط صوت لحاسوبك» /
     "Your phone, a microphone for your computer"; state colour by state
     (red `error`, amber `connecting/pairing`); no list flicker; LTR isolate
     around the device name (it renders «+Sawt» in Arabic).
  3. **Branding/logo deferred** to a new phase 8 after 2.1.3 (the user will
     explain what is wrong with the current mark in a later session).
  4. **Auto-start request** added as phase 7 (after 2.1.3, opt-in, off by
     default): start on device boot, toggled by the user from the app, the
     web UI or the CLI. Scope (phone service vs PC daemon) still to be
     decided; it stays an explicit, documented exception to the "no
     autostart" rule.
- Verified facts behind the transport answer: `AdbServer` always runs while
  the service runs (`RecordService.java:185-186`); only the Wi‑Fi listener is
  gated by the preference (`:193-202`), so the cable works in both modes.

### Next
- Phase 3-أ (web UI) and 3-ب (transport switch); then 2.1.3 (phase 6) on the
  user's approval, then phases 7–8.
- Nothing is released; `apk/` and `bin/` are still the 2.1.2 artifacts.

## Session 44 (2026-12-02) — phase 2: full end-to-end release test (PASSED)

Environment: phone `192.168.155.23` (RMX3710, Wi-Fi, service started by the
user), PC `192.168.155.7`; daemon built from current `main`
(`go build -o /tmp/opencode/sawt ./cmd/sawt`, still reports `2.1.2`); web UI
driven in the in-app Chromium; user drove every phone UI action.

### Done (all green)
- **Discovery**: `sawt discover` → `Sawt+ 192.168.155.23:8765` (wifi) plus the
  `adb:WKTK6XLZTCMZAI6P` row; the usual PC power-save warning.
- **Stale address + rediscovery**: the saved device was `192.168.84.23:8765`.
  The daemon timed out there, ran the automatic lookup and logged
  `rediscovered Sawt+ at 192.168.155.23:8765` (22:18:58) — adopted with the
  pinned TLS cert and the existing token, **no re-pairing** — then
  `streaming from Sawt+` (22:19:06), `rtt 12–88 ms`.
- **Audio (Wi-Fi)**: `parecord --device=sawt-plus --raw` → 6.14 s, 78.7 %
  non-zero, peak 8591, rms 894 while the user spoke (previous silent capture:
  66.9 % non-zero, peak 96 — a quiet room).
- **USB/ADB**: `sawt adb run` switched the daemon to `transport: adb`,
  `rtt 17 ms`; 720896 bytes captured (7.51 s, 88.5 % non-zero) — real audio
  over the cable. `sawt connect Sawt+` returned to Wi-Fi cleanly.
- **Daemon restart**: `sawt shutdown` → `./sawt daemon` → `auto-connecting`
  and `streaming` at once, no manual step (saved address now correct).
- **Stop (user)**: `0` ServiceRecords, `0 FATAL`, no
  `NetworkOnMainThreadException`; daemon `error` + `connection refused` with
  the 1/2/4/8/16 s backoff — as designed, no app-relaunch loop.
- **Start (user)**: `streaming` at 22:22:57 (`rtt 46 ms`). Worst-case wait is
  the backoff cap (~16 s) if Start lands right after a retry.
- **Fresh pairing**: `sawt unpair` then `sawt pair 192.168.155.23:8765 620567`
  (code read from the phone screen) → `paired with Sawt+` in 3 s, new token
  saved in `config.toml`, same `cert_sha256`, `streaming` again; audio after
  pairing 97.1 % non-zero, peak 17482, rms 2053.
- **Web UI** (English + Arabic/RTL): live streaming pill, address, transport,
  `48 kHz · mono · 20 ms`, frames/dropped/rtt, log list, saved-devices hint;
  theme light↔dark changes the background (`rgb(248,250,252)` ↔
  `rgb(11,18,32)`); gain 1.5 → `/api/status gain 1.5` → reset to 1.0; mute
  on/off reflected in the API; "Scan network" does not disturb the stream;
  **0 console errors**.
- Screenshot of the phone confirms the session-43 fixes: two-line English
  tagline with the 12dp gap, code `620 567` LTR and right-aligned.

### Findings (phase 3, not fixed)
- Arabic web UI tagline is still «ميكروفون أندرويد لاسلكي» (should become
  «هاتفك لاقط صوت لحاسوبك», already listed in `PLAN.md`).
- **New**: in Arabic the brand flips to «+Sawt» in the active-device row (RTL
  bidi); it needs an LTR isolate like the Android app uses.
- Monitor/"استماع" was not clicked: it plays live audio through the speakers
  and its silent-failure path is the known phase-3 item.
- Cosmetic: `sawt connect`/`adb run` print the *previous* transport's traffic
  counters in their status snapshot.

### Next
- Phase 3 (web UI polish) and/or the 2.1.3 release decision; both need the
  user's explicit approval.
- Still uncommitted: `MainActivity.java`, `values/strings.xml`, `STATE.md`,
  untracked `PLAN.md`.

## Session 43 (2026-12-02) — phase 1 visual check: two English UI fixes

### Done
- Phase 1 (visual check on the phone) was run by the user: overall correct —
  Arabic address/code order, theme and language one-tap behaviour all pass.
  Two English-locale defects were reported:
  1. the toolbar tagline "Your phone, a microphone for your computer" is
     truncated (MaterialToolbar builds its subtitle as a single-line TextView
     with an end ellipsis, so only the drawer header showed it in full);
  2. `about_body` (English) started with a bare `Sawt+`, unlike the Arabic
     `«صوت+»`.
- `MainActivity.allowWrappedSubtitle()`: after inflation, find the toolbar's
  subtitle TextView (matched against `toolbar.getSubtitle()`) and allow two
  lines with an end ellipsis, so the English tagline fits; the shorter Arabic
  tagline is unchanged (one line).
- `values/strings.xml`: `about_body` now starts with `“Sawt+”`, matching the
  curly quotes already used for `“audiosource”`.
- Follow-up from the user's second look: the wrapped English tagline ended
  flush against the toolbar's bottom edge, because the subtitle TextView has
  no bottom padding. `allowWrappedSubtitle()` now also sets a 6dp bottom
  padding on that TextView (applies to both locales; the Arabic tagline gets
  the same small gap). The user found 6dp still tight, so it is now 12dp.
- `:app:assembleDebug --offline` → BUILD SUCCESSFUL (31 s, then 5 s).

### Blocked
- (Resolved) `adb install -r -d` failed the first two times: the phone went
  `offline` mid-install and stayed `offline` across `adb reconnect offline` and
  an `adb kill-server` restart (`lsusb` still listed `22d9:2769`). After the
  user unlocked the phone a single retry succeeded.

### Verified (user, on the phone, English locale)
- Header tagline shows in full on two lines with a 12dp gap below.
- About starts with `“Sawt+”`.
- Arabic address/code order, theme one-tap and language one-tap all pass.
- Installs: `22:09:19` (wrap + quotes), `22:15:28` (12dp gap); crash buffer
  `0 FATAL` after each. **Phase 1 is closed.**

### Next
- Phase 2: full end-to-end release test (fresh pairing + audio + Stop/Start +
  reconnect + `sawt adb run` + web UI round) — mandatory before 2.1.3.
- The three changed files (`MainActivity.java`, `values/strings.xml`,
  `STATE.md`) plus untracked `PLAN.md` are **uncommitted**; no commit without
  the user's approval.

## Session 42 (2026-12-02) — phase 0: sessions 37–41 committed and pushed

### Done
- The uncommitted tree that held sessions 37–41 (15 files, +510/−100) was
  split into two logical commits and pushed to `origin/main`:
  - `c7e9bc1` fix(app): theme/language in one tap, Arabic address intact —
    `MainActivity.java`, `AudioApp.java`, `TokenStore.java`,
    `values/strings.xml`, `values-ar/strings.xml`;
  - `7126c13` docs: USB/ADB as an equal transport everywhere — `README.md`,
    `README.en.md`, `docs/advanced.md`, `docs/advanced.ar.md`, both fastlane
    descriptions, `cmd/sawt/main.go`, `internal/adb/adb.go`, `AGENTS.md`;
  - `STATE.md` committed on its own.
- Verified before committing: `go build ./...`, `go vet ./...` and
  `go test ./...` all green; `app-debug.apk` (22:48:55) is newer than the last
  source edit (22:48:48), so the committed app code is exactly what was built
  and installed on the phone.

### Careful
- Nothing was released and no artifact was rebuilt: `apk/sawt-plus-2.1.2.apk`
  and `bin/sawt-linux-amd64` are still the 2026-10-24 files, so they contain
  neither the 2026-11-22 fixes nor any of sessions 37–41. GitHub `main` is
  therefore ahead of the latest release.
- The debug build signed `b3504a96…` is installed on the phone, the same
  certificate as the published APK, so a future release APK installs over it
  without uninstalling or re-pairing.

### Next
- Phase 1: the user checks the Arabic address/code rendering and the
  theme/language behaviour on the phone (the build is already installed).
- Phase 2: full end-to-end release test (fresh pairing + audio + Stop/Start +
  reconnect), then the 2.1.3 decision.

### Blocked
- None.

## Session 41 (2026-11-22) — fix-first (bidi regression) + phase 5: USB parity outside the app

### Done (fix-first: the Session 40 regression)
- `activity_main.xml`: removed `android:textDirection="ltr"` from **both**
  `addressView` and `codeView`. Those views also render Arabic sentences
  (`address_adb`, `address_unavailable`), which LTR direction had reordered and
  left-aligned.
- `MainActivity.updateUi`: the address is now wrapped in a Unicode LTR isolate
  (`U+2066` … `U+2069`) exactly like the pairing code, so `IP:PORT` stays intact
  inside the Arabic sentence while the paragraph keeps its RTL order and start
  alignment. Copying is unaffected: `copyAddress()` builds the raw string from
  `ServiceState`, not from the view text.
- Build + install: `assembleDebug --offline` BUILD SUCCESSFUL (4 s),
  `adb install -r -d` Success, no FATAL/ANR in logcat. **Not yet visually
  verified** — no phone taps were made; the user tests the Arabic rendering.

### Done (phase 5: USB presented as an equal transport, outside the app)
- `cmd/sawt/main.go`: help says `adb <cmd>  USB/ADB: …` (was "ADB fallback")
  and `ANDROID_SERIAL … ADB serial for the USB/ADB transport`. Verified by
  running `sawt help`.
- `docs/advanced.md`: the wired section was rewritten — it had an **Arabic**
  heading and Arabic bullets inside the English file. Now "Wired mode:
  USB/ADB" states Wi-Fi and USB/ADB are equal, with the four honest steps.
- `docs/advanced.ar.md`: «## بديل USB/ADB» → «## الوضع السلكي: USB/ADB», same
  equal-transport wording, and the `adb` row in the command table.
- `fastlane/…/full_description.txt` (both locales): intro no longer says
  "wireless" only, the feature bullets say "two equal connections" / «اتصالان
  متكافئان», and the requirement line is split per transport.
- `README.md` / `README.en.md`: added a USB/ADB transport badge next to Wi-Fi,
  extended the intro to "Wi-Fi or a USB cable", added a troubleshooting row for
  "phone does not show up over USB" and an FAQ entry "Can I use the cable
  instead of Wi-Fi?".
- `AGENTS.md`: the transport rule is now "Two equal transports, neither is a
  fallback: Wi-Fi (`wss://`, certificate pinning) and USB/ADB", which also
  corrects the stale `ws://`.
- `internal/adb/adb.go`: package comment no longer calls ADB a fallback path.

### Careful (kept truthful)
- USB-first pairing does **not** exist yet: `AdbServer` still demands
  `TOKEN <pairing-token>`, which only a Wi-Fi pairing issues. So the docs say
  "pair once over Wi-Fi first" and the advanced guide marks pairing straight
  over USB as a later change. Phase 8 relaxes this; **the four pairing phrases
  must be revisited then.**

### Verified
- `go build ./...`, `go vet ./...`, `go test ./...` all green; `sawt help`
  shows the new wording. No leftover "fallback/بديل" wording in any parity
  target (the remaining hits are alternative install steps and the mute
  toggle). `docs/release-notes/` untouched, as the user required.

### Next
6. ~~Test scripts~~ — cancelled.
7. Verification pass: the user checks the Arabic address/code rendering on the
   phone (build is already installed).
8. USB/ADB pairing without a prior Wi-Fi pairing (trust adb UID 2000/0, keep
   the token path as fallback) — then update the pairing wording again.
9. About sheet (license + open source + credits), desktop shortcut and a
   daemon icon variant.

## Session 40 (2026-11-22) — phase 4: Arabic copy + USB parity in the app

### Done (app strings, both locales)
- `app_subtitle`: «هاتفك لاقط صوت لحاسوبك» / "Your phone, a microphone for your
  computer" (was «ميكروفون أندرويد لاسلكي»).
- «ميكروفون» replaced with «لاقط الصوت» in `mute_title`,
  `battery_card_body`, `hint`, `permission_microphone_required` and
  `channel_description`; kept once in `about_body` as «(ميكروفون)» so the
  common word is still searchable.
- `about_body` rewritten: «صوت+» between «», states "free and open source,
  GPLv3", credits `gdzx` (audiosource) and Romain Vimont (scrcpy/sndcpy),
  Wi‑Fi and USB as two equal connections.
- `how_to_connect_body` is now two equal numbered methods (أ: Wi‑Fi / ب: USB)
  instead of a Wi‑Fi flow with a USB footnote.
- Smaller fixes: «الإطارات/المفقودة» → «إطارات/مسقطة», `Wi-Fi` → `Wi‑Fi` in
  the fingerprint text, removed a stray «يبقي» typo.
- Build + install: BUILD SUCCESSFUL (4 s), `adb install -r -d` Success.
- Screenshot check (read-only, app opened with `am start`): dark theme, Arabic
  text, no clipping; the pairing code showed «—» because reinstalling stopped
  the service, so the LTR code order still needs the user's eyes.

### Careful
- `how_to_connect_body` now shows the USB method **without** the "pair over
  Wi‑Fi first" prerequisite. That becomes true in phase 8; until then a
  first-time USB connect still needs one Wi‑Fi pairing.
- **Regression to fix first (reported by the user):** `addressView` got
  `android:textDirection="ltr"` in phase 3, but that view also renders Arabic
  sentences (`address_adb` «النقل عبر USB/ADB», `address_unavailable`). With
  LTR direction those sentences are reordered (e.g. «USB/ADB عبر النقل») and
  are aligned to the left, which looks wrong in Arabic. Same applies to
  `codeView` alignment. Planned fix: drop both `textDirection` attributes and
  rely only on the Unicode LTR isolates around the numeric values, so the
  order is right *and* the alignment stays RTL/start.

### Next
5. USB parity outside the app: `README.md`/`README.en.md` steps, `docs/advanced*`,
   fastlane descriptions, CLI help in `cmd/sawt/main.go`, `AGENTS.md`.

### Fix-first (before phase 5)
- Remove `android:textDirection="ltr"` from `addressView` and `codeView` in
  `activity_main.xml`; wrap the address (`IP:PORT`) in `U+2066 … U+2069` in
  `MainActivity.updateUi` exactly like the pairing code. Verify in Arabic:
  the address line reads right-to-left as a sentence, the IP is intact, and
  the code shows `123 456` right-aligned.

## Session 39 (2026-11-22) — phase 3: pairing code renders left-to-right

### Done
- `activity_main.xml`: `android:textDirection="ltr"` on `codeView` and
  `addressView`.
- `MainActivity.updateUi`: the 6-digit code is wrapped in a Unicode LTR
  isolate (`U+2066 … U+2069`), so the Arabic paragraph no longer reorders the
  two number runs (`456 123` → `123 456`). Copying is unchanged: it still puts
  the raw 6 digits (`ServiceState.pairingCode`) on the clipboard, as the user
  chose.
- Build + install: `assembleDebug` BUILD SUCCESSFUL (6 s), `adb install -r -d`
  Success, no FATAL in logcat.

### Not changed (known, accepted)
- A picker dialog takes a fraction of a second to appear (Material dialog
  inflation + window animation). Diagnosed, left alone: the only faster route
  is moving language/theme into the sheet itself, which is a separate change.

### Next
4. Arabic copy: subtitle «هاتفك لاقط صوت لحاسوبك», «لاقط صوت» instead of
   «ميكروفون», full `values-ar` review.

## Session 38 (2026-11-22) — phase 1+2: theme applies and the sheet stays

### Done
- **Theme change is deterministic.** `MainActivity.showThemeDialog` now calls
  `applyThemeSelection(theme)`: it persists the value, sets the delegate night
  mode, and posts a single fallback `recreateIfThemeStale()` after 400 ms.
  That check compares the live `uiMode` against the **stored theme** (and the
  real system night mode for "system"), never against
  `AppCompatDelegate.getDefaultNightMode()` — that field was why
  system → dark needed a second tap. A destroyed instance bails out, so the
  activity is never recreated twice.
- **Default theme is dark.** `TokenStore.theme()` returns `THEME_DARK` when no
  value is stored (fresh installs only; an explicit light/system choice is
  kept). Legacy `mono` now maps to dark.
- Build: `source .toolchain/env.sh && ./gradlew :app:assembleDebug --offline`
  → BUILD SUCCESSFUL (27 s). No Go changes.

### Root cause of "System does not apply" (found live)
`adb shell cmd uimode night` → **Night mode: yes**, and the stored theme was
`system`. Choosing "System" on a dark device is *identical* to "Dark", so the
screen correctly did not change. Worse, after phase 2 the sheet stays open, so
the old label was never refreshed and the tap looked completely ignored. The
fix is therefore the label refresh below, not night-mode logic.

### Done (same session, phase 2 + theme model)
- **Settings sheet no longer disappears** when a picker opens: the row handlers
  show the dialog *on top* of the sheet instead of dismissing it first. Only
  the battery row still closes the sheet, because it leaves the app.
- **The sheet row refreshes in place** (`themeValueView`): `applyThemeSelection`
  writes the new label immediately, so system ↔ dark is visible even when the
  appearance is identical.
- **Recreate only when something is redrawn**: `applyThemeSelection` recreates
  only if the light/dark mode changes or the palette changes (dynamic colors),
  with a 300 ms unconditional fallback (`recreateForTheme`) for devices where
  the delegate does nothing. Selecting the current theme is a no-op.
- **Fourth theme option `dynamic` ("ألوان الجهاز" / "Device colors")**: follows
  the device night mode and applies Material You; offered only when
  `DynamicColors.isDynamicColorAvailable()`. `THEME_SYSTEM` now means
  "follow device light/dark with the Sawt+ palette". Dynamic colors are applied
  in `MainActivity.onCreate` for this theme only.
- The "(dark)/(light)" suffix labels were rejected by the user and removed.
  (Kept in git history only.)
- Rebuilt and installed over the debug build (`adb install -r -d`, Success);
  logcat has no FATAL.

### Next (approved plan, in order)
3. `codeView` + `addressView`: `textDirection=ltr` so `123 456` / `IP:PORT`
   are not bidi-reversed in Arabic.
4. Arabic copy: subtitle «هاتفك لاقط صوت لحاسوبك», «لاقط صوت» instead of
   «ميكروفون», and a full `values-ar` review.
5. USB and Wi-Fi described as two equal transports (app strings, README,
   `docs/advanced*`, fastlane, CLI help, `AGENTS.md`).
6. ~~Test scripts~~ — cancelled by the user (they drive UI tests).
7. Verification pass (build + phone check when the user says so).
8. USB/ADB without any pairing: trust the peer when adb's UID is 2000/0 and
   keep the token path as fallback.
9. About sheet (license + open source + credits), desktop shortcut and a
   daemon icon variant.

### Notes
- The user reversed two earlier calls: test-script automation is cancelled,
  and the published v2.1.2 GitHub release notes stay untouched.
- Security model decision: the "pair over Wi-Fi first" rule for USB is the
  thing to remove (phase 8); a stranger's PC was never a real threat model —
  the only real risk is another app on the same phone reaching the abstract
  socket, which the UID gate covers.

## Session 37 (2026-11-22) — full live test on the phone + web UI; settings fix

The user opened the phone and granted full control ("تختبر وتتحكم"), and reported
that changing the theme or language in the app did not take effect immediately
("لازم أرجع مره ثانية وأسوي نفس الشيء"). Everything below was driven from the
host with `adb` and a real browser.

### Fixed
- **Settings sheet vanished after a language/theme change.** Selecting a new
  theme or language recreated the activity, which closed the sheet, so there
  was no visible confirmation and the user had to reopen Settings to see the
  change. `MainActivity` now sets `reopenSettingsAfterChange` before the
  change and re-shows the sheet from `onCreate`, with the new value.
- **Non-deterministic apply.** Added `recreateIfLocaleStale` /
  `recreateIfThemeStale`: 150 ms after the change, if the configuration
  locale/uiMode still does not match the stored setting, the activity is
  recreated explicitly. This makes one tap sufficient on any device.
- Verified live: Arabic→English, Dark→Light and back each applied in one tap
  and the sheet came back showing "English" / "Dark".

### Tested (all passing unless noted)
- **Transports**: app chips Wi-Fi→USB/ADB→Wi-Fi in quick succession with the
  service staying up and the Wi-Fi listener returning on 8765; `sawt adb run`
  streams over USB; `POST /api/connect {"target":"adb:SERIAL"}` streams over
  ADB; switching back to Wi-Fi reconnects (`sawt connect Sawt+`), rtt 13–90 ms.
  With the cable plugged in, Wi-Fi streaming keeps working at the same time.
- **Reconnect**: service stop → daemon `reconnecting` with the new helpful
  WARN → start → `streaming` again, no manual step.
- **Web UI (Firefox, driven through WebDriver BiDi)**: language toggle
  (en↔ar + rtl), theme toggle (dark↔light with real background change), mute,
  gain slider (1.6 → API gain 1.6 → reset), scan network (finds the ADB
  device plus the active Sawt+), disconnect/connect, manual connect, log list
  (250 lines), saved-devices hint. No console errors; no layout overflow.
- **App**: no FATAL/ANR across the whole session; durable Stop still correct.

### Found, not fixed (need a decision)
- **Manual connect ignores device names.** Typing the name shown by the scan
  (`RMX3710`) tries DNS: `dial tcp: lookup RMX3710: no such host`. The field
  is documented as `IP:PORT` and `adb:<serial>` works, so this is a wording /
  prefill gap: the scan row could fill the field, or `StartStream` could
  resolve discovered names like the CLI does.
- **Monitor ("Listen") fails silently** when the AudioContext cannot start:
  `toggleMonitor` awaits `ctx.resume()` and sets `ui.monitor` only afterwards,
  so a failure leaves the button unchanged with no message. Could not verify
  playback itself (headless browser has no audio device).
- **ColorOS shows a "Risks detected" dialog** after installing the debug-signed
  APK; it swallows taps until dismissed. Not a Sawt+ bug, but it explains
  flaky-looking taps during testing and will confuse the user.
- **Accessibility/testing**: the 500 ms poller keeps the main window from ever
  reaching idle, so `uiautomator dump` fails there, and with stacked dialogs it
  returns a *stale* window (which made early tap coordinates wrong). Nothing
  user-facing, but it blocks UI automation; fix by only invalidating changed
  views and/or slowing the poller.
- Two "streaming" pills (header + active row) and a long sentence in the empty
  Saved devices box: redundant but harmless.

### Notes
- The phone now runs the debug build (installed over 2.1.2 with `-d`), language
  Arabic, theme dark, transport Wi-Fi, service running, PC gain 1.0.
- High `dropped` counters in the daemon are expected while nothing consumes
  the virtual source (no app is reading `sawt-plus`).

## Session 36 (2026-11-22) — fix campaign batch A/B/C + one live crash found

The user granted phone taps via ADB for this session (supersedes the "agent
never taps" rule for the fix campaign only) and asked to fix the repair
packages one at a time, verify each, and fix simple cross-platform gaps
without breaking the Linux path. All changes stay uncommitted.

### Batch A — reliability
- **Real daemon log file**: `Daemon.Log()` now mirrors every line to an
  `io.Writer` (`SetLogOutput`, `writeLogLine`) and `cmd/sawt/main.go`
  (`runDaemon`) opens `~/.config/sawt-plus/daemon.log` with a 4 MB rotation
  to `daemon.log.1`, so the banner/help promise is finally true.
  Tests: `internal/daemon/log_test.go`.
- **Rediscovery diagnostics**: one WARN when the saved address is unreachable
  *and* the lookup found nothing, INFO for lookup failures / no match, and a
  throttled "retrying" line, so a stale IP is no longer silent.
- **`TlsFrontend.acceptLoop`**: a transient `accept()` IOException no longer
  kills the listener for good (backoff `min(1s, 50ms·n)`, log 1st/50th).
- **`WifiServer.onError`**: routine client drops no longer set
  `ServiceState.error`, so the UI stops showing a permanent red banner.
- **Durable Stop**: `user_stopped` is persisted (`TokenStore.KEY_USER_STOPPED`)
  and restored on create, so reopening the app no longer restarts the mic.
- **`AdbServer`**: capture no longer writes on the audio thread; each client
  gets a 48-slot queue and its own writer thread (drop-oldest), so a stalled
  USB client cannot stall capture.
- **`AudioCapture.stop()`**: released the monitor before `stop()`/`join()`.
- **API hardening**: `decodeBody` caps bodies at 1 MiB; `UpdateConfig` keeps
  the current audio settings when a partial PUT omits the `[audio]` section
  (it used to zero gain/mute). Tests in `internal/api/server_test.go` and
  `internal/daemon/daemon_test.go`.
- **Web UI**: "Saved devices: 0 — no saved devices yet" was wrong while the
  only saved device was streaming (it moves to Active). Now shows
  `savedConnected` ("...listed under Active devices above").

### Batch B — audio
- **Pipe writer**: `writeFrame` retries a full pipe for up to 150 ms and
  always finishes a partial frame, so frames are no longer truncated to odd
  byte counts (which byte-shifted `s16le`).
- Verified live: 6 s of `parecord` from `sawt-plus` → 196608 samples, 94 %
  non-zero, peak 258, rms 35; dropped counter grew by **3** during playback
  (vs ~2500 in the same time with no consumer).

### Batch C — platforms
- Config lock split: `internal/config/lock_unix.go` (flock) +
  `lock_windows.go` (`LockFileEx`).
- Detach split: `cmd/sawt/detach_unix.go` (`Setsid`) +
  `detach_windows.go` (`DETACHED_PROCESS`, no window).
- Pipe size split: `internal/audio/pipesize_linux.go` (`F_SETPIPE_SZ`) +
  `pipesize_other.go` (no-op); `pipe.go` is `!windows` and `pipe_windows.go`
  returns `ErrUnsupportedPlatform`.
- `GOOS=windows`, `GOOS=freebsd`, `GOOS=linux GOARCH=arm64` all build.
  **darwin still fails at link** inside `golang.org/x/net/internal/socket`
  (`invalid reference to syscall.recvmsg`) — an upstream cross-link limit,
  not project code; needs a darwin host to confirm.
- Windows has no audio backend yet (FIFO/pactl path is Unix-only); the
  VB-Cable `audio` implementation is still open.

### Crash found by live testing (fixed)
After a cold start the phone logged
`FATAL EXCEPTION: sawt-tls-client → IllegalArgumentException: port out of
range:-1` at `TlsFrontend.handle` (:207), once per client: every connection
died and the daemon saw a dropped socket.
Root cause: `WifiServer.awaitInternalPort()` returned `getPort()` as soon as
the value was `!= 0`, and Java-WebSocket reports **-1** before binding, so the
TLS front end was built with `targetPort = -1`. Fixed in three places:
`awaitInternalPort` waits for `port > 0` (5 s), `startServer` treats `<= 0` as
failure, `TlsFrontend` rejects `targetPort <= 0` and also catches
`RuntimeException` so no worker thread can ever die with a FATAL again.

### Live verification (phone WKTK6XLZTCMZAI6P, PC 192.168.79.7)
- Tapped Stop via `adb shell input tap` (focus checked first) →
  `ServiceRecord` count 0, clean teardown logs, **no**
  NetworkOnMainThreadException.
- Relaunched the app → service stayed stopped (durable Stop works).
- Tapped Start → `1` service, mDNS `Sawt-16ba9a`, daemon reconnected to
  `192.168.79.23:8765` on its own, `streaming`, `1 connected`, rtt 12–100 ms.
- Rebuilt the daemon binary and restarted it → it reconnected straight to the
  saved address (no stale-IP loop).
- `sawt adb run` streams over USB with the new queued sink.
- logcat after the fix: no FATAL, no ANR; `Wi-Fi client authenticated`.
- Web UI screenshotted with a temporary read-only proxy (slow image to delay
  the load event): live device, streaming pill, gain/level, log all render.
- `gofmt`, `go build`, `go vet`, `go test ./...` green; `:app:assembleDebug`
  green and installed over the release build (`-d`, debug keystore).
- **The phone now runs a debug build**, not the published 2.1.2 APK.

### Next
- Rebuild release artifacts (`apk/`, `bin/`) only after the user approves.
- Full end-to-end release test (fresh pairing + audio + reconnect) still owed.
- `sawt status` still auto-starts the daemon (`main.go`) — needs a user
  decision, left unchanged.
- UI accessibility: the 500 ms poller means `uiautomator dump` never sees an
  idle window ("could not get idle state"), so accessibility tools/tests
  cannot read the screen. Worth fixing (update only changed texts).

## Session 35 (2026-11-21) — full audit, live inspection, no code changes

Read-only audit of Go daemon/CLI, Android app and web UI, plus a live session
(phone `WKTK6XLZTCMZAI6P` on USB, daemon started by the agent on 127.0.0.1:8787).
Nothing was changed on the phone (read-only `dumpsys`/`uiautomator dump`/logcat)
and no project code was modified.

Live state: the phone app was open but **RecordService was stopped** (`dumpsys
activity services` = nothing, UI shows "Stopped", code "—"), so nothing
listened on 8765. The saved address was `192.168.81.23:8765` while the phone is
at `192.168.79.23` (PC `192.168.79.7`): the daemon cycled `connecting` →
`dial tcp … i/o timeout` → `reconnecting in 16s` and never rediscovered (mDNS
needs the phone service). `go build/vet/test/-race` all green.

Findings (verified, not yet fixed):

1. `d.Log()` (internal/daemon/daemon.go:283) only keeps an in-memory ring of
   300 entries and never writes `~/.config/sawt-plus/daemon.log`; the startup
   banner and the help text (cmd/sawt/main.go:135,851) claim otherwise. Runtime
   errors vanish on restart and `sawt logs` cannot show anything older.
2. Stale saved IP: `wifiLoop` rediscovery is silent (no log at all when it
   fails) and the UI only shows the raw Go error; no hint that the phone moved
   or that the service is stopped.
3. `ensureDaemon` (cmd/sawt/main.go:151) auto-starts a daemon for **every**
   command (`sawt status`, `sawt logs`), which contradicts the "no autostart"
   standing rule.
4. Windows does not compile: `unix.Flock` (internal/config/config.go:41,58),
   `syscall.SysProcAttr{Setsid}` (cmd/sawt/main.go:223), plus Linux-only
   runtime deps (`pactl`/module-pipe-source, `/proc/net/route`, `iw`,
   `/sys/bus/usb`). FreeBSD/darwin fail only on `unix.F_SETPIPE_SZ`
   (internal/audio/pipe.go:98) — BSD is close, Windows needs a different audio
   backend (virtual cable).
5. `TlsFrontend.acceptLoop` (TlsFrontend.java:148-150) returns permanently on
   any `accept()` IOException (EMFILE/ENFILE/transient), leaving the TLS port
   bound but dead until the service is restarted.
6. `AdbServer` sink writes to the socket on the capture thread with no queue
   and no timeout (AdbServer.java:111) — a stalled USB client stalls the mic
   and every other sink, unlike the Wi-Fi path which queues 48 frames.
7. `AudioCapture.stop()` holds the AudioCapture monitor across
   `thread.join(1000)` (AudioCapture.java:197) while `handleReadError()` needs
   the same monitor, so every teardown can stall the main-thread caller ~1 s.
8. Privacy: `MainActivity.onCreate` starts the service unconditionally
   (MainActivity.java:102) and `ServiceState.userStopped` is process-lifetime
   only (ServiceState.java:25), so Stop is not durable — reopening the app (or
   the daemon's `am start`) restarts the microphone.
9. `WifiServer.onError` (WifiServer.java:392) turns any per-client socket error
   into `ServiceState.error`, so the phone UI shows an error after a normal
   client drop.
10. Small: `/api/config` (api/server.go:312) decodes the whole Config with no
    body limit, and `UpdateConfig` copies `Audio` from the body, so a partial
    JSON PUT can zero the gain; pipe writer drops whole frames on EAGAIN
    (internal/audio/pipe.go:139) instead of buffering (audible gaps).

Next: user picks the fix batch; the phone service must be started by the user
to verify rediscovery of the new address end-to-end.

## Session 34 (2026-11-21) — GitHub sync check, no code changes

- Local `main` was 1 commit behind `origin/main`; fast-forwarded to `5cd3d32`
  (STATE.md restructure). Working tree clean, no local commits, no divergence.
- Verified against GitHub: latest release is `v2.1.2` (workflow run success),
  and the release asset digests match the local artifacts exactly
  (`sawt-plus.apk` `54bbd582…`, `sawt-linux-amd64` `d56ba19d…`);
  `sha256sum -c SHA256SUMS` OK.
- Version consistency: `versionCode 6`, `versionName 2.1.2`,
  `internal/version.Version = "2.1.2"`, binary prints `sawt 2.1.2`.
- `go build ./...`, `go vet ./...`, `go test ./...` all green. No Gradle run.
- Notes raised (not fixed): `.gitignore` still lists `/STATE.md` although the
  file is tracked and published; stray root build binaries `audiosource` and
  `sawt` (~26 MB, gitignored) are clutter; `assembleRelease` still needs
  `-x lintVital*` offline.
- Next: user's decision on the open items (fix campaign, Wi-Fi gaps, logo).

## Session 33 (2026-10-24) — implement fixes; ADB relaunch/restart race

Approved fixes implemented:

- `RecordService`: transport actions and teardown moved off the main thread
  (`sawt-transport`); static `transportLock` + `pendingTeardown` latch makes a
  restarted instance wait for the previous teardown; ADB socket closed
  synchronously in `onDestroy`; `ServiceState.reset()` only in `onDestroy`.
- `WifiServer`: main-thread `stopServer()` hands off to `sawt-wifi-stop`;
  `sendReady` runs before `clients.put`/`hub.addSink`.
- Manifest/`MainActivity`: `launchMode=singleTop`, `onNewIntent -> updateUi`.
- `AdbServer`: bind retry (~2 s), `wakeAccept()` to unblock `accept()`, and
  `shutdownInput/Output` in `dropClient()` so the reader exits immediately.
- Go: `AppRunning` gate before `StartApp`, stale-adb recovery
  (`DevicesFresh`, `RestartServer`, `USBADBInterfacePresent`), power-save
  warning (`WifiPowerSaveWarning`, `iw ... get power_save`), discover/connect
  hints, hermetic adb hotplug test (`PATH=""`).

Verified on RMX3710 (user drives the UI; agent only reads
logcat/dumpsys/daemon API):

- 5 rapid Stop->Start cycles: `ADB server listening`, no
  `Address already in use`, no FATAL, UI `Ready over Wi-Fi`.
- ADB streaming: `sawt adb run` -> frames advance.
- User pressed Stop: `service=0`, no FATAL/NetworkOnMainThread, ADB socket
  closed and client disconnected within ~1 ms.
- 45 s stopped while the daemon retried: `MainActivity` 50 -> 50, 0
  `START u0 ... com.sawtplus.app` events, daemon state `error` (no frames).
  The ~20 s relaunch loop is fixed.
- User pressed Start (17:04:45): `service=1`, `ADB server listening`; daemon
  `adb run` streaming, frames advance.
- `/api/stream` WebSocket (Cookie auth): 5 frames / 9600 bytes, 4774 of 4800
  samples nonzero, RMS 63, peak 209. Path works; the room was near-silent.
- `sawt disconnect` -> `idle adb`; `sawt adb run` -> frames 9857 -> 10009 and
  the service stayed `1` (reconnect verified).
- `gofmt` clean; `go build ./...`, `go vet ./...`, `go test ./...` pass;
  `./gradlew :app:assembleDebug` pass.

Rule: do not run UI interaction tests; the user taps the phone. Verify with
`adb logcat`, `dumpsys`, and the daemon API only.

Release 2.1.2 (user-requested): `versionCode 6`, `versionName 2.1.2`,
`internal/version.Version = "2.1.2"`.

- `apk/sawt-plus-2.1.2.apk`: zipaligned release build (non-debuggable),
  signed with the same debug certificate as 2.1.1 (SHA-256
  `b3504a96...aa9e78`), so it installs over 2.1.1.
- `bin/sawt-linux-amd64`: rebuilt with `CGO_ENABLED=0`, `-trimpath`,
  `-ldflags="-s -w"`; reports `sawt 2.1.2`.
- `SHA256SUMS` updated; `docs/release-notes/v2.1.2.md` added.
- `assembleRelease` ran with `-x lintVital*` because the offline cache lacks
  `lint-gradle:31.7.3`; debug build and Go tests pass.

Added the phone-UI testing rule to `AGENTS.md` (user-approved: the user drives
all taps; the agent verifies via logcat/dumpsys/API) and updated the
ready-artifact name to `apk/sawt-plus-2.1.2.apk`.

Pushed `main` (`cab3b40`) and annotated tag `v2.1.2`. GitHub Actions run
`40102859724` completed successfully and created
<https://github.com/apot4711-web/sawt-plus/releases/tag/v2.1.2> with
`sawt-plus.apk`, `sawt-linux-amd64`, `sawt-plus-source.zip`, and
`SHA256SUMS`. The uploaded APK/binary hashes match the local artifacts
(`54bbd582...` / `d56ba19d...`).

## Session 32 (2026-10-24) — diagnosis only, no code changes

User reported three issues after 2.1.1 (USB not listed, Wi-Fi drops/reconnect
flicker, Stop Service exits the app) and asked for log-based diagnosis first.

Findings:

- USB: the phone *was* enumerated (`lsusb` 22d9:2769, interface 255/66/1 "ADB
  Interface", `/dev/bus/usb/002/009` rw for the user) but `adb devices` was
  empty because the adb server had been running since 2026-10-23 and was stale.
  `adb kill-server` + `adb start-server` immediately listed
  `WKTK6XLZTCMZAI6P device`, and `sawt discover` then showed the USB row.
  Not a pairing/TLS problem.
- After adb was fixed, hotplug auto-connect fired
  (`15:52:41 USB device ... attached; auto-connecting`) proving the
  paired-only gate passes. Every ADB stream then failed with
  `adb stream: EOF` because `RecordService` was not running: `dumpsys activity
  services` was empty and adbd logged
  `failed to connect to socket 'localabstract:sawt-plus' (Connection refused)`.
  Daemon `am start` only opens MainActivity and does not clear `userStopped`.
- Pairing: PC unpair at 15:35:30, re-pair 15:37:25 -> `paired with Sawt+`.
  Phone `shared_prefs/sawtplus.xml` has exactly one `paired_tokens` hash and it
  equals SHA-256 of the PC token (dc317afd...c66a) -> both sides are paired
  now. The suspected "unpair wiped USB pairing" chain is disproven for the
  current state (it could only have applied in the 15:35:30-15:37:25 window).
  The exact phone-side "Unpair all" log is gone (main logcat buffer rotates
  fast; oldest entry 15:55, only 7 `Sawt` lines left).
- Stop Service crash (confirmed 3x): `FATAL EXCEPTION: main`,
  `Unable to stop service ...RecordService: NetworkOnMainThreadException`,
  stack `RecordService.onDestroy -> stopWifi -> WifiServer.stopServer ->
  TlsFrontend.stop -> closeQuietly(TlsFrontend.java:279) ->
  ConscryptEngineSocket.close` -> SSL close does network I/O on the main thread.
  `am_crash`/`am_proc_died` at 15:34:22, 15:39:16, 15:39:29.
- Wi-Fi daemon log (window 14:09-15:57): 5x `i/o timeout`, 5x `connection
  reset by peer`, 4x EOF/1006, several `connection refused`, 5x
  `unexpected handshake message "stats"`, 1x IPv6 link-local rediscover
  `connect: invalid argument`. Resets at 15:34:27 and 15:39:19/30 line up
  exactly with the Stop-Service crashes. The `stats` failure is a real phone
  bug: `WifiServer.authenticate` does `clients.put` before `sendReady`
  (WifiServer.java:406-408) while `sendStats` runs every 2 s
  (WifiServer.java:165) -> stats can precede `ready` and the daemon aborts.
- The "~2 s reconnect" appearance is the web UI poll
  (`internal/web/dist/index.html:1934` `setInterval(poll, 2000)`); the daemon
  backoff is 1/2/4/8/16 s.
- Battery: `dumpsys deviceidle whitelist` contains
  `user,com.sawtplus.app,10374` = Unrestricted. PC Wi-Fi
  `iw dev wlp0s29u1u3 get power_save` = on (NM profile value 0/default);
  link 2462 MHz, -56 dBm, 19.5/65 Mbit; phone RSSI -66, 58 Mbps,
  `wifi_power_save=120`. Both ends use Wi-Fi power save.
- Close origin in the daemon log: `reset by peer` = phone/intermediary closed;
  `i/o timeout` = daemon timed out waiting for frames (phone silent/link
  stall); `connection refused` = phone TLS server not listening (service
  stopped/crashed); `stats` = daemon itself aborted the handshake.

No code or config changed. `adb` was restarted (host-side only) and the daemon
auto-connect left armed. Next (await user agreement): fix Stop-Service crash
(off-main-thread TLS close), the stats/ready ordering race, then decide on
power-save mitigation and the stale-adb UX.


- Problem: 2.1.0 could not pair over Wi-Fi. TCP 8765 was open and mDNS was
  advertised, but every TLS handshake failed (OpenSSL `decode_error`/EOF,
  Java `Remote host terminated the handshake`, Go `EOF`). Console could not
  use its `DIGEST_SHA256`-only keystore key for TLS server auth; Java-WebSocket
  `SSLSocketChannel2` was also unsafe server-side.
- Fix (user-approved): deleted `TlsServerFactory.java`; added `TlsFrontend`
  (blocking `SSLServerSocket`, TLS 1.2/1.3, explicit handshake timeout, HTTP
  upgrade head parsing, injects `X-Sawt-Internal` secret + `X-Forwarded-For`,
  byte-bridges to an internal loopback WebSocket server). `WifiServer` binds
  the WebSocket server on loopback port 0 (atomic kernel choice), waits up to
  3 s for the actual bound port before starting `TlsFrontend`, so mDNS/TLS are
  never advertised if the internal bind fails; it rejects missing/wrong
  secret and uses the forwarded client IP. `TlsCertificate` uses alias
  `sawtplus_tls_v2`, deletes legacy alias, EC key with `DIGEST_NONE`, cert
  notBefore -1 day.
- Version bumped to `versionCode 5` / `versionName 2.1.1` and
  `internal/version.Version = "2.1.1"`; Go binary rebuilt (`sawt 2.1.1`).
- Verified on RMX3710 over USB ADB: APK installs; `openssl s_client` now gets
  `CN=SawtPlus 89160db0`, `ECDHE-ECDSA-AES128-GCM-SHA256`; fresh pair after
  `pm clear` succeeds (`234225`), streaming at ~50 frames/s; manual
  disconnect/connect and reconnect after force-stop/relaunch both return to
  streaming in ~4-6 s. Client IP is forwarded correctly
  (`Wi-Fi client connected ... (from 192.168.161.8)`).
- Audio caveat: capture works (RMS ≈ 400-700, real PCM in `/api/stream`), but
  this test link is poor: PC Wi-Fi `Power save: on`, RTT spikes 200-800 ms,
  25-100% ping loss, occasional 2-4 s stalls and pong timeouts. Zero-filled
  gaps in `parecord` come from PipeWire underruns caused by those stalls, not
  from the app. Toggling phone Wi-Fi recovered streaming. Separate follow-up.
- Reviewer pass found a loopback port race (pre-picked port freed before
  bind), a socket-set leak, a header slowloris window, and a null race in
  `TlsFrontend.stop()`; all fixed before packaging. `startServer()` now
  returns success/failure and `RecordService` keeps the error and allows a
  retry instead of clearing it.
- Artifacts refreshed: `apk/sawt-plus-2.1.1.apk` (6,037,412 bytes,
  sha256 `151a25bf...a55091a7e1`; `versionCode 5`, `versionName 2.1.1`),
  `bin/sawt-linux-amd64` (9,080,994, sha256 `0e4bd54e...d3de5bb1`),
  `docs/release-notes/v2.1.1.md`, `SHA256SUMS`.
- Tests: `go build ./...` and `go vet ./...` pass. `go test ./...` has one
  environmental failure: `TestADBHotplugSerialsNoADB` expects no adb/device,
  but a real device is now attached; the other daemon tests pass.
- Re-verified after the hardening rebuild: TLS handshake works, internal port
  is the real bound port (`46877`), and the daemon reconnects after
  force-stop/relaunch (error → streaming in ~6 s, ~50 frames/s).
- Done: release commit `265768b`, annotated tag `v2.1.1`, workflow run
  <https://github.com/apot4711-web/sawt-plus/actions/runs/40092845298>
  succeeded. Release published at
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.1.1> with
  `sawt-plus.apk` (6,037,412), `sawt-linux-amd64` (9,080,994),
  `sawt-plus-source.zip` (513,409) and `SHA256SUMS`; downloaded APK/bin hashes
  match the local sums. Bilingual notes came from
  `docs/release-notes/v2.1.1.md`.
- `main` was behind a remote README-only commit (`dc1b0e7`); merged it as
  `f96d67d` and pushed. Tag `v2.1.1` remains on the release commit.
- Next: users must unpair both sides once and re-pair (new certificate).
  Audio jitter on this test link is a separate follow-up (PC Wi-Fi power save).
- Blocked: none.

## Session 30 (2026-10-24) — release Sawt+ 2.1.0 (security release)

- User asked to publish the rebuilt app to GitHub Releases.
- Version bumped to `versionCode 4` / `versionName 2.1.0`
  (`app/build.gradle`), and `internal/version.Version` 2.0.0 → 2.1.0 so the
  daemon/CLI report the release version.
- Added `docs/release-notes/v2.1.0.md` (bilingual: TLS-only Wi-Fi, ADB token
  handshake, GPLv3, pinning, hotplug auto-connect, unpair all).
- Verified: `go build ./...` and `go test ./...` pass; `go vet` not run.
  `bin/sawt-linux-amd64` rebuilt static stripped (`sawt 2.1.0`,
  9,080,994 bytes). APK rebuilt clean with repo JDK 17 (`BUILD SUCCESSFUL`);
  `com.sawtplus.app` versionCode 4 / versionName 2.1.0, same debug cert
  `b3504a...9e78`, 5,988,624 bytes.
- Artifacts: `apk/sawt-plus-2.1.0.apk` (old 2.0.2 removed so
  `apk/*.apk` stays single), updated `SHA256SUMS`:
  apk `d5f2c2f2...b3681f4`, bin `570cc3b8...201835`.
- Release path: commit + annotated tag `v2.1.0` + push; the GitHub Actions
  workflow (`.github/workflows/release.yml`) created the release from the tag.
- Rebased onto `origin/main` (`1b96a0e`, remote STATE-only commit); merged the
  remote Session 28 with local notes, renumbered local build/release sessions
  to 29/30. Release commit `f53186b`; tag `v2.1.0` pushed.
- Done: release published at
  <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.1.0> with
  `sawt-plus.apk` (5,988,624), `sawt-linux-amd64` (9,080,994),
  `sawt-plus-source.zip`, `SHA256SUMS`; APK/bin hashes match the local sums.
  Local `gh` is still not authenticated (workflow used `GITHUB_TOKEN`).
- Next: nothing pending for this release.

## Session 29 (2026-10-24) — debug APK build after security commit

- Problem: `:app:compileDebugJavaWithJavac` failed with
  `jlink executable /usr/lib/jvm/java-25-openjdk/bin/jlink does not exist`.
  Root cause: Gradle ran on the system JDK 25 (no `jlink`, Gradle 8.9 does
  not support it) instead of the repo JDK 17; `.toolchain/env.sh` was not
  sourced. Not a code error.
- Fix (commands run from repo root):
  `source .toolchain/env.sh && ./gradlew --stop && ./gradlew :app:assembleDebug --offline`
- Result: BUILD SUCCESSFUL in 37s (32 tasks). Debug APK rebuilt at
  `app/build/outputs/apk/debug/app-debug.apk`.
- Next: run the full Go checks (`go build ./...`, `go test ./...`) before any
  release; app assets/version were not changed.

## Session 28 (2026-10-24) — security fix campaign (complete)

- Goal (user request + challenge): fix all 10 critical/important findings from
  the security review without introducing regressions. One subagent per
  finding, run sequentially to avoid edit conflicts; final reviewer pass plus
  build/test verification at the end.
- Toolchain note: `go` is not installed here and `.toolchain/` (Android SDK)
  is absent — asked the user for approval to download Go 1.26 (~70 MB into
  ~/workspace/.toolchains/go) and to run scripts/setup-android.sh (~800 MB
  into .toolchain/). Code fixes proceed now; compile verification follows
  approval.
- Done: I4 (Go) — WebSocket read limit 16 MB → two-stage: 64 KiB during the
  JSON handshake, then negotiated-frame×4 clamped to a 256 KiB ceiling after
  "ready" (internal/daemon/daemon.go). Verified by diff review; `go build`
  pending toolchain approval.
- Done: I3 (Go) — per-frame status broadcast storm → added
  `broadcastStatusThrottled()` (max 1 push / 500 ms on the audio path;
  state transitions and user actions still push immediately). Deadlock audit
  passed (no lock held across the call at any of the 5 call sites).
- Toolchain: Go 1.26.0 installed at ~/workspace/.toolchains/go (user
  approved). `go build ./...`, `go vet ./...`, `go test ./...` all green
  with fixes I4+I3 in the tree.
- Done: I2 (Go) — brute-force protection on Pair(): per-address exponential
  backoff (2s→60s), lockout for 5 min after 8 consecutive rejections,
  honors the phone's retry_after hint; transport errors never throttle.
  Added pair_throttle_test.go (6 tests, all pass). `go build`/`go vet`/
  `go test ./...` green.
- Done: C1 (Android, critical) — ADB socket now requires a pairing-token
  handshake (`TOKEN <token>`) with constant-time verification before any
  audio flows; both sides updated (AdbServer.java, TokenStore.java,
  RecordService.java, internal/adb via daemon.go adbToken/streamADB).
  Breaking: ADB transport now requires one prior Wi-Fi pairing. `go build`/
  `go vet`/`go test` green; `gofmt -w` applied (whitespace-only).
- Done: I1 (Android) — mic capture no longer dies silently: on read error,
  running=false (truthful state), recorder released, and StreamHub retries
  re-acquiring the mic with exponential backoff (2s→30s, max 6 attempts)
  only while clients are connected; restarts cancelled on stop/shutdown.
- Done: I4 (Android) — startRecording() failures are caught, recorder
  released, running reset, and routed through the I1 restart scheduler
  (capped at 6 attempts — proven no infinite loop); also fixed a latent
  stall where isRunning() would lie true after a start failure.
- Done: I3 (Android) — token revocation: settings now has "Paired devices"
  with "Unpair all" (both locales); revoking drops live Wi-Fi + ADB sessions
  immediately and future hellos fail closed (pair_required). Chose unpair-all
  (not per-device) because the store keeps only token hashes, no identities.
- Done: I2 (Android) — Wi-Fi transport is now TLS-only (wss://): new
  TlsCertificate.java (EC P-256 self-signed cert in AndroidKeyStore, SHA-256
  fingerprint), TlsServerFactory (TLS 1.2+ only, fail-closed), fingerprint
  published via mDNS TXT + paired/pair_required/ready JSON + settings UI
  (both locales); manifest usesCleartextTraffic=false. Wire contract for
  the Go client documented in WifiServer Javadoc.
- Done: I1 (Go) — TLS client with cert pinning: new internal/daemon/tls.go
  (SHA-256 pinning via VerifyConnection only, TLS 1.2+, TOFU at pairing,
  fail-closed mismatch with re-pair guidance); wss:// everywhere; CertSHA256
  persisted per device; mDNS TXT sha256 parsed in discovery; 7 new/updated
  tests green (build/vet/gofmt/test all pass).
- Done: C1 (Go) — device identity pinning on rediscover: mDNS name now only
  selects a candidate; adoption requires the candidate to present the pinned
  TLS cert in a tokenless handshake (fail-closed; legacy unpinned entries
  never follow mDNS). Full token-path audit in report; 8 new subtests green.
  ALL 10 SECURITY FIXES COMPLETE.
- Done: license switched MIT → GPLv3 (user-approved 2026-10-24). Verified:
  gdzx/audiosource is MIT (GPL-compatible, copyrights preserved in LICENSE);
  scrcpy/sndcpy (Romain Vimont) are Apache-2.0 (one-way compatible with
  GPLv3). LICENSE now = original copyright notices + official GPL-3.0 text;
  README.md + README.en.md badges/sections updated. Not committed.
- Done: USB hotplug auto-connect (user-approved): new
  internal/daemon/adb_hotplug.go — 3s `adb devices` watcher; auto-connects on
  appearance transition only when idle + AutoConnect on; paired-only
  (explicit adb:<serial> entry, else exactly-one-paired-device rule matching
  adbToken()); never interrupts active streams; explicit Disconnect respected;
  10 new subtests green. ALL FEATURE WORK COMPLETE.
- Done: FINAL REVIEW — verdict SHIPPABLE after one real Android build on
  Fedora. Reviewer found + fixed 1 genuine blocker: X500Principal("CN=Sawt+
  ...") throws IllegalArgumentException ('+' is reserved in RFC 2253 DNs) —
  would have prevented the Wi-Fi server from starting on ANY phone; CN now
  "SawtPlus <id>", verified with JDK. AGENTS.md stale transport docs
  updated (wss://). Go: build/vet/gofmt/test all green (25+ new tests).
  Android: not compilable in sandbox (pre-existing Gradle IPC failure) —
  user must run :app:assembleDebug on Fedora (must confirm TlsServerFactory
  vs Java-WebSocket 1.5.7). CHANGELOG.md written (2.1.0 draft).
- Done: README framing fix (user request, pre-push): Wi-Fi was described
  as "primary" and USB/ADB as "fallback/backup" in README.md + README.en.md
  (intro, features table, how-it-works flow + diagram). Reworded to present
  both as equal first-class connections. Historical release notes untouched.
- Done: web UI toast fix (user-reported): `.toast` in
  internal/web/dist/index.html used `inset-inline: 50%` (left+right 50% in
  RTL = zero-width box, text overflowing a 36px strip) plus a wrong-direction
  translateX(50%). Fixed to `left: 50%` + `translateX(-50%)` (and matching
  hidden state) — centered bar, width fits message up to 560px. Go build OK.
  Joins the pending push.
- PUSHED to GitHub main (2026-10-24): commit 7e274209, 30 files — the 10
  security fixes, USB hotplug auto-connect, GPLv3, README Wi-Fi/USB parity,
  web toast fix, CHANGELOG.md. Verified: remote main head == 7e274209 and
  the toast fix is present in remote index.html. Excluded as always:
  STATE.md, AGENTS.md (private) and assets/logo-concepts/ (undecided
  concepts; preview PNGs are binary and cannot go in a snapshot push).
- Still open: Android build on Fedora (user's machine, ~/c/audiosource-plus).
  User pulled 7e274209 there (HEAD == origin/main, confirmed). First build
  `./gradlew :app:assembleDebug` FAILED at :app:compileDebugJavaWithJavac:
  Gradle ran on Java 25 (/usr/lib/jvm/java-25-openjdk) whose install lacks
  `jlink`, needed by AGP 8.7.3 to build the androidJdkImage from
  core-for-system-modules.jar. Project requires JDK 17
  (sourceCompatibility/targetCompatibility VERSION_17). Fix: install
  java-17-openjdk-devel and run with JAVA_HOME=/usr/lib/jvm/java-17-openjdk
  (or set org.gradle.java.home in ~/.gradle/gradle.properties). Failure is
  pre-compilation: it says NOTHING about the app code or the TLS CN fix.
  User will have their local Fedora agent fix the build. No APK built yet,
  so nothing uploaded to Releases. Release 2.1.0 (with APK) waits on that
  build.
- No commits (per AGENTS.md rule). NOTE 2026-10-24: user EXPLICITLY
  authorized pushing STATE.md itself to GitHub (after being warned it
  becomes public), so their local Fedora agent can pull the current
  status. This is a one-time authorization for STATE.md only; AGENTS.md
  stays unpushed.

## Session 27 (2026-10-23) — Sawt+ logo concepts (review pending)

- Goal: replace the microphone-in-a-disc launcher mark with a flat,
  single-layer logo; the user is exploring ideas from the name and Arabic
  script.
- Constraints: no inner disc or nested background; the mic is allowed but
  overused; palette is navy `#0B1220`, emerald `#34D399`, cyan `#22D3EE`,
  light `#E6EDF7`; Android adaptive icons still need one background layer; do
  not change app assets or publish until the user approves; no downloads or
  commits.
- Done: five transparent SVGs under `assets/logo-concepts/`:
  `01-sad-plus.svg` (Sad+ / ص+ monogram; glyph path from Droid Arabic Kufi
  via `pango-view`; plus placed outside for 48 px legibility),
  `02-plus-wave.svg`, `03-ripple-plus.svg`, `04-mic-plus.svg`,
  `05-s-wave.svg`.
- Previews: `preview-dark.png`, `preview-light.png`, and `preview.html`
  (1200x440 contact sheet with 80/56/48 px rows). Verified visually; the size
  labels no longer overlap.
- No app icon or resource files were changed. The working tree has the
  untracked `assets/logo-concepts/` directory plus this `STATE.md` update.
- Next: the user picks a concept or requests edits. After approval, implement
  the adaptive foreground/monochrome/legacy icons, rebuild, and only release
  if explicitly requested.
- Update (2026-10-24, session 28): user asked for a NEW direction — no mic
  (cliché); combine three elements: Arabic ص from the name + sound waves +
  plus. Three new concepts built under `assets/logo-concepts/`:
  `06-wave-sad.svg` («الصاد الموجية»: Kufi ص vector path, wave arcs from
  the bowl, plus above the ascender), `07-speaking-wave.svg` («الموجة
  الناطقة»: 9 waveform bars, tallest replaced by plus), `08-sonic-plus.svg`
  («الزائد الصوتي»: plus with sine-wave vertical stroke + ص-bowl smile
  curve). Previews: `preview2-dark.png` / `preview2-light.png`. Agent
  assessment: 07 reads best at small sizes; 06 most distinctive.
- Update (2026-10-24, session 28, later): user rejected compositional logos
  as uncreative — wants TRUE FUSION (one inseparable mark). Built
  `09-one-line.svg` («الخط الواحد»): a SINGLE continuous parametric stroke —
  sine wave → Kufi squarish bowl → ascender from bowl's right edge →
  self-crossing plus at top. One path, one color (#34D399). Previews:
  `preview3-dark.png` / `preview3-light.png`. Honest assessment: fusion is
  real (inseparable); plus+waves unmistakable; ص reads stylized (needs a
  second glance). Parametric ceiling reached; next lever = professional
  calligraphic pass on bowl geometry.
- Update (2026-10-24, session 28, later): user dictated their OWN design;
  built as `10-sad-mic.svg` (+`10b` filled-mic variant): rounded square
  (bowl of ص) with cyan plus INSIDE, U-arc attached to its left (ص's curved
  descender), mic capsule (pill: rect + semicircle caps) nestled in the U,
  three cyan slashes left of mic. Previews: `preview4-dark.png` /
  `preview4-light.png` (A left, B right). Reads as intended; abstract mark
  first, ص second.
- Update (2026-10-24, session 28, later): user gave 4 corrections on v1
  ("خايس لكن قربت"): (1) U glued seamlessly to square (single continuous
  form), (2) even computed spacing between U and mic, (3) left slashes
  DELETED ("wave/earthquake/lightning"), (4) three lines moved INSIDE the
  mic capsule as grille lines. Built `11-sad-mic-v2.svg` (stroked capsule)
  + `11b` (filled capsule, grille as mask slits); previews
  `preview5-dark.png` / `preview5-light.png`. Verified: seamless joint,
  even gaps, grille reads as mic.
- Next: user picks one of the 11 concepts or requests edits.

## Session 26 (2026-10-23) — release Sawt+ 2.0.2 (brand identity)

- Goal (user request): build the updated app and publish it to GitHub Releases.
- Version: `versionCode 3`, `versionName 2.0.2`.
- Prepared:
  - `app/build.gradle` bumped to code 3 / name 2.0.2.
  - Rebuilt the debug APK offline; replaced
    `apk/sawt-plus-2.0.1.apk` with `apk/sawt-plus-2.0.2.apk` (exactly one APK).
    APK 5,976,332 bytes, SHA-256
    `d1e1ba564e11fe35be14422eef7273da0783970e54fbb1aeb19b28162122e61f`.
    Verified: app id `com.sawtplus.app`, versionCode 3, versionName 2.0.2,
    minSdk 21, targetSdk 35, label `Sawt+`, same debug cert
    `b3504a9678cd616de0bbdc28f8a3b1c2ff617914fb8b089b39ff617738aa9e78`;
    `colorPrimary` has light `#0f766e` / night `#34d399`.
  - Rebuilt `bin/sawt-linux-amd64` from the current tree
    (`CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -ldflags="-s -w"`),
    9,056,418 bytes, SHA-256
    `39689b053d62d2dec049203168fafefc02f94b8241094b6e0976aaba60dcb805`;
    still prints `sawt 2.0.0` and now embeds the Sawt+ web UI/theme toggle.
  - Regenerated `SHA256SUMS`; `sha256sum -c` passes.
  - Added bilingual `docs/release-notes/v2.0.2.md` (EN + AR, no emojis).
  - Updated the artifact name in `AGENTS.md`.
- Verified: `./gradlew :app:assembleDebug --offline` BUILD SUCCESSFUL;
  `go build ./...` and `go test ./...` green; `git diff --cached --check` clean.
- Reviewer pass: found the release-notes claim that the PC side was unchanged;
  fixed to say the protocol/Go version are unchanged while the embedded web UI
  was updated. Re-verified hashes, badging, cert, and the `sawtplus-theme`
  marker.
- Publish: commit `5e4d2a1` (`release: Sawt+ 2.0.2 with brand palette and icon`)
  pushed to `origin/main`; annotated tag `v2.0.2` pushed. Workflow run
  `39959615132` completed successfully:
  <https://github.com/apot4711-web/sawt-plus/actions/runs/39959615132>
- Release `v2.0.2` is public with four assets; server-computed SHA-256 digests
  match the local files:
  - `sawt-plus.apk` 5,976,332 bytes,
    `d1e1ba564e11fe35be14422eef7273da0783970e54fbb1aeb19b28162122e61f`
  - `sawt-linux-amd64` 9,056,418 bytes,
    `39689b053d62d2dec049203168fafefc02f94b8241094b6e0976aaba60dcb805`
  - `sawt-plus-source.zip` 305,694 bytes,
    `0c5f71f2057105fb69af14e2898a7724523f81a96e4f4aae03bd22cf55d883a8`
  - `SHA256SUMS` 250 bytes.
  Release URL: <https://github.com/apot4711-web/sawt-plus/releases/tag/v2.0.2>
- Not done: the 2.0.2 APK was not installed on a phone (ask before `adb
  install`); no visual device check yet. `STATE.md` stays local/gitignored.

## Session 25 (2026-10-23) — phase 3: Android palette and launcher icon

- Done (source first; committed and pushed at the end, no artifact
  replacement, no installs):
  - `values/colors.xml`: full light Sawt+ palette (primary `#0F766E`,
    secondary `#0E7490`, surface `#F8FAFC`, containers `#FFFFFF`..`#D1DDEB`,
    onSurface `#0F172A`, onSurfaceVariant `#475569`, outline `#64748B` /
    outlineVariant `#CBD5E1`, error pair).
  - `values-night/colors.xml`: dark palette (primary `#34D399`, secondary
    `#22D3EE`, surface `#0B1220`, containers `#080E19`..`#22314F`, onSurface
    `#E6EDF7`, onSurfaceVariant `#9FB0C7`, outline `#3B4A63` /
    outlineVariant `#243349`, error pair).
  - `values/styles.xml`: `AppTheme` now maps every M3 color attr
    (`colorPrimary`..`colorErrorContainer`, surface container levels, outline,
    inverse) to the new resources while keeping
    `Theme.Material3.DayNight.NoActionBar`. Window/content backgrounds use
    `?attr/colorSurface`; status/navigation bars use a new dark navy
    `colorSystemBar` (`#0B1220`) so the white system icons stay legible on
    API 21–34. `Widget.Sawt.Card` is unchanged
    (`?attr/colorSurfaceContainer`).
  - `MainActivity.applySystemBarAppearance()` runs after `setContentView`.
    On API 35+ (forced edge-to-edge, where `statusBarColor` is ignored) it sets
    light status/navigation icon appearance from the current night mode via
    `WindowInsetsControllerCompat`; below 35 the navy bars keep white icons.
  - DynamicColors behavior was already correct in
    `MainActivity.java:88-90` (applied only when the saved theme is `system`);
    the palette definitions do not block it.
  - Launcher icon: background is now `#0B1220`
    (`values/ic_launcher_background.xml`); `drawable/ic_launcher_foreground.xml`
    is a mint/cyan microphone (`#34D399` capsule, `#22D3EE` stand) on a
    `#131D31` disc; new `drawable/ic_launcher_monochrome.xml`; both
    `mipmap-anydpi-v26/ic_launcher*.xml` include `<monochrome>`.
  - Regenerated all 10 legacy raster icons (mdpi 48 .. xxxhdpi 192, square and
    round) locally with ImageMagick 7 + Librsvg 2.62 from temporary SVGs in
    `/tmp/opencode/sawt-icons/`; no downloads.
- Verified:
  - `source .toolchain/env.sh && ./gradlew :app:assembleDebug --offline`
    -> BUILD SUCCESSFUL.
  - `aapt2 dump resources` on the debug APK shows both configs, e.g.
    `colorPrimary` `#ff0f766e` (default) / `#ff34d399` (night),
    `colorSurface` `#fff8fafc` / `#ff0b1220`,
    `ic_launcher_background` `#ff0b1220`; badging still `2.0.1`/code 2.
  - Contrast ratios (WCAG): light onPrimary/primary 5.47:1, light
    primary/surface 5.23:1, dark text/surface 15.89:1, dark muted/surface
    8.48:1, dark onPrimary/primary 8.47:1; all >= 5.2:1.
  - `rg` finds no remaining `#DC2534`/`#DA2534`; `git diff --check` clean.
  - A `reviewer` pass was run before committing. It found the untracked
    monochrome drawable and the light-system-bar icon contrast issue; both are
    fixed (the new `ic_launcher_monochrome.xml` is included in `f18ed15`).
    Remaining low-priority notes left unchanged: `colorTertiary*` roles are not
    mapped (unused by current layouts), and the dark `colorOutline`/`#3B4A63`
    is below WCAG 3:1 for component boundaries (the palette was user-approved).
  - Not run: Gradle lint (known offline `lint-gradle` gap), Go build/tests (no
    Go changes), device/emulator rendering, installs.
- Committed/pushed (user requested "update GitHub"):
  - `735bd6d` `feat(ui): apply Sawt+ palette and persisted theme toggle` for
    `internal/web/dist/index.html` (phase 2).
  - `f18ed15` `feat(android): apply Sawt+ palette and launcher icon` for the
    Android palette, system-bar fix, and launcher icon (phase 3), including the
    new `ic_launcher_monochrome.xml`.
  - Pushed `54af86b..f18ed15` to `origin/main`. `STATE.md` is gitignored and was
    not committed. `apk/` and `bin/` were not replaced.
- Next / blocked:
  - Visual check on a device or emulator is still pending; ask before
    `adb install`.
  - Do not replace `apk/sawt-plus-2.0.1.apk` or `bin/sawt-linux-amd64` unless
    requested.

Resume prompt for the next session:

> Read `AGENTS.md` and `STATE.md` first. Session 24 phases 1–2 and session 25
> phase 3 (Android palette + launcher icon) are done, verified offline, and
> pushed to `origin/main` (`735bd6d`, `f18ed15`). Next: visual check of the app
> themes/icons on a device, then the remaining low-priority notes. Ask before
> installs; keep changes inside the repo and do not replace `apk/` or `bin/`.

## Session 24 (2026-10-23) — brand identity plan and delegation rule

- Goal: adopt the README banner palette as the visual identity for the Android
  app, its launcher icon, and the local web UI, with coherent light and dark
  themes and no emojis.
- Decisions confirmed by the user:
  - Android keeps the System/Light/Dark setting with System as the default.
    Material You dynamic colors stay enabled in System mode only; explicit
    Light/Dark use the fixed Sawt+ palette.
  - The web UI gets a dark/light toggle with dark as the default and the choice
    persisted in `localStorage`.
  - Source changes plus build verification only for now. Do not replace
    `apk/sawt-plus-2.0.1.apk` or `bin/sawt-linux-amd64` and do not bump the
    version.
  - Keep READMEs emoji-free. Do not move the badges; the reported "+" issue is
    the bidi rendering of `Sawt+` inside Arabic text.
- Palette to use (shared by the app and the web UI):
  - Dark: surface `#0B1220`, surface-container-low `#0F172A`, containers
    `#131D31`..`#22314F`, primary `#34D399`, secondary `#22D3EE`,
    text `#E6EDF7`, muted `#9FB0C7`, outline `#243349`/`#3B4A63`.
  - Light: surface `#F8FAFC`/`#FFFFFF`, containers `#F1F5F9`..`#D1DDEB`,
    primary `#0F766E`, secondary `#0E7490`, text `#0F172A`, muted `#475569`,
    outline `#CBD5E1`/`#64748B`.
  - Core text/background pairs are at least 5.3:1 contrast.
- Planned work:
  - README (phase 1, done): `assets/banner-ar.svg` (mirrored layout,
    `Sawt+` LTR-isolated, Arabic tagline below it) and
    `assets/banner-en.svg`; subtle SMIL waveform animation; every `Sawt+` in
    Arabic text isolated with `<bdi>`/LTR; image-slot comments kept.
  - Web (phase 2, done): palette, dark default, toggle and persistence are
    implemented and verified; see "Phase 2 results" below.
  - Android (phase 3, next): add light colors in
    `app/src/main/res/values/colors.xml` and dark colors in
    `values-night/colors.xml`, map them to Material 3 attrs in `styles.xml`,
    keep the `DynamicColors` call for System mode, and replace the red launcher
    icon (`#DC2534`) with the navy/emerald identity. Update the adaptive
    foreground and regenerate all legacy and round PNG icons locally with
    librsvg/ImageMagick. Build with
    `./gradlew :app:assembleDebug --offline`.
  - Future screenshots: when the user supplies them, add them under
    `assets/media/` and optionally convert them to GIF/WebP.
- Added a "Delegation (required)" section to `AGENTS.md`: use `explore` for
  broad read-only codebase work, `scout` for external sources, and `reviewer`
  for diff review, without duplicating their work in the main context.
- Phase 1 results (2026-10-23, docs/assets only):
  - Added `assets/banner-ar.svg`: 1200x280, mirrored layout (mic/brand right,
    waveform left), `Sawt+` with `direction="ltr" unicode-bidi="isolate"`,
    Arabic tagline `ميكروفون لاسلكي لحاسوب لينكس`, and subtle SMIL animation.
  - Added `assets/banner-en.svg`: the English banner with the same animation.
    `assets/banner.svg` is untouched for compatibility.
  - `README.md:4` now uses `banner-ar.svg` with Arabic-only alt text;
    `README.en.md:4` uses `banner-en.svg`; `README.md:64` wraps `Sawt+` in
    `<bdi dir="ltr"><strong>…</strong></bdi>`.
  - Verified: both SVGs parse as XML; ImageMagick 7 (RSVG delegate) renders
    both at 1200x280; no emoji in either README; all non-comment relative
    images and all relative links resolve; `git diff --check` clean.
  - Not run: Go build/tests and Gradle (no source changes).
  - Phase 2 results (2026-10-23, web UI only):
    - `internal/web/dist/index.html`: replaced the purple Material 3 tokens
      with the Sawt+ palette. Dark is now the CSS default (`:root`), and
      `:root[data-theme="light"]` holds the light palette; the
      `prefers-color-scheme` block was removed.
    - Added a `themeBtn` icon button next to `langBtn` (sun/moon sprite
      symbols `i-sun`/`i-moon`), defaulting to dark. The choice is persisted in
      `localStorage["sawtplus-theme"]`; a small head script applies the light
      attribute before paint to avoid a flash.
    - Added `lightMode`/`darkMode` labels in Arabic and English; `applyTheme()`
      runs from `applyLanguage()` so the aria-label/title/icon stay translated.
    - Verified: extracted inline JS passes `node --check`; core contrast pairs
      are >= 5.47:1 (dark text 15.9:1, light primary button 5.47:1);
      `go build ./...` green. No Gradle run.
  - Published (user-approved): `abb43ee` (delegation rules in `AGENTS.md`) and
    `54af86b` (banners + README), pushed to `origin/main`
    (`8b72468..54af86b`). `STATE.md` stayed local/uncommitted.
- Next: phase 3 (Android colors/icons) completed in session 25. Ask before
  committing or publishing.

Resume prompt for the next session:

> Read `AGENTS.md` and `STATE.md` first. Session 24 phases 1 and 2 are done and
> verified (README banners, web palette + theme toggle); continue with phase 3
> (Android colors/icons). Delegate broad read-only work to
> `explore`/`scout` and do not duplicate it. Keep changes inside the repo, do
> not replace `apk/` or `bin/`, and do not commit until I ask.

## Session 23 (2026-10-23) — Arabic-first README redesign

- Done: made Arabic the primary README, following the MCP-Agent language-switch
  pattern and Konveyor-style presentation (no emojis, per user request).
  - `README.md` is now the full Arabic README (was `README.ar.md`).
  - `README.en.md` is the full English README (was `README.md`).
  - `docs/advanced.md` now links to `../README.en.md`; `docs/advanced.ar.md`
    links to `../README.md`.
- Layout: centered hero with `assets/banner.svg`, language switch in the middle,
  shields.io badges, quick-link TOC, requirements/controls/troubleshooting
  tables, FAQ `<details>`, footer, and back-to-top anchors. No emojis.
- Added invisible `<!-- IMAGE SLOT: ... -->` markers in both READMEs for
  `assets/media/hero.png`, `assets/media/how-it-works.png`, and
  `assets/media/web-ui.png`; replace the comment with the `<img>` markup when
  the user provides the images.
- Verified with a read-only Python check: no emoji codepoints, every rendered
  relative link exists, every TOC anchor has a matching `id`, and
  `assets/banner.svg` parses as XML. `git diff --check` is clean. No Go/Android
  build needed (docs-only change).
- Committed as `8b72468` (`docs: make README Arabic-first and redesign
  layout`) and pushed to `origin/main` (`defe19d..8b72468`). `STATE.md` stays
  local/gitignored and was not included in the commit.

## Session 22 (2026-10-22) — frame-based activity indicator

- Goal: mark a device active from actual PCM arrivals instead of only the
  connection state, so saved devices stay identifiable when their address
  changes.
- Done in `internal/daemon/daemon.go`:
  - `Status` now has `LastFrameAt time.Time` (`json:"last_frame_at"`) and
    `Active bool` (`json:"active"`).
  - `ProcessPCM` records `time.Now()` in `status.LastFrameAt` under `d.mu`.
  - `Status()` computes `Active` when the last frame is at most 3 seconds old
    (`activeWindow` constant).
  - `SavedDevice` now exposes `Active` (`json:"active"`). `SavedDevices()`
    matches the current status by `DeviceID` or by normalized address
    (`config.NormalizeAddress`) and only marks it active inside the 3 s window.
- Done in `internal/web/dist/index.html`:
  - Added `normalizeAddr` (strips `ws://`/`wss://`, whitespace, trailing `/`,
    defaults a missing port to `8765`) and used it in `sameDevice` for every
    address comparison.
  - `frameIsRecent`/`activeDevice` accept `last_frame_at` <= 3 s, status
    `active`, or a saved device with `active`. Connecting/pairing still count
    as active; idle/error/stopped devices drop out after the window.
  - `refreshActivity` runs from the 1 s uptime tick and re-renders device
    groups when the active set changes (so expiry is reflected without a new
    status event).
  - SSE fallback: `startPolling` polls `/api/status` + `/api/saved` every 2 s
    when `EventSource` errors, and `stopPolling` resumes on `onopen`.
- `internal/api/server.go` needed no code change: `handleStatus`,
  `handleSaved`, and the SSE event already serialize `daemon.Status` and
  `daemon.SavedDevice` directly, so the new JSON fields are passed through.
- Compatibility checks: stopped/error streams become inactive after 3 s;
  connecting/pairing remain visible; address differences are normalized on
  both daemon (`SavedDevices`) and browser (`sameDevice`) sides; ADB addresses
  (contain `:`) normalize unchanged.
- Commands: no tests, build, lint, or commits run, per the request. Only file
  edits plus read-only `git status`, `git log`, grep/sed inspection.
- Files changed: `internal/daemon/daemon.go`, `internal/web/dist/index.html`,
  `STATE.md`. Not rebuilt: `bin/sawt-linux-amd64` still embeds the previous UI
  (see session 20).

## Session 21 (2026-10-22) — fix "unauthorized" when opening the UI manually

- Cause: the web UI requires the local API token for every `/api/` call
  (`internal/api/server.go:99-127`). Opening `http://127.0.0.1:8787/` directly
  has no token/cookie, so search (and other actions) fail with
  `unauthorized; open the UI with: sawt web`.
- Fix/behaviour: `sawt web` opens
  `http://127.0.0.1:8787/?token=<api.token>`; the token is exchanged for the
  HttpOnly `sawt_api` cookie (`server.go:101-113`). The token lives in
  `~/.config/sawt-plus/api.token` (mode 0600).
- Done: ran `./bin/sawt-linux-amd64 web` (opens the browser authenticated) and
  captured the URL with `web --no-open`. The daemon is running on 8787.
- Rule: always open the UI via `sawt web`, not a bare `127.0.0.1:8787`.

## User preferences

- Communicate in Arabic.
- README is Arabic-first: `README.md` is the full Arabic README and
  `README.en.md` is the full English translation, with a visible language
  switch at the top of both files. Keep them free of emojis.
- The project should be useful to anyone, not tied to the test phone: prioritize
  broad device compatibility (target Android 5.0 / API 21 and up).
- Be cautious: ask before downloads, installs, or changes outside the repo.
- Terminal-first UX: control everything with CLI commands. Do NOT build a TUI.
- Optional graphical UI: browser page at localhost, opened on demand, similar
  to Syncthing. The daemon should run headless in the terminal.
- Control must exist on BOTH surfaces: the phone app and the PC/browser.
  Consider a phone-only user and a PC-only user. The PC daemon stays the audio
  backend (not just a monitor).
- Name the input-level control "مستوى الصوت" in the UI; avoid the technical
  word "gain" in user-facing text.
- Android app should follow Material You 3 (Material 3) and support Arabic.
- Workflow: the main conversation is for management/planning. Delegate broad
  read-only work to `explore` (codebase), `scout` (external sources), and
  `reviewer` (diffs), and do not duplicate their work in the main context.
  Start a fresh session per phase and rely on `STATE.md` as the handoff.
- The project will be published on GitHub; remove incidental personal data
  (phone model, local IP, pairing codes, local paths). Session 8 renamed the
  public identity to Sawt+ (`github.com/apot4711-web/sawt-plus`,
  `com.sawtplus.app`). `STATE.md` stays local and is git-ignored.
- The user has more feedback; collect it before large refactors. Deferred
  notes go in the section below.

## Handoff protocol

Read this file first. Update it after every milestone, failure, or blocker.
Never start a new phase while the previous one is unverified. Ask before any
download, install, or change outside this repository.

## Archive

Older history lives in STATE.archive.md (sessions 20 and earlier, early decision/done/verified lists, and the superseded resume/publication notes).
