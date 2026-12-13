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

<a id="what"></a>

## What is Sawt+?

Sawt+ turns an Android phone into a microphone for a Linux computer. The phone captures audio and streams it over your local Wi-Fi or a USB cable to a small daemon on the computer, which exposes it as a `sawt-plus` audio source you can pick in any meeting or recording app.

It is built on [`gdzx/audiosource`](https://github.com/gdzx/audiosource) and adds two equal transports (Wi-Fi and USB/ADB), pairing, discovery, input-level control and a Material 3 Android app. It is a separate project and does not replace the original app.

---

<a id="features"></a>

## Features

- **Encrypted local Wi-Fi:** TLS with a pinned certificate; audio stays on your network.
- **Equal USB/ADB:** the cable needs no shared network or prior pairing, and connects automatically when plugged in.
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
Yes. Wi-Fi and USB/ADB are equal transports: the cable needs no shared network and no prior Wi-Fi pairing. Enable USB debugging on the phone, authorize the computer, plug the cable in and start streaming. The pairing code still guards the socket against other apps on the phone, and is only needed for that.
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
