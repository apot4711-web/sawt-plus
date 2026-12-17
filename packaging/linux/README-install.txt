Sawt+ — Linux x86_64 static pre-release tarball
===============================================

This tarball contains ONLY an x86_64 fully static binary (musl libc +
static mbedTLS 3.6.8). ARM64/aarch64 is deferred and NOT included, and
distribution-container runtime tests (Alpine, etc.) have not been run.
This is a local candidate tarball built from the Rust daemon, not a published
GitHub release. Official release publishing and signing are pending a decision.

Install (no root, user directory only):
  tar xf sawt-plus-linux-x86_64.tar.gz
  cd sawt-plus-linux-x86_64
  ./install.sh

Installs:
  ~/.local/bin/sawt (or $XDG_BIN_HOME/sawt)
  $XDG_DATA_HOME/applications/sawt-plus.desktop (default ~/.local/share)
  5 icons in $XDG_DATA_HOME/icons/hicolor/<48..512>x<size>/apps/sawt-plus.png
Autostart is not enabled by install.sh; opt in with `sawt autostart on`.

Runtime requirements:
  - Wi-Fi transport: nothing extra (browser opener for `sawt web`, e.g. xdg-utils).
  - USB/ADB transport: adb (Android platform-tools), USB debugging enabled
    on the phone, and udev permissions if needed.
  - Virtual microphone source: PipeWire or PulseAudio with pactl
    (pulseaudio-utils). Example commands (not run by installer):
      Fedora:  sudo dnf install android-tools pulseaudio-utils pipewire
      Debian:  sudo apt install adb pipewire pipewire-pulse pulseaudio-utils
      Arch:    sudo pacman -S android-tools pipewire pipewire-pulse libpulse
      openSUSE: sudo zypper install android-tools pipewire pipewire-pulseaudio pulseaudio-utils
      Alpine:  sudo apk add android-tools-adb pipewire pipewire-pulse pulseaudio-utils
  Check with: sawt doctor

Behavior:
  - One visible desktop entry "Sawt+ / صوت+" with right-click actions:
    Open interface, Stop service, Status / doctor.
  - Opening the entry starts the daemon if needed, otherwise opens the UI;
    the daemon lock prevents a second service instance.
  - Closing the browser page does not stop the audio capture; use the Stop
    button in the UI (or `sawt shutdown`) to stop the service.
    إغلاق الصفحة لا يوقف لاقط الصوت؛ للإيقاف استخدم زر الإيقاف هنا

Uninstall (removes only its installed files; config/devices are kept):
  ./uninstall.sh

License: GPLv3 (LICENSE). mbedTLS 3.6.8 is Apache-2.0 OR GPL-2.0-or-later
(LICENSES/mbedTLS-LICENSE, THIRD_PARTY_NOTICES.md); 3.6 LTS EOL 2027-03.
