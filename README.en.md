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
    <img alt="Windows x86_64 (release candidate, pending validation)" src="https://img.shields.io/badge/Windows-x86__64%20RC-0078d4?style=for-the-badge&logo=windows&logoColor=white">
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

Sawt+ turns an Android phone into a microphone for a Linux or Windows computer: it captures audio on the phone and sends it over your local Wi-Fi network or a USB cable, where it appears on the computer as an audio source named **Sawt+** (`sawt-plus`) on Linux or through **CABLE Output** on Windows, which you can pick in any meeting or recording app. Linux x86_64 is tested and supported. Windows x86_64 is included in this release candidate and awaits owner validation on real Windows or a VM before release; it has not been tested on real Windows yet.

**What you need:** an Android 5.0+ phone and an x86_64 Linux or Windows computer with a web browser. On Linux, the computer needs PipeWire or PulseAudio. On Windows, audio output requires **VB-CABLE** (donationware from VB-Audio), and **Android Platform-Tools** (`adb`) is only needed for USB. Wi-Fi works without `adb` and without an internet connection; the installer's optional requirements download uses the internet only if you proceed from the Requirements page with the options you want left selected. Then you need either a shared local Wi-Fi network (no cable or `adb` needed) or a USB cable with USB debugging enabled and `adb` installed (no shared network needed). On Windows, without VB-CABLE there is no audio output (Sawt+ shows a clear message and does not crash; pairing and Wi-Fi still work). Sawt+ needs no root, no account and no internet connection for audio.

---

<a id="start"></a>

## Installation and first use

### Install the phone app

Download the [direct app file](https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-plus.apk) (asset name `sawt-plus.apk`) and open it on the phone. Allow your browser or file manager to install from this source, and choose **Install anyway** if a warning appears. After installation, open the **Sawt+** app.

### Install the computer program (Windows — release candidate)

Windows x86_64 support is included in this release candidate on branch `windows-rust`. It has **not** been tested on real Windows or a VM yet; the owner will validate it on real Windows/a VM before release. The Windows files `sawt-plus-windows-x86_64-setup.exe` and `sawt-plus-windows-x86_64-portable.zip` will be attached to the release after that validation. The installer is unsigned, so SmartScreen may warn "Unknown publisher": choose **More info → Run anyway**. No Sawt+ file has an Authenticode signature.

1. Run `sawt-plus-windows-x86_64-setup.exe` (no terminal needed). Sawt+ installs per-user into `%LOCALAPPDATA%\Programs\SawtPlus` with **no administrator rights**, adds a **Sawt+** Start menu entry (which runs `sawt-launch.exe` and opens the UI, starting the daemon if needed) and does **not** enable autostart. There is no desktop shortcut on Windows.
2. On the **Requirements** page you can optionally download the requirements from official sources (the two options are pre-checked by default when missing and you can untick them; no download starts until you press Next, and Platform-Tools requires ticking the Android SDK Terms acceptance first): **Platform-Tools** from Google (needed only for USB; USB debugging grants broad permissions) or **VB-CABLE** from VB-Audio (needed for audio output; donationware, Sawt+ is not affiliated). The download contacts Google/VB-Audio servers and reveals your IP address to them. Sawt+ never bundles or redistributes these files. VB-CABLE's own installer shows a visible Windows UAC administrator prompt (Sawt+ never elevates silently); Windows may require a reboot after installing it.
3. If a download fails, the failure page explains the reason and offers **Manual Installation** (official page link), **Check and complete** (retries only still-missing items) and **Continue installation** (installs Sawt+ anyway). Manual links and steps are also in the Windows requirements section below.
4. The portable alternative `sawt-plus-windows-x86_64-portable.zip` needs no installer: unzip it and run `sawt-launch.exe` or `sawt.exe` from the folder. It contains an internal `SHA256SUMS` for verification.

Settings, logs, token and lock live in `%LOCALAPPDATA%\sawt-plus` on Windows. Uninstall asks whether to keep or delete settings/pairings.

### Install the computer program (Linux)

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

On Linux open **Sawt+** from the applications menu; on Windows open **Sawt+ (صوت+)** from the Start menu. The first open starts the computer service and opens the local page in your browser. You do not need a terminal after installation.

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

### Windows requirements (no package manager commands)

- **VB-CABLE** from VB-Audio is required for any audio output: Sawt+ writes to **CABLE Input**, and meeting/recording apps record from or select **CABLE Output**. It is donationware; donations are optional at <https://shop.vb-audio.com/en/win-apps/11-vb-cable.html>. Sawt+ is not affiliated with VB-Audio. Official page: <https://vb-audio.com/Cable/>. Download and run its installer as administrator, then **reboot Windows** if asked so CABLE Input/CABLE Output appear. Without VB-CABLE there is no audio output; Sawt+ shows a clear message, does not crash, and pairing/Wi-Fi still work.
- **USB only — Android Platform-Tools (`adb`):** official page <https://developer.android.com/tools/releases/platform-tools>, fixed Windows ZIP <https://dl.google.com/android/repository/platform-tools-latest-windows.zip> (subject to the [Android SDK Terms](https://developer.android.com/studio/terms)). Unzip it and either put it on `PATH` or copy `adb.exe`, `AdbWinApi.dll` and `AdbWinUsbApi.dll` into `%LOCALAPPDATA%\Programs\SawtPlus`. Enable USB debugging on the phone and accept the computer's prompt. Missing `adb`, an unauthorized phone or disabled USB debugging produce clear Arabic messages; adb windows run hidden.
- **Wi-Fi only** needs neither `adb` nor an internet connection. Windows Firewall port 8765: allow **Sawt+** or TCP port 8765 manually in Windows Firewall settings (Sawt+ never changes firewall rules automatically). If discovery is blocked, use `sawt.exe pair IP:8765 CODE` from a terminal as a fallback.
- The installer downloads Platform-Tools/VB-CABLE only after explicit consent from official sources; this discloses your IP address to Google/VB-Audio and never redistributes their files.

### Linux requirements

On Linux the microphone source needs PipeWire or PulseAudio with the `pactl` command, and USB needs `adb`. The commands below are documented; package names can vary between releases and distributions.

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

- Open the local page in your browser, or use the **Sawt+** entry in the applications menu on Linux / **Sawt+ (صوت+)** Start menu entry on Windows to open it.
- On the page, choose the phone if needed, check the connection, adjust the input level, mute the phone microphone, or disconnect.
- In your meeting or recording app (such as Zoom, Meet or any other app), choose the audio source **Sawt+** (`sawt-plus`) on Linux, or **CABLE Output** on Windows, as the microphone.
- Adjust the level in only one place (phone or computer), because the two levels multiply. You can mute from the interface.
- Closing the browser page does not stop the service and no browser opens at login. To stop it, use the Stop button in the interface (the power button) or stop the service in the phone app.
- The **Start with computer** option in settings is off by default; you can turn it on if you want. On Windows it is an opt-in per-user Registry Run value `Sawt+` (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`) running `"sawt-launch.exe" autostart`, with no admin service and no browser at login.

---

<a id="problems"></a>

## Common problems

| Problem | What to try |
| --- | --- |
| The phone is not listed on the page | Make sure the phone and computer are on the same local Wi-Fi network, allow port 8765 through the firewall, then press **Scan network** or reopen the page. On Windows, allow Sawt+ or TCP port 8765 manually in Windows Firewall, or try `sawt.exe pair IP:8765 CODE`. |
| No `sawt-plus` source (Linux) | Make sure PipeWire or PulseAudio is running, and choose **Sawt+** as the default source in your system sound settings. |
| No audio or VB-CABLE/CABLE Input missing (Windows) | Install VB-CABLE from VB-Audio, reboot Windows if asked after installation, and choose **CABLE Output** in the meeting/recording app; see the Windows requirements section. |
| Pairing code rejected or expired | Tap **New code** in the phone app and enter the new code. |
| Audio stutters | Move closer to the router, try a 5 GHz network if possible, or use a USB cable. |
| The phone is not seen over USB | Enable USB debugging, authorize the computer on the phone, and check `adb devices`. On Windows, if adb is missing, unauthorized or USB debugging is off, Sawt+ shows a clear Arabic message; adb windows run hidden. |
| The page asks for the local access token | Open Sawt+ from the applications menu/Start menu, or run `sawt web` (`sawt.exe web` on Windows) in a terminal. |
| `sawt: command not found` (terminal users only) | Add `~/.local/bin` to `PATH` or use `~/.local/bin/sawt`. |
| Windows shows "Unknown publisher" (SmartScreen) | The binaries/installer are unsigned; choose **More info → Run anyway**. |
| Where are Windows settings and logs? | `%LOCALAPPDATA%\sawt-plus` (`config.toml`, `api.token`, `daemon.log`, `daemon.lock`). |

More detail in the [advanced user guide](docs/advanced.md).

---

<a id="privacy"></a>

## Privacy and security

- No account and no cloud, and no internet connection is needed to carry audio.
- Audio stays on your local network or on the USB cable.
- Wi-Fi is encrypted with TLS and a pinned phone certificate, and the pairing code guards the connection.
- USB uses ADB authorized from the phone.
- The Windows installer downloads Platform-Tools/VB-CABLE only after explicit consent from official Google/VB-Audio sources (disclosing your IP address to those hosts); it never bundles or redistributes them, and VB-CABLE is donationware from VB-Audio with no affiliation to Sawt+.
- The project is open source under GPLv3.

---

## Current support

Sawt+ works on **Linux x86_64** and Android 5.0+. **Windows x86_64** is included in this release candidate and awaits owner validation on real Windows or a VM before release; it has not been tested on real Windows yet. Windows ARM64 is not built and not supported for now. macOS and Linux ARM64 are not supported.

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

**Windows terminal commands (optional):** run `sawt.exe` from the install folder (`%LOCALAPPDATA%\Programs\SawtPlus`) or from the extracted portable folder. Settings/logs live in `%LOCALAPPDATA%\sawt-plus` (`config.toml`, `api.token`, `daemon.log`, `daemon.lock`).

- `sawt.exe web`: opens the local interface (starts the daemon if needed).
- `sawt.exe status`: shows streaming and device status.
- `sawt.exe doctor`: checks Windows requirements (VB-CABLE, Platform-Tools/adb, firewall, autostart, daemon).
- `sawt.exe disconnect`: stops streaming.
- `sawt.exe shutdown`: stops the computer service.
- `sawt.exe autostart on|off|status`: opt-in Start with Windows via the per-user HKCU Run value `Sawt+`; off by default.
- `sawt.exe pair IP:8765 CODE`: manual Wi-Fi pairing fallback.
- `sawt.exe help`: shows all commands.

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

### Windows cross-build (from Linux)

`scripts/build-windows.sh` builds the Windows x86_64 release binaries (`sawt.exe`, `sawt-launch.exe`) and `scripts/package-windows.sh` produces `dist/windows/sawt-plus-windows-x86_64-setup.exe`, `dist/windows/sawt-plus-windows-x86_64-portable.zip` and `dist/windows/SHA256SUMS`. Neither script downloads anything. From Fedora Linux it needs the system packages `mingw64-gcc`, `mingw32-nsis`, `rust-std-static-x86_64-pc-windows-gnu`, `cmake` and `make`, plus the approved local mbedTLS 3.6.8 source tarball `.toolchain/src/mbedtls-3.6.8.tar.bz2` (SHA-256 `bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b`, extracted as `.toolchain/src/mbedtls-3.6.8`). The scripts build static mbedTLS for mingw and run `cargo --offline --release --target x86_64-pc-windows-gnu`.

```bash
./scripts/build-windows.sh
./scripts/package-windows.sh
```

Validation status: Linux tests/checkers and a partial Wine smoke test only. Real Windows/VM validation is still pending (installer custom pages, WASAPI/VB-CABLE audio, UAC, firewall, device change, service restart, etc.); Windows is included in this release candidate and awaits owner validation before release. The web checker passes 58/58 checks and `cargo test --offline` reports 221 passed plus 8 ignored.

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
- Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md): mbedTLS 3.6.8 under Apache-2.0 OR GPL-2.0-or-later (Linux and Windows builds), with the license text in [docs/licenses/mbedTLS-LICENSE](docs/licenses/mbedTLS-LICENSE); the NSIS installer runtime license is in [docs/licenses/NSIS-LICENSE.txt](docs/licenses/NSIS-LICENSE.txt).
- Thanks to the original project [gdzx/audiosource](https://github.com/gdzx/audiosource) and to [sndcpy](https://github.com/rom1v/sndcpy) for the early audio-routing approach.
- Repository on [GitHub](https://github.com/apot4711-web/sawt-plus).
