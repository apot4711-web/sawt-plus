<a id="top"></a>

<div align="center">
  <img src="assets/banner-en.svg" alt="Sawt+ — your phone, a microphone for your computer" width="100%">
  <h3>Your phone, a microphone for your computer.</h3>
  <p>
Sawt+ turns an Android phone into a microphone for a Linux computer, over your local Wi-Fi network or a USB cable. No account, no cloud, no extra setup.
  </p>
  <p dir="ltr"><b>English</b> · <a href="README.md">العربية</a></p>
  <p dir="ltr">
    <a href="https://github.com/apot4711-web/sawt-plus/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/apot4711-web/sawt-plus?style=for-the-badge&color=3daee9&label=release"></a>
    <img alt="License: GPLv3" src="https://img.shields.io/badge/license-GPLv3-8a5cd6?style=for-the-badge">
    <img alt="Android 5.0+" src="https://img.shields.io/badge/Android-5.0%2B-3ddc84?style=for-the-badge&logo=android&logoColor=white">
    <img alt="Linux" src="https://img.shields.io/badge/Linux-PipeWire-ffbc00?style=for-the-badge&logo=linux&logoColor=black">
    <img alt="Wi-Fi" src="https://img.shields.io/badge/transport-Wi--Fi-1d99f3?style=for-the-badge&logo=wifi&logoColor=white">
    <img alt="USB" src="https://img.shields.io/badge/transport-USB%2FADB-3ddc84?style=for-the-badge&logo=usb&logoColor=white">
  </p>
  <p>
    <a href="#user-content-start"><b>Get started</b></a> ·
    <a href="#user-content-what"><b>What is Sawt+?</b></a> ·
    <a href="#user-content-features"><b>Features</b></a> ·
    <a href="#user-content-how"><b>How it works</b></a> ·
    <a href="#user-content-controls"><b>Control</b></a> ·
    <a href="#user-content-faq"><b>FAQ</b></a> ·
    <a href="#user-content-advanced"><b>Advanced</b></a>
  </p>
</div>

> [!NOTE]
> This is a personal project built with the help of artificial intelligence. I am a programming beginner and built it for my own use before publishing it in the hope that it helps others. It is not a commercial product, and no official support is provided.

---

<a id="start"></a>

## Get started in a minute

**You need:** Linux with PipeWire or PulseAudio, an Android 5.0+ phone, and one Wi-Fi network (or just a USB cable).

1. **Install the app.** Download [`sawt-plus.apk`](https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-plus.apk) and open it; allow your browser or file manager to install it, and choose **Install anyway** if a warning appears.

2. **Install the computer program.** In a terminal:

   ```bash
   mkdir -p ~/.local/bin
   curl -fL -o ~/.local/bin/sawt \
     https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-linux-amd64
   chmod +x ~/.local/bin/sawt
   ~/.local/bin/sawt version
   ```

If you get `sawt: command not found`, add `~/.local/bin` to your `PATH` (the command is in the [advanced guide](docs/advanced.md)).

3. **Start the program.** `sawt web` starts the daemon and opens the local page at `http://127.0.0.1:8787`.

4. **Pair the phone.** Open the app and tap **Start service** (grant the microphone permission on the first run), then pick the phone on the page and enter the 6-digit code.

5. **Pick the source.** Choose **Sawt+** (`sawt-plus`) in your audio settings or meeting app.

> [!TIP]
> After the first pairing, connections happen automatically. The single executable is all you need; no extra packages are required on the computer.

> [!NOTE]
> **About USB:** the cable needs no shared network and no prior Wi-Fi pairing. Enable USB debugging on the phone, authorize the computer, then run `sawt adb run` or pick the device tagged `USB/ADB`. The pairing code is still required only for connections from another app on the phone.

> [!IMPORTANT]
> **If you are updating from 2.0.2 or older:** update the phone app and the computer program together — old and new versions cannot talk to each other. If pairing is rejected after the update, tap **New code** in the app and try again.

<p align="center"><img src="assets/media/hero-en.png" alt="Sawt+ on the phone — light and dark" width="360"></p>

---

<a id="requirements"></a>

## Requirements and packages

**Wi-Fi needs nothing extra on the computer** beyond a browser opener (for example `xdg-utils`). **USB/ADB** needs `adb` (Android platform-tools), USB debugging enabled on the phone, and udev permissions for the phone if your distribution needs them. The virtual microphone source needs **PipeWire or PulseAudio with `pactl`** (usually in `pulseaudio-utils`). `avahi-browse` is optional (a fallback for mDNS discovery).

Verified package commands (Debian/Ubuntu, Arch, openSUSE and Alpine commands are documented; container runtime tests for those distributions are deferred — see the support matrix):

| Distribution | Install command |
| --- | --- |
| Fedora | `sudo dnf install android-tools pulseaudio-utils pipewire` |
| Debian / Ubuntu | `sudo apt install adb pipewire pipewire-pulse pulseaudio-utils` |
| Arch | `sudo pacman -S android-tools pipewire pipewire-pulse libpulse` |
| openSUSE | `sudo zypper install android-tools pipewire pipewire-pulseaudio pulseaudio-utils` |
| Alpine | `sudo apk add android-tools-adb pipewire pipewire-pulse pulseaudio-utils` |

Run `sawt doctor` to audit `pactl`/PipeWire/PulseAudio, `adb`, `avahi-browse`, the browser opener and the detected distribution. `sawt doctor --json` keeps its 9-check schema; missing dependencies include an actionable install hint, and the local web UI (`GET /api/host`, authenticated, read-only) shows the same host/phone state to the USB/ADB alert.

### Local static tarball (pre-release, x86_64 only)

The Rust daemon can be built as a fully static x86_64 Linux binary (musl libc + static mbedTLS 3.6.8; no dynamic interpreter or `NEEDED` libraries). `scripts/build-linux-static.sh` reproduces the build from the approved local `.toolchain/` sources (system `musl-gcc`); `scripts/package-linux.sh` creates `dist/linux/sawt-plus-linux-x86_64.tar.gz` with a user-level `install.sh`/`uninstall.sh`, one `.desktop` entry, icons, `SHA256SUMS`, GPLv3 `LICENSE`, and mbedTLS license/notices. It installs under the user's home only (no root, no sudo, autostart not enabled).

This tarball is a **local pre-release artifact, not a published release**. The published **2.3.2** release binaries (including `sawt-linux-amd64`) remain Go builds. ARM64/aarch64 is **deferred** and is not present in the tarball (no placeholder binary).

### Support matrix and evidence status

| Distribution / family | libc family | Init | Evidence status |
| --- | --- | --- | --- |
| Fedora (current host, Fedora 45) | glibc | systemd | Static x86_64 musl binary built and verified on this Fedora glibc host (static link proof, `version`, `doctor`, `status`, web UI root/API with temporary cookie, isolated simulated audio); glibc host tests/fmt/clippy green; systemd user detection and rendered unit/XDG entries verified read-only in isolated temp XDG/HOME; real service untouched |
| Debian / Ubuntu family | glibc | systemd (and alternatives) | Package commands documented; distro container runtime test deferred by user decision |
| Arch / Manjaro / Artix | glibc | systemd; Artix may use OpenRC/runit/s6/dinit | Package commands documented; distro container runtime test deferred; OpenRC/dinit environment proof deferred |
| openSUSE | glibc | systemd | Package commands documented; distro container runtime test deferred |
| Alpine | musl | OpenRC | Static x86_64 binary is built against musl and intended to run there, but Alpine runtime test was **not run** (no containers by user decision); OpenRC actual environment proof deferred; rendered OpenRC unit is unit-tested |
| Gentoo / Chimera / Void / Devuan (alternatives) | glibc or musl | OpenRC, dinit, runit, s6, SysVinit | Autostart detection supports systemd/OpenRC(PAM)/dinit/XDG with manual lines for runit/s6/SysVinit; actual environment proof deferred; systemd detection/render verified read-only |
| ARM64 / aarch64 | — | — | **Deferred by user decision**: no cross-build, no qemu-user test, no binary in the tarball |

The static x86_64 binary was run on the current Fedora host; it was not tested inside distribution containers or on ARM64. No claim is made for those unverified combinations.

### Autostart (opt-in, one layer)

Autostart is opt-in and **off by default**; installing the app, binary or tarball never enables it. `sawt autostart on` enables exactly one detected layer and never two: **systemd user manager** (common), **OpenRC user services** only with `pam_openrc`, **dinit user instance**, then **XDG autostart** fallback (skipped on Hyprland/sway/i3/river), and finally a **manual** startup line. OpenRC, dinit, runit, s6 and SysVinit are alternatives in distributions such as Gentoo, Alpine, Artix, Chimera, Void and Devuan. Ready-to-copy manual lines/steps for runit, s6 and SysVinit are in the [Rust daemon notes](experiments/rust-daemon/README.md). Rendered systemd/OpenRC/dinit/XDG files start only the daemon (`daemon`, never `web`) so login/session start never opens a browser. Systemd detection/render is verified; actual OpenRC/dinit environment proofs are deferred.

### One desktop entry and closing the page

New installs create **one** visible desktop entry (`sawt-plus.desktop`, `Name=Sawt+`, `Name[ar]=صوت+`, icon `sawt-plus`) with five hicolor icon sizes and right-click actions: **Open interface**, **Stop service**, and **Status / doctor**. The main click/Open action starts the daemon only if it is not already running and then opens the web UI; the single-instance daemon lock guarantees that launching it twice keeps one daemon and never starts a second service instance. Autostart entries start the daemon only (no browser). Old two-entry installs are migrated by removing `sawt-plus-start.desktop` / `sawt-plus-ui.desktop` **only when their content is recognized as Sawt+ entries**; unrelated user files are never deleted.

Closing the page does not stop the audio capture; use the Stop button in the UI (or `sawt shutdown`) to stop the service.

> **إغلاق الصفحة لا يوقف لاقط الصوت؛ للإيقاف استخدم زر الإيقاف هنا**

---

<a id="what"></a>

## What is Sawt+?

Sawt+ turns an Android phone into a microphone for a Linux computer. The phone captures audio and streams it over your local Wi-Fi or a USB cable to a small daemon on the computer, which exposes it as a `sawt-plus` audio source you can pick in any meeting or recording app.

It is built on [`gdzx/audiosource`](https://github.com/gdzx/audiosource) and adds one automatic transport policy (USB/ADB first when an authorized cable is present, falling back to a saved Wi-Fi pairing when unplugged), pairing, discovery, input-level control and a Material 3 Android app. It is a separate project and does not replace the original app.

---

<a id="features"></a>

## Features

- **Encrypted local Wi-Fi:** TLS with a pinned certificate; audio stays on your network.
- **Automatic USB/ADB priority:** the cable needs no shared network or prior pairing, connects automatically when plugged in, and falls back to saved Wi-Fi when unplugged.
- **Pair once:** a 6-digit code, then automatic connections.
- **Full control:** from the phone, the terminal or a local web page.
- **Arabic and English** with full RTL support.
- **Open source:** GPLv3, free and open forever.

---

<a id="how"></a>

## How it works

The phone captures audio and streams it over Wi-Fi or USB. The daemon receives it and exposes it as a PipeWire or PulseAudio source named `sawt-plus`.

```text
Phone microphone
      |
      |  Wi-Fi / USB (WebSocket) - PCM 48 kHz
      v
Sawt+ daemon on Linux
      |
      |  PipeWire / PulseAudio
      v
Source: sawt-plus
      |
      v
Meeting and recording apps
```

---

<a id="controls"></a>

## Control

- **Phone:** start/stop the service, input level, and a new pairing code.
- **Terminal:** `sawt status`, `sawt connect`, `sawt web`, `sawt disconnect`, `sawt doctor`.
- **Web page:** status, devices and input level — optional, local, no Node.js.

<p align="center"><img src="assets/media/web-ui-en.png" alt="Sawt+ local web page — light and dark" width="88%"></p>

---

<a id="troubleshooting"></a>

## Common problems

| Problem | What to try |
| --- | --- |
| The phone is not listed | Make sure both devices are on the same network and allow port `8765` through the firewall |
| `sawt-plus` is not a source | Make sure PipeWire or PulseAudio is running, then restart the program |
| Pairing code rejected | Tap **New code** in the app, then enter the new code |
| Audio stutters | Move closer to the router, or use a 5 GHz network if possible |
| USB does not see the phone | Check `adb devices`; enable USB debugging and authorize the computer |

More detail in the [advanced guide](docs/advanced.md).

---

<a id="faq"></a>

## FAQ

<details>
<summary><b>Does Sawt+ need the internet?</b></summary>
<br>
No. It runs entirely on your local network and never sends audio to an outside service.
</details>

<details>
<summary><b>Does the cable work without Wi-Fi?</b></summary>
<br>
Yes. Sawt+ automatically uses an authorized USB/ADB cable when present and falls back to a saved Wi-Fi pairing when the cable is unplugged. The cable needs no shared network and no prior Wi-Fi pairing: enable USB debugging on the phone, authorize the computer, and plug the cable in. The pairing code still guards the socket against other apps on the phone, and is only needed for that.
</details>

<details>
<summary><b>Does it work on Windows or macOS?</b></summary>
<br>
The computer program is Linux only. The phone app runs on Android 5.0 or newer.
</details>

<details>
<summary><b>Does the phone need root?</b></summary>
<br>
No. Granting the microphone permission on first run is enough.
</details>

<details>
<summary><b>Does it work with any app?</b></summary>
<br>
Yes. Any app that can pick a PipeWire or PulseAudio source will see `sawt-plus`.
</details>

---

<a id="advanced"></a>

## Advanced

The [advanced guide](docs/advanced.md) covers manual installation, the firewall, USB/ADB, SHA-256 verification, desktop shortcuts (`sawt desktop`) and starting with the computer (`sawt autostart`).

---

<a id="credits"></a>

## Credits

- Original project: [`gdzx/audiosource`](https://github.com/gdzx/audiosource).
- [sndcpy](https://github.com/rom1v/sndcpy) for the early audio-routing approach.

## License

GPLv3. See [LICENSE](LICENSE).

---

<div align="center">
  <p>Sawt+ — an open-source wireless microphone for your Linux computer.</p>
  <p><a href="#user-content-top">Back to top</a></p>
</div>
