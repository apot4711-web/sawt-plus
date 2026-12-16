#!/usr/bin/env bash
# Offline UI text/resource audit for the Android app.
# Fails on Arabic-Indic/Persian digits in source resources/Java/XML, on the
# banned Arabic word "ميكروفون", and (when a debug APK is given or present)
# on Arabic-Indic/Persian digits in compiled resources.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 - "$ROOT" "${1:-}" <<'PY'
import glob
import os
import re
import subprocess
import sys

root = sys.argv[1]
apk_arg = sys.argv[2] if len(sys.argv) > 2 else ""
src = os.path.join(root, "app", "src", "main")
res = os.path.join(src, "res")
default_apk = os.path.join(root, "app", "build", "outputs", "apk", "debug", "app-debug.apk")
bad_digits = re.compile("[\u0660-\u0669\u06f0-\u06f9]")
banned = "ميكروفون"
failed = False


def report(message):
    print(message, file=sys.stderr)


files = []
for dirpath, _, filenames in os.walk(src):
    for name in filenames:
        if name.endswith((".xml", ".java")):
            files.append(os.path.join(dirpath, name))
for path in sorted(files):
    try:
        with open(path, encoding="utf-8", errors="replace") as handle:
            lines = handle.readlines()
    except OSError as exc:
        report(f"ERROR: cannot read {path}: {exc}")
        failed = True
        continue
    in_res = path.startswith(res + os.sep)
    for number, line in enumerate(lines, 1):
        if bad_digits.search(line):
            report(f"ERROR: non-ASCII digits in {path}:{number}: {line.rstrip()}")
            failed = True
        if in_res and banned in line:
            report(f"ERROR: banned word {banned} in {path}:{number}: {line.rstrip()}")
            failed = True

apk = apk_arg
if not apk and os.path.isfile(default_apk):
    apk = default_apk
if apk:
    if not os.path.isfile(apk):
        report(f"ERROR: APK not found: {apk}")
        failed = True
    else:
        candidates = sorted(glob.glob(os.path.join(
            root, ".toolchain", "android-sdk", "build-tools", "*", "aapt2")))
        android_home = os.environ.get("ANDROID_HOME", "")
        if android_home:
            candidates += sorted(glob.glob(os.path.join(
                android_home, "build-tools", "*", "aapt2")))
        aapt2 = candidates[-1] if candidates else ""
        if not aapt2:
            report("ERROR: aapt2 not found in .toolchain/android-sdk or ANDROID_HOME")
            failed = True
        else:
            result = subprocess.run(
                [aapt2, "dump", "resources", apk],
                stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            if result.returncode != 0:
                report(f"ERROR: aapt2 failed: {result.stderr.decode('utf-8', 'replace')}")
                failed = True
            else:
                text = result.stdout.decode("utf-8", "replace")
                for number, line in enumerate(text.splitlines(), 1):
                    if bad_digits.search(line):
                        report(f"ERROR: non-ASCII digits in compiled resources of {apk}:{number}: {line}")
                        failed = True
                    if banned in line:
                        report(f"ERROR: banned word {banned} in compiled resources of {apk}:{number}: {line}")
                        failed = True
                print(f"Scanned compiled resources with {aapt2}: {apk}")
else:
    print(f"No APK argument and no debug APK at {default_apk}; skipped compiled-resource scan.")

if failed:
    report("Android UI checks FAILED.")
    sys.exit(1)
print("Android UI checks passed.")
PY
