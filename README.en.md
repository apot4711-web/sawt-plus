<a id="top"></a>

<div align="center">
  <img src="assets/banner-en.svg" alt="Sawt+ — a microphone for your computer" width="100%">
  <h3>Your phone, a microphone for your computer.</h3>
  <p>Sawt+ turns an Android phone into a microphone for a Linux computer over your local Wi-Fi network or a USB cable.</p>
  <p dir="ltr"><b>English</b> · <a href="README.md">العربية</a></p>
</div>

## What you need

- An Android 5.0+ phone.
- An x86_64 Linux computer with PipeWire or PulseAudio.
- A web browser on the computer.
- For Wi-Fi: the phone and computer on the same local Wi-Fi network; no cable or adb needed.
- For a USB cable: USB debugging enabled on the phone and `adb` installed on the computer; no shared network needed.

The phone app needs no root and no account, and needs no internet connection for audio.

---

## Installation and first use

1. **Install the phone app.** Open the [latest release page](https://github.com/apot4711-web/sawt-plus/releases/latest) and download the phone APK. When you open it, allow your browser or file manager to install from this source, and choose **Install anyway** if a warning appears.

2. **Install the computer program.** Download `sawt-plus-linux-x86_64.tar.gz` from the [releases page](https://github.com/apot4711-web/sawt-plus/releases/latest) (or from wherever the owner shares the package), then extract it, enter its folder and run the installer:

   ```bash
   tar xf sawt-plus-linux-x86_64.tar.gz
   cd sawt-plus-linux-x86_64
   ./install.sh
   ```

   The installer installs under your home folder only, with no root or sudo, and does not enable autostart.

   If the tarball is not on the releases page yet, the new Rust release has not been published yet (publication is pending the owner's decision). People who can build from source can produce the package by following the developer section below.

3. **Start the phone app.** Open the **Sawt+** app and tap **Start service**, allow microphone permission, and keep the service running in the background.

4. **Open Sawt+ on the computer.** Open **Sawt+** from the applications menu. No terminal is needed. The first open starts the computer service and opens the local page in your browser. People who installed the app do not need any terminal commands.

### Extra requirements and package commands

The default microphone source needs PipeWire or PulseAudio with the `pactl` command, and USB needs `adb`. Documented install commands:

| Distribution | Install command |
| --- | --- |
| Fedora | `sudo dnf install android-tools pulseaudio-utils pipewire` |
| Debian / Ubuntu | `sudo apt install adb pipewire pipewire-pulse pulseaudio-utils` |
| Arch | `sudo pacman -S android-tools pipewire pipewire-pulse libpulse` |
| openSUSE | `sudo zypper install android-tools pipewire pipewire-pulseaudio pulseaudio-utils` |
| Alpine | `sudo apk add android-tools-adb pipewire pipewire-pulse pulseaudio-utils` |

Package names can vary between releases and distributions. These commands are documented, but runtime tests inside distribution containers have not been run yet. `avahi-browse` is optional and helps discovery (usually in `avahi-tools` on Fedora and `avahi-utils` on Debian and Ubuntu).

### Connect over Wi-Fi (first choice)

1. Connect the phone and computer to the same local Wi-Fi network.
2. On the local page, choose the phone from the device list. If it does not appear, press **Scan network**.
3. Enter the 6-digit pairing code shown in the phone app (digits 0 to 9), then press **Pair**.
4. After the first pairing, the phone reconnects automatically next time.

### Connect with a USB cable

1. Enable USB debugging on the phone: Settings, then About phone, then tap Build number 7 times, then Developer options, then USB debugging.
2. Install `adb` on the computer if it is missing (see the package commands table above).
3. Connect the phone to the computer with a USB cable, and allow the computer on the phone when prompted.
4. No shared Wi-Fi network is needed for USB.

Sawt+ automatically prefers an authorized cable when it is plugged in, and automatically returns to a saved Wi-Fi network when the cable is unplugged. There is no transport-mode setting to choose. If the phone app service is not running, open the app and tap **Start service**.

---

## How to use

- Open the local page in your browser, or use the **Sawt+** entry in the applications menu again to open it.
- On the page, choose the phone if needed, check the connection, adjust the input level, mute the phone microphone, or disconnect.
- In your meeting or recording app (such as Zoom, Meet or any other app), choose the audio source **Sawt+** (`sawt-plus`).
- Adjust the level in only one place (phone or computer), because the two levels multiply. You can mute from the interface.
- Closing the browser page does not stop the service. To stop it, use the Stop button in the interface (the power button) or stop the service in the phone app.
- The **Start with computer** option in settings is off by default; you can turn it on if you want.

---

## Common problems

| Problem | What to try |
| --- | --- |
| The phone is not listed on the page | Make sure the phone and computer are on the same local Wi-Fi network, allow port 8765 through the firewall, then press **Scan network** or reopen the page. |
| No `sawt-plus` source | Make sure PipeWire or PulseAudio is running, and choose **Sawt+** as the default source in your system sound settings. |
| Pairing code rejected or expired | Tap **New code** in the phone app and enter the new code. |
| Audio stutters | Move closer to the router, try a 5 GHz network if possible, or use a USB cable. |
| The phone is not seen over USB | Enable USB debugging, authorize the computer on the phone, and check `adb devices`. |
| The page asks for the local access token | Open Sawt+ from the applications menu, or run `sawt web` in a terminal. |
| `sawt: command not found` (terminal users only) | Add `~/.local/bin` to PATH. |

More detail in the [advanced user guide](docs/advanced.md).

---

## Privacy and security

- No account and no cloud, and no internet connection is needed to carry audio.
- Audio stays on your local network or on the USB cable.
- Wi-Fi is encrypted with TLS and a pinned phone certificate, and the pairing code guards the connection.
- USB uses ADB authorized from the phone.
- The project is open source under GPLv3.

---

## Current support

| Platform | Status |
| --- | --- |
| Linux x86_64 | Supported and ready: the Rust 3.0.0 candidate is verified on the current Fedora host and is not published yet. The latest published GitHub release is still 2.3.2 until the owner publishes a new release. |
| Android 5.0+ | Supported. |
| Windows | Coming later, not ready and not tested in this version. |
| macOS | Not supported. |
| Linux ARM64 | Not built yet (deferred). |
| Other Linux distributions | Package commands are documented, but runtime tests inside distribution containers have not been run. |

Cable and Wi-Fi behavior has been tested on the current hardware only. Moving-phone behavior, absolute latency and battery drain are not claimed to be tested.

---

## Terminal commands (optional)

This section is only for people who use a terminal. People who installed the Sawt+ app can ignore it and open the program from the applications menu.

The installer puts the `sawt` command at `~/.local/bin/sawt`. You may need to log out and back in, or open a new terminal, for `sawt` to work on PATH.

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

<a id="developers"></a>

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

`scripts/build-linux-static.sh` builds a fully static x86_64 Linux executable (musl with static mbedTLS 3.6.8). It needs the approved `.toolchain/` sources with pinned SHA-256 checksums (mbedTLS 3.6.8 and rust-std 1.100.0 for the musl target) and system-installed `musl-gcc` and `cmake`. Then `scripts/package-linux.sh` produces `dist/linux/sawt-plus-linux-x86_64.tar.gz`. Neither script downloads anything.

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

The release build is unsigned unless a keystore signing config exists; the debug build uses the debug key. `scripts/setup-android.sh` downloads JDK 17 and the Android SDK into `.toolchain/` only after your approval (about 800 MB) if they are missing.

### Notes and license

- Detailed notes are in [daemon/README.md](daemon/README.md).
- License: GPLv3, see [LICENSE](LICENSE).
- Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md): mbedTLS 3.6.8 under Apache-2.0 OR GPL-2.0-or-later, with the license text in [docs/licenses/mbedTLS-LICENSE](docs/licenses/mbedTLS-LICENSE).
- Thanks to the original project [gdzx/audiosource](https://github.com/gdzx/audiosource) and to [sndcpy](https://github.com/rom1v/sndcpy) for the early audio-routing approach.
- Repository on [GitHub](https://github.com/apot4711-web/sawt-plus).
