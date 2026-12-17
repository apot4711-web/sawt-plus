# Sawt+ advanced guide

This guide is for advanced users, manual installation, and network
troubleshooting. If you only want the basic steps, start with the
[README](../README.en.md).

## Manual installation

### Android app

Download the ready APK from the Releases page:

- [Latest release](https://github.com/apot4711-web/sawt-plus/releases/latest)
- [Download `sawt-plus.apk`](https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-plus.apk)

Open the file on the phone and allow the browser or file manager to install apps
from this source. If Play Protect shows a warning, choose **Install anyway**.

> The APK is debug-signed and intended for manual installation. The app needs
> no account or internet access, only a local network shared with the computer.

If you have ADB and the APK saved on the computer:

```bash
adb install -r sawt-plus.apk
```

The app requires Android 5.0 (API 21) or newer.

### Linux computer

Requirements:

- Linux on **x86_64**.
- PipeWire or PulseAudio, with the `pactl` command in `PATH`.
- Optional: `avahi-browse` for better discovery.

On Fedora:

```bash
sudo dnf install pulseaudio-utils avahi-tools
```

On Debian/Ubuntu:

```bash
sudo apt install pulseaudio-utils avahi-utils
```

Download the Linux x86_64 tarball for version 3.0.0
(`sawt-plus-linux-x86_64.tar.gz`) from the
[Releases page](https://github.com/apot4711-web/sawt-plus/releases/latest),
extract it, and run the user-level installer:

```bash
tar xf sawt-plus-linux-x86_64.tar.gz
cd sawt-plus-linux-x86_64
./install.sh
~/.local/bin/sawt version
```

The tarball contains a fully static Rust daemon built for Linux x86_64 and
installs under your home directory only (no root or Android SDK needed).
Alternatively, you can download the single-file `sawt-linux-amd64` asset from
the Releases page, place it at `~/.local/bin/sawt`, and run
`~/.local/bin/sawt desktop install`; the [main README](../README.en.md) has the
full curl commands.

If you get `sawt: command not found`, add the directory to `PATH`:

```bash
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc
source ~/.bashrc
```

Alternative: build the tarball from source using the instructions in
[daemon/README.md](../daemon/README.md) (`scripts/build-linux-static.sh` and
`scripts/package-linux.sh`), then extract it and run `./install.sh` as above.

## Running and pairing

1. Open the **Sawt+** app on the phone.
2. Tap **Start service** and grant microphone permission.
3. Note the 6-digit pairing code and keep the app running in the background.
4. On the computer, run:

```bash
sawt web
```

The browser opens at `http://127.0.0.1:8787`. Select the phone, enter the
pairing code, and start streaming. After the first pairing, the connection is
automatic.

To stop the computer daemon from the page itself, use the **power button** in
the top bar; this closes the daemon and the page only, while the phone keeps
recording until you stop it in the app or from its notification.
`sawt shutdown` does the same from the terminal.

Alternative from the terminal:

```bash
sawt discover
sawt pair PHONE_IP:8765 123456
```

Replace the address and code with the ones shown on your devices.

## Select the microphone

The computer creates an audio source named `sawt-plus`. Select it as the
microphone in your meeting or recording application. To adjust the level, use
**Input level** in the app, or run:

```bash
sawt gain 1.5x
sawt mute on
```

If the source does not appear, install `pavucontrol` and open it to make sure
**Sawt+** is selected as the default source.

## Updating and removal

- **Update the app**: download the latest APK and install it over the current
  version.
- **Remove the app**: `adb uninstall com.sawtplus.app`, or uninstall it from
  Android settings.
- **Remove the computer program**: delete `~/.local/bin/sawt` and, optionally,
  `~/.config/sawt-plus`.

## Desktop shortcuts

`sawt desktop install` adds **one** visible application-menu entry (`sawt-plus.desktop`, `Name=Sawt+`, `Name[ar]=صوت+`, icon `sawt-plus`) with right-click desktop actions:

- **Open interface** (`sawt web`): starts the daemon only if it is not running, then opens the browser; if it is already running it just opens the UI. The daemon single-instance lock ensures double-launching keeps one daemon.
- **Stop service** (`sawt shutdown`): stops the running daemon.
- **Status / doctor** (`sawt doctor`): read-only host/phone diagnostics.

`sawt desktop install --desktop` also places a trusted copy of the same entry on the desktop folder. The entry stores the absolute path of the binary it was installed from, so it works even when `sawt` is not in `PATH`. After moving or replacing the binary, run `sawt desktop install` again; `sawt desktop status` lists anything missing or outdated. `sawt desktop remove` deletes the entry, its desktop copy (if any) and the five icons, and refreshes the menu cache; it does not touch unrelated files. Old two-entry installs (`sawt-plus-start.desktop` / `sawt-plus-ui.desktop`) are migrated only when their content is recognized as Sawt+ entries.

The icon is installed as 48/64/128/256/512 px PNGs under `$XDG_DATA_HOME/icons/hicolor` (default `~/.local/share/icons/hicolor`). GNOME needs its "Desktop Icons" extension for icons on the desktop; on tiling window managers without an application menu, run `gtk-launch sawt-plus` (or bind it to a key). Closing the browser page does not stop the audio capture; use the Stop button in the UI or `sawt shutdown`.

## Start with the computer

`sawt autostart on` enables **one** startup layer, chosen from your
environment, and is **off by default**:

- **systemd user** (most distributions, any desktop or compositor): writes
  `~/.config/systemd/user/sawt-plus.service` and enables it.
- **OpenRC user services** (Alpine, Gentoo, Artix with OpenRC): writes
  `~/.config/rc/init.d/sawt-plus` and adds it to the user `default`
  runlevel. This needs `pam_openrc` in the PAM stack; without it the
  command falls back to the next option.
- **dinit user instance** (Chimera, Artix with dinit): writes
  `~/.config/dinit.d/sawt-plus` and enables it.
- **XDG autostart** for desktop sessions that read it: writes
  `~/.config/autostart/sawt-plus.desktop`.

On a bare compositor with no user service manager (Hyprland or Sway
without a systemd session, for example), nothing is written and the command
prints the line to add to your startup config instead.

`sawt autostart off` removes every layer this command can create, and
`sawt autostart status` reports what was detected, what is enabled, whether
the entry still points at the current binary, and whether a duplicate is
left over from an earlier desktop or init switch. The same switch is in the
web panel under **Settings → Computer → Start with the computer**.

The entry stores the absolute path of the binary, so run `sawt autostart on`
again after moving or replacing it. Switching desktop environment or init
system does not move the entry: run `sawt autostart on` again so the single
layer matches the new environment.

## Verifying file integrity

The Linux tarball includes a `SHA256SUMS` file covering its contents. After
extracting it, verify the files from inside the extracted directory:

```bash
sha256sum -c SHA256SUMS
```

## CLI reference

```console
$ sawt help
```

| Command | Description |
| --- | --- |
| `daemon` | Run the headless daemon and local web API in the foreground. |
| `web [--no-open]` | Open the browser UI (starts the daemon if needed). |
| `status [--json]` | Show stream, device, gain, and mute state. |
| `logs [-n N]` | Show recent daemon log lines. |
| `discover [--timeout 3s]` | Scan for Wi-Fi and USB/ADB devices. |
| `pair TARGET CODE` | Pair by `host:port` and the 6-digit code. |
| `pair --no-connect TARGET CODE` | Pair without starting the stream. |
| `unpair [TARGET]` | Forget a saved pairing (default: current device). |
| `connect [TARGET]` | Connect and stream (address, saved name, or `adb:SERIAL`). |
| `disconnect`, `stop` | Stop streaming. |
| `gain 1.5x` | Set the PC-side input level (`0`..`8`, `0%`..`800%`). |
| `mute [on\|off]` | Mute the microphone, or toggle with no argument. |
| `shutdown`, `quit` | Stop a daemon running in the background. |
| `adb <cmd>` | USB/ADB: `devices`, `pair`, `connect`, `disconnect`, `run`, `install`. |
| `version` | Print the version. |

Most commands start `sawt daemon` in the background (detached, log at
`~/.config/sawt-plus/daemon.log`) if the API is not reachable. Set
`SAWT_NO_AUTOSTART=1` to require an explicit daemon.

## Discovery and the firewall

Discovery tries three layers and merges the results:

1. mDNS (`_sawtplus._tcp`).
2. `avahi-browse` on systems where it is installed.
3. An active scan of the local `/24` on TCP port 8765 that confirms a
   WebSocket server before reporting a device.

Devices connected over USB/ADB are merged into the same list and labeled
`USB/ADB`; Wi-Fi devices are labeled `Wi-Fi`.

If `discover` finds nothing while `avahi-browse -rt _sawtplus._tcp` sees the
phone, the desktop firewall is probably dropping mDNS for the `sawt` process.
Allow UDP 5353, for example:

```console
# firewalld
$ sudo firewall-cmd --add-service=mdns
$ sudo firewall-cmd --runtime-to-permanent

# ufw
$ sudo ufw allow 5353/udp
```

The active scan works without the mDNS exception, as long as the phone accepts
connections on port 8765 in the local network.

## Input level

The PC applies a digital gain in the daemon, and the Android app has its own
"Input level" slider that scales the captured samples before sending them. The
two controls are independent: leave one at 1.00× and adjust the other. Both are
named "مستوى الصوت" / "Input level" in the UI to avoid the technical term
"gain" in user-facing text.

## Wired mode: USB/ADB

Sawt+ applies one automatic transport policy; there is no user-selectable
connection or preference mode:

- **USB/ADB first:** when an authorized USB/ADB cable/phone is present, the
  daemon uses it with priority. No shared network is needed, latency is
  steadier, and the existing ADB authorization/UID trust rules apply.
- **Automatic saved Wi-Fi fallback:** when the cable is unplugged, the daemon
  switches to a saved paired Wi-Fi device using its saved credentials only —
  no discovery or new pairing happens during fallback.
- **Smooth return:** when the cable is plugged back in, the daemon switches
  back to USB/ADB after a short debounce, without flapping. An explicit user
  disconnect stays disconnected until a fresh cable event or connect request.
- **Calm reconnect:** if Wi-Fi is unavailable or disabled in the phone app,
  the daemon stays in a calm `reconnecting` state (not a red error) and picks
  the phone up automatically when it becomes available again.

Wireless (Wi-Fi) still needs no cable and works from any device on the same
local network; USB/ADB carries the audio over the cable alone.

1. Enable USB debugging on the phone, connect the cable, and accept the
   computer's debugging prompt. No prior Wi-Fi pairing is needed: the phone
   accepts connections from the ADB daemon (UID `shell`/`root`) and rejects
   ordinary apps; a valid pairing token is still accepted as a fallback.
2. Check the device: `adb devices` (or `sawt adb devices`).
3. Connect: `sawt connect adb:SERIAL`, run the ADB loop directly with
   `sawt adb run`, or pick the device labeled `USB/ADB` in the browser device
   list.
4. No preference needs to be set: auto-connect, hotplug, and the web UI all
   use the same automatic USB-first-with-saved-Wi-Fi-fallback behavior.

The daemon can launch the app automatically when it is not running. Turn that
off in **Settings → Auto-connection → Launch the phone app** (USB only) or with
`sawt autolaunch off`; the app/service must then be started manually.

The app exposes a separate ADB socket (`sawt-plus`), so it does not collide
with the original `audiosource` app.

## Android app details

- The home screen shows the connection status, address, pairing code, input
  level, mute, and an **Allow Wi-Fi connection** switch. Turning it off closes
  the Wi-Fi listener and the mDNS advertisement; the USB/ADB connection always
  works while the service runs. It asks for confirmation when a Wi-Fi client is
  streaming.
- Tap the address to copy it; long-press the pairing code to copy that.
- The menu (top-left) opens Settings and About. Settings uses rows that open a
  choice dialog for Language (system/English/Arabic), Theme
  (system/light/dark), and the device name shown to the computer, plus the
  battery-optimization shortcut (Android 6.0 and newer).
- Set Battery usage to **Unrestricted** on aggressive ROMs (Realme/Oppo and
  similar) so the system does not kill the foreground microphone service.

## Troubleshooting

- **No devices found**: make sure the app is running on the phone and both
  devices are on the same network. Check the firewall note above. Try
  `avahi-browse -rt _sawtplus._tcp`.
- **Device requires pairing**: enter the 6-digit code shown in the app. The
  code expires after 10 minutes and can change if the service restarts.
- **No sound in the browser monitor**: start the stream first, check the
  browser's audio permissions, and use headphones to avoid feedback.
- **Level too low**: raise the input level on the phone or the PC, not both;
  both are multipliers.
- **Stream stops in the background**: disable battery optimization for the app.
- **ADB not found**: install Android platform tools and re-check `adb devices`.
- **`sawt: command not found`**: add `~/.local/bin` to `PATH`.
- **The web page says it needs the local access token**: open it with `sawt web`
  (or use the URL printed by `sawt web --no-open`). The token lives in
  `~/.config/sawt-plus/api.token` with mode `0600`; the browser receives it
  once and keeps it in an HttpOnly cookie.

## Project layout

- `daemon/`: Rust daemon and CLI source, tests, and build notes.
- `web/`: dependency-free browser UI (`index.html`, `favicon.svg`), embedded
  into the daemon.
- `assets/icons/`: desktop icon PNGs (48/64/128/256/512 px).
- `app/`: Android app source (Java, Material 3).
- `packaging/`: Linux desktop entry and user-level installer files.
- `scripts/`: static build, packaging, UI checks, Android setup, and
  performance tools.

## Protocol

Audio is signed 16-bit PCM, 48 kHz, mono, in 20 ms frames over WebSocket: text
control messages and binary audio frames.

---

[Back to the main README](../README.en.md) · [الدليل العربي](advanced.ar.md)
