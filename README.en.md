<a id="top"></a>

<div align="center">
  <img src="assets/banner-en.svg" alt="Sawt+ — a microphone for your computer" width="100%">
  <p>Your phone, a microphone for your computer — over your local Wi-Fi network or a USB cable.</p>
  <h3 dir="ltr"><a href="README.md"><b>العربية</b></a> · <b>English</b></h3>
  <p dir="ltr">
    <img alt="Version 3.0.0" src="https://img.shields.io/badge/version-3.0.0-3daee9?style=for-the-badge">
    <img alt="License: GPLv3" src="https://img.shields.io/badge/license-GPLv3-8a5cd6?style=for-the-badge">
    <img alt="Android 5.0+" src="https://img.shields.io/badge/Android-5.0%2B-3ddc84?style=for-the-badge&logo=android&logoColor=white">
    <img alt="Linux x86_64" src="https://img.shields.io/badge/Linux-x86__64-ffbc00?style=for-the-badge&logo=linux&logoColor=black">
  </p>
  <p>
    <a href="#user-content-start"><b>Get started</b></a> ·
    <a href="#user-content-requirements"><b>Requirements</b></a> ·
    <a href="#user-content-usage"><b>Usage</b></a> ·
    <a href="#user-content-problems"><b>Common problems</b></a> ·
    <a href="#user-content-privacy"><b>Privacy</b></a> ·
    <a href="#user-content-devs"><b>Developers</b></a>
  </p>
</div>

> [!NOTE]
> This is a personal project built with the help of artificial intelligence. I am a programming beginner; I built it for my own use and then published it in the hope that it helps others. It is not a commercial product, and I do not provide official support for it.

---

<a id="what"></a>

## What is Sawt+?

Sawt+ turns an Android phone into a microphone for a Linux computer: it captures audio on the phone and sends it over your local Wi-Fi network or a USB cable, where it appears on the computer as an audio source named **Sawt+** (`sawt-plus`) that you can pick in any meeting or recording app.

**What you need:** an Android 5.0+ phone; an x86_64 Linux computer with PipeWire or PulseAudio and a web browser; and either a shared local Wi-Fi network (no cable or `adb` needed) or a USB cable with USB debugging enabled and `adb` installed (no shared network needed). Sawt+ needs no root, no account and no internet connection for audio.

---

<a id="start"></a>

## Installation and first use

### Install the phone app

Download the [direct app file](https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-plus.apk) (asset name `sawt-plus.apk`) and open it on the phone. Allow your browser or file manager to install from this source, and choose **Install anyway** if a warning appears. After installation, open the **Sawt+** app.

### Install the computer program

**Option 1 — ready-made package:** download `sawt-plus-linux-x86_64.tar.gz` from the [releases page](https://github.com/apot4711-web/sawt-plus/releases/latest) (or from a shared link you received), then extract it and run the installer from inside its folder:

```bash
tar xf sawt-plus-linux-x86_64.tar.gz
cd sawt-plus-linux-x86_64
./install.sh
```

The installer puts files under your home folder only, with no root or sudo, and does not enable autostart.

**Option 2 — single file from a terminal:** download the executable directly and install the applications-menu entry:

```bash
mkdir -p ~/.local/bin
curl -fL -o ~/.local/bin/sawt \
  https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-linux-amd64
chmod +x ~/.local/bin/sawt
~/.local/bin/sawt desktop install
```

If you see `sawt: command not found`, use `~/.local/bin/sawt` instead of `sawt`, or add `~/.local/bin` to `PATH`. The terminal is only needed for installation; after that, open **Sawt+** from the applications menu and no terminal is needed.

### Start the phone app

Open the **Sawt+** app and tap **Start service**, then allow the app to use the phone microphone and keep the service running.

### Open Sawt+ on the computer

Open **Sawt+** from the applications menu. The first open starts the computer service and opens the local page in your browser. You do not need a terminal after installation.

### Connect over Wi-Fi first

1. Connect the phone and computer to the same local Wi-Fi network. No cable or `adb` is needed for Wi-Fi.
2. On the local page, choose the phone from the device list.
3. Enter the 6-digit pairing code shown in the phone app (digits 0 to 9), then press **Pair**.
4. After the first pairing, the phone reconnects automatically next time.

### Connect with a USB cable

1. Enable USB debugging on the phone: **Settings → About phone → tap Build number 7 times → Developer options → USB debugging**.
2. Install `adb` on the computer if it is missing; see [Requirements and package commands](#user-content-requirements) below.
3. Connect the phone to the computer with a USB cable, and allow the computer on the phone when prompted.
4. No shared Wi-Fi network is needed for USB.

Sawt+ automatically prefers an authorized cable when it is plugged in, and automatically returns to a saved Wi-Fi network when the cable is unplugged. There is no transport-mode setting. If the phone app service is not running, open the app and tap **Start service**.

---

<a id="requirements"></a>

## Requirements and package commands

The microphone source needs PipeWire or PulseAudio with the `pactl` command, and USB needs `adb`. The commands below are documented; package names can vary between releases and distributions.

Audio packages (PipeWire/PulseAudio):

| Distribution | Install command |
| --- | --- |
| Fedora | `sudo dnf install pipewire pulseaudio-utils` |
| Debian / Ubuntu | `sudo apt install pipewire pipewire-pulse pulseaudio-utils` |
| Arch | `sudo pacman -S pipewire pipewire-pulse libpulse` |
| openSUSE | `sudo zypper install pipewire pipewire-pulseaudio pulseaudio-utils` |
| Alpine | `sudo apk add pipewire pipewire-pulse pulseaudio-utils` |

USB (`adb`):

| Distribution | Install command |
| --- | --- |
| Fedora | `sudo dnf install android-tools` |
| Debian / Ubuntu | `sudo apt install adb` |
| Arch | `sudo pacman -S android-tools` |
| openSUSE | `sudo zypper install android-tools` |
| Alpine | `sudo apk add android-tools-adb` |

`avahi-browse` is optional and helps discovery (usually in `avahi-tools` on Fedora and `avahi-utils` on Debian and Ubuntu).

---

<a id="usage"></a>

## How to use

- Open the local page in your browser, or use the **Sawt+** entry in the applications menu again to open it.
- On the page, choose the phone if needed, check the connection, adjust the input level, mute the phone microphone, or disconnect.
- In your meeting or recording app (such as Zoom, Meet or any other app), choose the audio source **Sawt+** (`sawt-plus`).
- Adjust the level in only one place (phone or computer), because the two levels multiply. You can mute from the interface.
- Closing the browser page does not stop the service. To stop it, use the Stop button in the interface (the power button) or stop the service in the phone app.
- The **Start with computer** option in settings is off by default; you can turn it on if you want.

---

<a id="problems"></a>

## Common problems

| Problem | What to try |
| --- | --- |
| The phone is not listed on the page | Make sure the phone and computer are on the same local Wi-Fi network, allow port 8765 through the firewall, then press **Scan network** or reopen the page. |
| No `sawt-plus` source | Make sure PipeWire or PulseAudio is running, and choose **Sawt+** as the default source in your system sound settings. |
| Pairing code rejected or expired | Tap **New code** in the phone app and enter the new code. |
| Audio stutters | Move closer to the router, try a 5 GHz network if possible, or use a USB cable. |
| The phone is not seen over USB | Enable USB debugging, authorize the computer on the phone, and check `adb devices`. |
| The page asks for the local access token | Open Sawt+ from the applications menu, or run `sawt web` in a terminal. |
| `sawt: command not found` (terminal users only) | Add `~/.local/bin` to `PATH` or use `~/.local/bin/sawt`. |

More detail in the [advanced user guide](docs/advanced.md).

---

<a id="privacy"></a>

## Privacy and security

- No account and no cloud, and no internet connection is needed to carry audio.
- Audio stays on your local network or on the USB cable.
- Wi-Fi is encrypted with TLS and a pinned phone certificate, and the pairing code guards the connection.
- USB uses ADB authorized from the phone.
- The project is open source under GPLv3.

---

## Current support

Sawt+ currently works on Linux x86_64 and Android 5.0+. Windows is coming later. macOS and Linux ARM64 are not supported yet.

---

## Terminal commands (optional)

This section is only for people who use a terminal. People who installed the Sawt+ app can ignore it and open the program from the applications menu.

The installer puts the `sawt` command at `~/.local/bin/sawt`. You may need to open a new terminal or log out and back in for `sawt` to work on `PATH`, or use the full path `~/.local/bin/sawt`.

- `sawt web`: opens the local interface in your browser (starts the service if needed).
- `sawt status`: shows streaming and device status.
- `sawt doctor`: checks computer requirements such as PipeWire or PulseAudio, `adb` and the browser.
- `sawt disconnect`: stops streaming.
- `sawt shutdown`: stops the computer service.
- `sawt autostart on|off|status`: start with the computer: enable, disable or show status; it is off by default.
- `sawt desktop install`: installs the Sawt+ entry in the applications menu.
- `sawt help`: shows all commands.

More detail: [advanced user guide](docs/advanced.md).

---

<a id="devs"></a>

## For developers

This section is for developers only. Other users do not need it.

### Build the Rust daemon from source

```bash
cd daemon
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
cargo build --release --offline
```

### Static Linux package

`scripts/build-linux-static.sh` builds a fully static x86_64 Linux executable (musl with static mbedTLS 3.6.8). It needs the approved local `.toolchain/` sources with pinned SHA-256 checksums (mbedTLS 3.6.8 and rust-std 1.100.0 for the musl target) and system-installed `musl-gcc` and `cmake`. Then `scripts/package-linux.sh` produces `dist/linux/sawt-plus-linux-x86_64.tar.gz`. Neither script downloads anything.

```bash
./scripts/build-linux-static.sh
./scripts/package-linux.sh
```

### Android build

Use `source .toolchain/env.sh` or set `JAVA_HOME` and `ANDROID_HOME`, then:

```bash
./gradlew :app:assembleDebug
./gradlew :app:assembleRelease
scripts/check-android-ui.sh
python3 scripts/check-material3-web.py
```

The release build is unsigned unless a keystore signing config exists; the debug build uses the debug key. `scripts/setup-android.sh` downloads JDK 17 and the Android SDK into `.toolchain/` only after your approval if they are missing.

### Notes and license

- Detailed notes are in [daemon/README.md](daemon/README.md).
- License: GPLv3, see [LICENSE](LICENSE).
- Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md): mbedTLS 3.6.8 under Apache-2.0 OR GPL-2.0-or-later, with the license text in [docs/licenses/mbedTLS-LICENSE](docs/licenses/mbedTLS-LICENSE).
- Thanks to the original project [gdzx/audiosource](https://github.com/gdzx/audiosource) and to [sndcpy](https://github.com/rom1v/sndcpy) for the early audio-routing approach.
- Repository on [GitHub](https://github.com/apot4711-web/sawt-plus).
