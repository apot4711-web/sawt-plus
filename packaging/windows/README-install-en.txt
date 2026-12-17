Sawt+ 3.0.0 — Windows installation guide
========================================

Sawt+ turns an Android phone into a microphone for your PC over Wi-Fi or a
USB cable. This guide is written for non-programmers.

1. Run the installer
--------------------
- Run sawt-plus-windows-x86_64-setup.exe.
- The binary is currently unsigned, so Windows SmartScreen may warn you:
  choose "More info" then "Run anyway". There is no silent SmartScreen
  bypass; removing the warning requires a paid trusted code-signing
  certificate.
- Sawt+ installs per user without administrator rights into:
  %LOCALAPPDATA%\Programs\SawtPlus
- No desktop shortcut is created and autostart is not enabled by default.
  A "Sawt+ (صوت+)" shortcut is added to the Start menu.

2. Requirements page (optional)
-------------------------------
After the Welcome page, the Requirements page shows two optional items:
- "Download USB tools (Platform-Tools from Google)": only needed for the USB
  cable transport. The download connects to Google servers and reveals your
  IP address. USB debugging grants broad permissions to your phone.
- "Download VB-CABLE from VB-Audio": only needed for the virtual microphone
  (CABLE Output) used by meeting apps. The download connects to VB-Audio
  servers and reveals your IP address; VB-CABLE is a product from VB-Audio
  and donations are welcome via shop.vb-audio.com; Sawt+ is not affiliated
  with VB-Audio.
- Both optional items are pre-checked by default when missing (and can be
  unticked); nothing is downloaded until you press Next on the Requirements
  page. An Android SDK terms link opens the official page only when clicked;
  ticking the terms acceptance is required before downloading Platform-Tools.
- Sawt+ never opens a browser automatically. Downloads come only from the
  official hosts dl.google.com and download.vb-audio.com.
- Installing VB-CABLE shows the official installer's visible Windows
  administrator prompt (UAC). Sawt+ itself does not require admin rights.
- If a download fails, a Failure page explains the reason in Arabic and
  offers "Manual install" (opens the official page only on click), "Check
  and complete" (retries only the still-missing items) and "Continue
  installation". Requirement failures never block installing Sawt+.

3. Manual install from official sources
---------------------------------------
USB tools (Platform-Tools from Google):
- Official page: https://developer.android.com/tools/releases/platform-tools
- Download the Windows package, unzip it, and copy adb.exe, AdbWinApi.dll
  and AdbWinUsbApi.dll into:
  %LOCALAPPDATA%\Programs\SawtPlus
- Alternatively install Platform-Tools in a directory on your PATH.

VB-CABLE from VB-Audio:
- Product page: https://vb-audio.com/Cable/
- Donations (optional): https://shop.vb-audio.com/en/win-apps/11-vb-cable.html
- VB-CABLE is a product from VB-Audio; Sawt+ is not affiliated with VB-Audio.
- Download VB-CABLE for Windows and run its installer as administrator.
- Windows may ask for a restart after installing VB-CABLE before CABLE Input
  and CABLE Output appear.

4. Using the USB cable
----------------------
- On the phone, enable Developer options and then USB debugging.
- Connect the phone with a data cable and accept "Allow USB debugging" on
  the phone.
- Install the separate Sawt+ Android APK on the phone and start the service
  in the app.

5. Daily use
------------
- Open the "Sawt+ (صوت+)" Start menu shortcut. It starts the daemon when
  needed and opens the local browser interface.
- In your meeting or recording app, choose "CABLE Output" as the microphone.
- Closing the browser page does not stop the service; use the Stop button in
  the page or run: sawt.exe shutdown
- Starting with Windows is off by default. Enable it in the web Settings or
  with: sawt.exe autostart on
- Settings and logs live in: %LOCALAPPDATA%\sawt-plus

6. Portable ZIP
---------------
- sawt-plus-windows-x86_64-portable.zip contains the program without an
  installer.
- Extract it anywhere and run sawt-launch.exe or sawt.exe from that folder.
- An internal SHA256SUMS file lets you verify the packaged files.
- The portable ZIP creates no Start menu shortcut and no uninstall entry.

7. Privacy
----------
- Sawt+ needs no account and no cloud service; audio flows directly between
  the phone and the PC over your local network or the USB cable.
- The web interface listens on 127.0.0.1 only, and Sawt+ sends no data to
  external servers. The optional downloads above contact only the official
  Google and VB-Audio hosts after your consent.

8. Uninstall
------------
- Use Windows Settings > Apps, or run uninstall.exe in the install folder.
- Uninstall stops the daemon and removes the shortcut, installed files and
  uninstall entry.
- It asks: "Do you want to keep settings and pairings? Yes = keep, No = delete."
  Settings are stored in %LOCALAPPDATA%\sawt-plus.

9. Notes
--------
- This build is Windows x86_64 only. ARM64 is not built and not supported yet.
- If audio does not work through VB-CABLE, make sure "CABLE Output" is
  selected in your meeting app, VB-CABLE is installed, and Windows was
  restarted if required.
- Terminal diagnostics: sawt.exe doctor

License: GPLv3 (LICENSE). Third-party notices are in THIRD_PARTY_NOTICES.md
and LICENSES\mbedTLS-LICENSE.
