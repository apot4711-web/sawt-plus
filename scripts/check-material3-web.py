#!/usr/bin/env python3
"""Offline static checker for the embedded Material Design 3 web UI.

Scans web/index.html and prints a checklist line-by-line
(item / expected / found / CSS line). Exits nonzero on any violation.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INDEX = ROOT / "web/index.html"

REQUIRED_ROLES = [
    "primary", "on-primary", "primary-container", "on-primary-container",
    "secondary", "on-secondary", "secondary-container", "on-secondary-container",
    "tertiary", "on-tertiary", "tertiary-container", "on-tertiary-container",
    "error", "on-error", "error-container", "on-error-container",
    "surface", "surface-dim", "surface-bright",
    "surface-container-lowest", "surface-container-low", "surface-container",
    "surface-container-high", "surface-container-highest",
    "on-surface", "on-surface-variant", "outline", "outline-variant",
    "inverse-surface", "inverse-on-surface", "inverse-primary", "scrim", "shadow",
]

TYPE_SCALE = {
    "title-large": ("22px", "28px", "400"),
    "title-medium": ("16px", "24px", "500"),
    "title-small": ("14px", "20px", "500"),
    "body-large": ("16px", "24px", "400"),
    "body-medium": ("14px", "20px", "400"),
    "body-small": ("12px", "16px", "400"),
    "label-large": ("14px", "20px", "500"),
    "label-medium": ("12px", "16px", "500"),
    "label-small": ("11px", "16px", "500"),
}

failures = 0
checks = 0


def line_of(text: str, needle: str, start: int = 0) -> int:
    pos = text.find(needle, start)
    if pos < 0:
        return 0
    return text.count("\n", 0, pos) + 1


def check(item: str, expected: str, found: str, ok: bool, line: int = 0) -> bool:
    global failures, checks
    checks += 1
    status = "PASS" if ok else "FAIL"
    if not ok:
        failures += 1
    line_s = str(line) if line else "-"
    print(f"{status} | {item} | expected={expected} | found={found} | css_line={line_s}")
    return ok


def block(css: str, selector: str) -> str:
    pat = re.compile(r"(?:^|\n)\s*" + re.escape(selector) + r"\s*\{([^}]*)\}")
    m = pat.search(css)
    return m.group(1) if m else ""


def at_block(css: str, header: str) -> str:
    pos = css.find(header)
    if pos < 0:
        return ""
    start = css.find("{", pos)
    if start < 0:
        return ""
    depth = 0
    for i in range(start, len(css)):
        if css[i] == "{":
            depth += 1
        elif css[i] == "}":
            depth -= 1
            if depth == 0:
                return css[start + 1:i]
    return ""


def has_decl(block_text: str, prop: str, value_rx: str) -> bool:
    return re.search(rf"(?:^|[;\s]){re.escape(prop)}\s*:\s*[^;]*{value_rx}", block_text, re.S) is not None


def px_value(block_text: str, prop: str) -> list[float]:
    vals = []
    for m in re.finditer(rf"(?:^|[;\s]){re.escape(prop)}\s*:\s*([^;]+)", block_text):
        for n in re.findall(r"([0-9]+(?:\.[0-9]+)?)px", m.group(1)):
            vals.append(float(n))
    return vals


def main() -> int:
    if not INDEX.exists():
        print(f"FAIL | index exists | expected={INDEX} | found=missing | css_line=-")
        return 1
    html = INDEX.read_text(encoding="utf-8")
    style_m = re.search(r"<style>(.*?)</style>", html, re.S)
    if not style_m:
        print("FAIL | style block | expected=inline <style> | found=missing | css_line=-")
        return 1
    css = style_m.group(1)
    css_offset = html.count("\n", 0, style_m.start(1))
    body = html[style_m.end():]

    def css_line(needle: str) -> int:
        p = css.find(needle)
        if p < 0:
            return line_of(html, needle)
        return css_offset + css.count("\n", 0, p) + 1

    # 1. Complete semantic color roles in both themes, no --ok/--warn.
    dark_m = re.search(r":root\s*\{([^}]*)\}", css)
    light_m = re.search(r':root\[data-theme="light"\]\s*\{([^}]*)\}', css)
    dark = dark_m.group(1) if dark_m else ""
    light = light_m.group(1) if light_m else ""
    dark_missing = [r for r in REQUIRED_ROLES if f"--{r}:" not in dark]
    check("color roles dark", f"{len(REQUIRED_ROLES)} roles", f"missing={dark_missing}", not dark_missing, css_line(":root {"))
    light_missing = [r for r in REQUIRED_ROLES if f"--{r}:" not in light]
    check("color roles light", f"{len(REQUIRED_ROLES)} roles", f"missing={light_missing}", not light_missing, css_line(':root[data-theme="light"]'))
    bad_roles = re.findall(r"--(?:ok|warn)(?:-container)?\b", html)
    check("no invented --ok/--warn", "0 occurrences", f"found={bad_roles}", not bad_roles, css_line("--ok") or css_line("--warn"))
    # Tertiary must be distinct from primary/secondary in both themes.
    def val(b: str, role: str) -> str:
        m = re.search(rf"--{re.escape(role)}\s*:\s*([^;]+);", b)
        return m.group(1).strip().lower() if m else ""
    distinct = (
        val(dark, "tertiary") not in (val(dark, "primary"), val(dark, "secondary"))
        and val(light, "tertiary") not in (val(light, "primary"), val(light, "secondary"))
        and val(dark, "tertiary-container") not in (val(dark, "primary-container"), val(dark, "secondary-container"))
        and val(light, "tertiary-container") not in (val(light, "primary-container"), val(light, "secondary-container"))
    )
    check("tertiary distinct role/containers", "different from primary/secondary", f"dark={val(dark,'tertiary')} light={val(light,'tertiary')}", distinct, css_line("--tertiary:"))

    # 2. M3 type scale exact (declared tokens + classes + used in page).
    for name, (size, lh, weight) in TYPE_SCALE.items():
        tokens_ok = all([
            f"--type-{name}-size: {size}" in dark,
            f"--type-{name}-line: {lh}" in dark,
            f"--type-{name}-weight: {weight}" in dark,
        ])
        b = block(css, f".type-{name}")
        cls_ok = (
            has_decl(b, "font-size", re.escape(size))
            and has_decl(b, "line-height", re.escape(lh))
            and has_decl(b, "font-weight", re.escape(weight))
        )
        used = f"type-{name}" in body
        check(
            f"type {name}",
            f"{size}/{lh} w{weight} declared+used",
            f"tokens={tokens_ok} class={cls_ok} used={used}",
            tokens_ok and cls_ok and used,
            css_line(f".type-{name}"),
        )

    # 3. Shape / surfaces / flat lists.
    card = block(css, ".card")
    card_ok = (
        has_decl(card, "border-radius", r"12px")
        and has_decl(card, "padding", r"\b16px\b")
        and has_decl(card, "background", r"var\(--surface-container-low\)")
        and "28px" not in card
    )
    check("card shape", "radius 12px padding 16px surface-container-low", f"block={'yes' if card else 'no'}", card_ok, css_line(".card {"))
    dialog = block(css, ".dialog")
    d_radius = px_value(dialog, "border-radius")
    d_padding = px_value(dialog, "padding")
    widths = [float(x) for x in re.findall(r"([0-9]+(?:\.[0-9]+)?)px", dialog)]
    dialog_ok = (
        28.0 in d_radius
        and 24.0 in d_padding
        and has_decl(dialog, "background", r"var\(--surface-container-high\)")
        and has_decl(dialog, "box-shadow", r"var\(--shadow-3\)")
        and "min-width: 280px" in dialog
        and "max-width: 560px" in dialog
        and "560px" in dialog
        and all(280 <= w <= 560 for w in [x for x in widths if x in (280, 560)] or [280, 560])
    )
    check("dialog shape", "radius 28px padding 24px width 280..560 surface-container-high shadow-3", f"radius={d_radius} padding={d_padding}", dialog_ok, css_line(".dialog {"))
    btn_block = block(css, ".btn")
    pill_ok = any(v >= 20 for v in px_value(btn_block, "border-radius"))
    check("buttons pill shape", "border-radius >=20px/999px", f"radius={px_value(btn_block, 'border-radius')}", pill_ok, css_line(".btn {"))
    device = block(css, ".device")
    pref = block(css, ".pref-row")
    dg = block(css, ".device-group")
    device_radius = px_value(device, "border-radius")
    flat_ok = (
        has_decl(device, "border-bottom", r"1px solid var\(--outline-variant\)")
        and device_radius == [12.0]
        and has_decl(pref, "border-bottom", r"1px solid var\(--outline-variant\)")
        and "border-radius" not in pref.replace("border-radius: 0;", "").replace("border-radius: 0", "")
        and "border-radius" not in dg
        and "background" not in dg
    )
    check("flat lists/settings rows", "1px outline-variant separators, device state-layer radius 12px, no nested card boxes", f"device={'yes' if device else 'no'} radius={device_radius} pref={'yes' if pref else 'no'}", flat_ok, css_line(".pref-row {"))
    appbar = block(css, ".app-bar")
    appbar_ok = has_decl(appbar, "background", r"var\(--surface\)") and "transparent" not in appbar and "color-mix" not in appbar and "backdrop" not in appbar
    check("top bar solid surface", "background var(--surface), no glass", f"block={'yes' if appbar else 'no'}", appbar_ok, css_line(".app-bar {"))
    check("no backdrop-filter/blur", "0 occurrences", f"count={len(re.findall(r'backdrop-filter|blur\(', html))}", not re.search(r"backdrop-filter|blur\(", html), css_line("backdrop-filter") or css_line("blur("))

    # 4. Buttons, touch targets, state layers, focus, disabled, no scale.
    b_height = px_value(btn_block, "min-height")
    btn_ok = (
        bool(b_height) and min(b_height) >= 40
        and has_decl(btn_block, "padding", r"0\s+16px")
        and has_decl(btn_block, "border-radius", r"999px")
    )
    check("button metrics", "min-height>=40px, padding 0 16px", f"min-height={b_height} padding16={has_decl(btn_block, 'padding', r'0 16px')}", btn_ok, css_line(".btn {"))
    touch_after = block(css, ".btn::after")
    touch_ok = "inset: -4px" in touch_after or ("inset" in touch_after and "-4px" in touch_after)
    check("button touch target", "effective >=48px (40 + 4px pseudo inset)", f"after={'yes' if touch_after else 'no'}", touch_ok, css_line(".btn::after {"))
    icon_btn = block(css, ".icon-btn")
    icon_ok = 48 in px_value(icon_btn, "width") and 48 in px_value(icon_btn, "height")
    check("icon button touch target", "48x48", f"width={px_value(icon_btn, 'width')} height={px_value(icon_btn, 'height')}", icon_ok, css_line(".icon-btn {"))
    row_ok = (
        bool(px_value(device, "min-height")) and min(px_value(device, "min-height")) >= 48
        and bool(px_value(pref, "min-height")) and min(px_value(pref, "min-height")) >= 48
        and bool(px_value(block(css, ".m3-slider"), "height")) and min(px_value(block(css, ".m3-slider"), "height")) >= 48
    )
    check("rows/touch targets", "device/pref rows >=48px, slider input height 48px", f"device={px_value(device, 'min-height')} pref={px_value(pref, 'min-height')}", row_ok, css_line(".device {"))
    # Summary min-height 48px is in the shared summary rule.
    sum_rule = ""
    for m in re.finditer(r"([^{}]+)\{([^}]*)\}", css):
        if "details.manual summary" in m.group(1) and ".diagnostics-summary" in m.group(1):
            sum_rule = m.group(2)
            break
    sum_ok = bool(px_value(sum_rule, "min-height")) and min(px_value(sum_rule, "min-height")) >= 48
    check("summary touch target", ">=48px", f"min-height={px_value(sum_rule, 'min-height')}", sum_ok, css_line("details.manual summary"))
    state_ok = all([
        re.search(r"--state-hover\s*:\s*0\.08\s*;", dark) is not None,
        re.search(r"--state-focus\s*:\s*0\.10\s*;", dark) is not None,
        re.search(r"--state-pressed\s*:\s*0\.10\s*;", dark) is not None,
        re.search(r"--state-dragged\s*:\s*0\.16\s*;", dark) is not None,
        "opacity: var(--state-hover)" in css,
        "opacity: var(--state-focus)" in css,
        "opacity: var(--state-pressed)" in css,
        "opacity: var(--state-dragged)" in css,
        'data-dragged="true"' in css,
    ])
    check("state layers", "hover 0.08, focus 0.10, pressed 0.10, dragged 0.16 via overlays", "tokens+usage" if state_ok else "missing", state_ok, css_line("--state-hover"))
    focus_lines = re.findall(r"outline\s*:\s*([0-9.]+)px\s+solid\s+var\(--primary\)", css)
    focus_ok = any(float(v) >= 2 for v in focus_lines)
    check("focus-visible ring", ">=2px outline", f"outlines={focus_lines}", focus_ok, css_line(":focus-visible"))
    disabled_ok = "opacity: 0.38" in css and "cursor: not-allowed" in css
    check("disabled styles", "opacity 0.38 + not-allowed", f"ok={disabled_ok}", disabled_ok, css_line("opacity: 0.38"))
    pulse_selector = '.device[data-state="streaming"] .device-icon.active::after'
    pulse_rule = block(css, pulse_selector)
    pulse_keyframes = at_block(css, "@keyframes device-pulse")
    reduced_body = at_block(css, "@media (prefers-reduced-motion: reduce)")
    scale_occurrences = re.findall(r"scale\(", html)
    pulse_scales = re.findall(r"scale\(", pulse_keyframes)
    scale_outside_pulse = len(scale_occurrences) - len(pulse_scales)
    pulse_ok = all([
        has_decl(block(css, ".device-icon"), "position", r"relative"),
        'content: ""' in pulse_rule,
        has_decl(pulse_rule, "position", r"absolute"),
        has_decl(pulse_rule, "inset", r"-2px"),
        has_decl(pulse_rule, "border-radius", r"50%"),
        has_decl(pulse_rule, "transform-origin", r"center"),
        "animation: device-pulse" in pulse_rule,
        bool(pulse_scales),
        "opacity" in pulse_keyframes,
    ])
    check(
        "active device pulse centered ring",
        "absolute ::after inset -2px, border-radius 50%, transform-origin center, fade/scale keyframes",
        f"rule={'yes' if pulse_rule else 'no'} scales={len(pulse_scales)} origin_center={has_decl(pulse_rule, 'transform-origin', r'center')}",
        pulse_ok,
        css_line(pulse_selector),
    )
    reduced_ok = all([
        bool(reduced_body),
        pulse_selector in reduced_body,
        "animation: none !important" in reduced_body,
        "transform: none" in reduced_body,
        "opacity: 0.35" in reduced_body,
    ])
    check(
        "reduced motion pulse static",
        "@media (prefers-reduced-motion: reduce) disables pulse animation with static ring",
        f"media={bool(reduced_body)} disabled={'animation: none !important' in reduced_body}",
        reduced_ok,
        css_line("@media (prefers-reduced-motion: reduce)"),
    )
    check(
        "no scale effects outside pulse",
        "0 scale() occurrences outside @keyframes device-pulse",
        f"total={len(scale_occurrences)} pulse={len(pulse_scales)} outside={scale_outside_pulse}",
        scale_outside_pulse == 0 and bool(pulse_scales),
        css_line("scale("),
    )

    # 5. Slider, switch, outlined field, shadows, dialog actions/no top X.
    slider_needed = [".slider-track", ".slider-active", ".slider-thumb", ".slider-indicator"]
    slider_css_ok = all(block(css, s) for s in slider_needed)
    ind_base = block(css, ".slider-indicator")
    ind_ltr = block(css, 'html[dir="ltr"] .slider-indicator')
    ind_rtl = block(css, 'html[dir="rtl"] .slider-indicator')
    thumb_ltr = block(css, 'html[dir="ltr"] .slider-thumb')
    thumb_rtl = block(css, 'html[dir="rtl"] .slider-thumb')
    slider_physical = (
        "inset-inline-start" not in ind_base
        and has_decl(ind_ltr, "left", r"calc\(var\(--pct\) \* 1%\)")
        and has_decl(ind_ltr, "transform", r"translateX\(-50%\)")
        and has_decl(ind_rtl, "right", r"calc\(var\(--pct\) \* 1%\)")
        and has_decl(ind_rtl, "transform", r"translateX\(50%\)")
        and has_decl(thumb_ltr, "left", r"calc\(var\(--pct\) \* 1%\)")
        and has_decl(thumb_ltr, "transform", r"translate\(-50%, -50%\)")
        and has_decl(thumb_rtl, "right", r"calc\(var\(--pct\) \* 1%\)")
        and has_decl(thumb_rtl, "transform", r"translate\(50%, -50%\)")
        and has_decl(block(css, ".m3-slider"), "direction", r"inherit")
    )
    slider_track_dots = block(css, ".slider-track::before")
    slider_active_dots = block(css, ".slider-active::after")
    slider_ok = (
        slider_css_ok
        and slider_physical
        and has_decl(block(css, ".slider-track"), "background", r"var\(--secondary-container\)")
        and has_decl(block(css, ".slider-active"), "background", r"var\(--primary\)")
        and "radial-gradient" in slider_track_dots
        and "radial-gradient" in slider_active_dots
        and "repeating-linear-gradient" not in css
        and "opacity: 0" in ind_base
        and ".slider[data-dragged=\"true\"] .slider-indicator" in css
        and ".slider:has(.m3-slider:focus-visible) .slider-indicator" in css
        and "--pct" in css
        and 'id="gainRange"' in body
        and 'id="gainOut"' in body
        and 'id="gainSlider"' in body
        and "function updateGainSlider" in body
        and "setProperty(\"--pct\"" in body
        and 'addEventListener("input", updateGainSlider)' in body
        and "updateGainSlider();" in body
    )
    check("M3 slider", "expressive track active/inactive dots + thin gap-ringed thumb + drag/focus indicator bubble, physical LTR/RTL alignment, JS follows value", f"selectors={slider_css_ok} physical={slider_physical} dots={'yes' if ('radial-gradient' in slider_track_dots and 'radial-gradient' in slider_active_dots) else 'no'}", slider_ok, css_line(".slider {"))
    dragged_ok = (
        ".slider-thumb::after" in css
        and "var(--state-dragged)" in block(css, '.slider[data-dragged="true"] .slider-thumb::after')
        and "var(--state-hover)" in block(css, ".slider:hover .slider-thumb::after")
        and "var(--state-focus)" in block(css, ".slider:has(.m3-slider:focus-visible) .slider-thumb::after")
        and "var(--state-pressed)" in block(css, ".slider:active .slider-thumb::after")
        and "function setSliderDragged" in body
        and 'slider.dataset.dragged = "true"' in body
        and "delete slider.dataset.dragged" in body
        and 'addEventListener("pointerdown"' in body
        and 'addEventListener("lostpointercapture"' in body
        and 'window.addEventListener("pointerup"' in body
        and 'window.addEventListener("pointercancel"' in body
    )
    check("dragged state layer wired", "slider pointerdown/up/cancel toggles data-dragged 0.16 + thumb overlay; hover/focus/pressed kept", f"css_overlay={('slider-thumb::after' in css)} js_wired={('function setSliderDragged' in body)}", dragged_ok, css_line(".slider-thumb::after"))
    sw = block(css, ".switch")
    swt = block(css, ".switch-track")
    swth = block(css, ".switch-thumb")
    sw_checked = ""
    m = re.search(r"\.switch input:checked \+ \.switch-track \.switch-thumb\s*\{([^}]*)\}", css, re.S)
    if m:
        sw_checked = m.group(1)
    switch_ok = (
        has_decl(sw, "width", r"52px") and has_decl(sw, "height", r"32px")
        and has_decl(swt, "width", r"52px") and has_decl(swt, "height", r"32px")
        and has_decl(swt, "border", r"2px solid")
        and has_decl(swth, "width", r"16px") and has_decl(swth, "height", r"16px")
        and has_decl(sw_checked, "width", r"24px") and has_decl(sw_checked, "height", r"24px")
        and ".switch::after" in css
    )
    check("M3 switch", "52x32 track, 16px unchecked / 24px checked thumb, 2px border", f"track=52x32 thumb=16/24", switch_ok, css_line(".switch-track {"))
    field_in = block(css, ".field input")
    field_ok = (
        has_decl(field_in, "height", r"56px")
        and has_decl(field_in, "padding", r"\b16px\b")
        and ".field input:focus + label" in css
        and ".field input:not(:placeholder-shown) + label" in css
        and 'id="targetInput"' in body
        and 'id="dialogPairCode"' in body
    )
    check("M3 outlined field", "height 56px, padding 16px, floating label (manual + pair code)", f"height={px_value(field_in, 'height')}", field_ok, css_line(".field input {"))
    shadows_ok = all(f"--shadow-{i}:" in dark and f"--shadow-{i}:" in light for i in range(6))
    check("elevation levels 0..5", "--shadow-0..--shadow-5 in both themes", f"dark/light={shadows_ok}", shadows_ok, css_line("--shadow-0"))
    check("dialog elevation 3", "box-shadow var(--shadow-3)", f"ok={has_decl(dialog, 'box-shadow', r'var\(--shadow-3\)')}", has_decl(dialog, "box-shadow", r"var\(--shadow-3\)"), css_line(".dialog {"))
    no_top_x = not re.search(r"dialog-icon|dialogIcon|dialogClose|settingsDialogClose|shutdownDialogClose", html)
    footer_actions = all(x in body for x in ['id="dialogDismiss"', 'id="settingsClose"', 'id="shutdownCancel"', 'id="shutdownConfirm"'])
    check("dialog no icon tile/top X; footer actions", "no 56px icon tile or X; footer Close/Cancel/Confirm", f"no_top_x={no_top_x} footer={footer_actions}", no_top_x and footer_actions, css_line(".dialog-foot {"))
    check("dialog scrim no blur", "solid scrim token/opacity", f"scrim_bg={'var(--scrim)' in block(css, '.dialog-scrim')}", "var(--scrim)" in block(css, ".dialog-scrim") and not re.search(r"backdrop-filter|blur\(", css), css_line(".dialog-scrim {"))
    settings_body = block(css, ".settings-body")
    diag_body = block(css, ".diagnostics-body")
    logs_block = block(css, ".logs")
    overflow_ok = (
        has_decl(settings_body, "overflow-x", r"hidden")
        and has_decl(settings_body, "overflow-y", r"auto")
        and has_decl(diag_body, "overflow-x", r"hidden")
        and "min-width: 0" in settings_body
        and "min-width: 0" in diag_body
        and has_decl(logs_block, "overflow-x", r"hidden")
        and has_decl(logs_block, "overflow-y", r"auto")
        and "max-width: 100%" in block(css, ".settings-grid")
        and "min-width: 0" in block(css, ".pref-row")
        and "min-width: 0" in block(css, ".pref-select")
        and has_decl(block(css, ".dialog"), "overflow-x", r"hidden")
        and has_decl(block(css, "body"), "overflow-x", r"hidden")
    )
    check("no horizontal scroll guards", "overflow-x hidden on body/dialog/settings-body/diagnostics-body/logs + min-width 0 children", f"settings={has_decl(settings_body, 'overflow-x', r'hidden')} diagnostics={has_decl(diag_body, 'overflow-x', r'hidden')} logs={has_decl(logs_block, 'overflow-x', r'hidden')}", overflow_ok, css_line(".settings-body {"))

    # 6. No AI extras, collapsed diagnostics, ADB alert.
    extras_absent = not re.search(r"<footer\b|tagline|card-sub|devicesSub|audioSub|monitorHint", html)
    check("no slogan/card subtitles/footer", "0 occurrences", f"ok={extras_absent}", extras_absent, css_line("tagline") or css_line("devicesSub") or 0)
    diag_m = re.search(r'<details[^>]*id="diagnostics"[^>]*>', body)
    diag_ok = bool(diag_m) and " open" not in diag_m.group(0)
    pos_diag = body.find('id="diagnostics"')
    pos_status = body.find('id="statusTitle"')
    pos_logs = body.find('id="logList"')
    diag_ok = diag_ok and 0 <= pos_diag < pos_status < pos_logs
    check("collapsed diagnostics with status/logs", "<details id=diagnostics> without open; status+logs inside", f"present={bool(diag_m)} ordered={0 <= pos_diag < pos_status < pos_logs}", diag_ok, line_of(html, 'id="diagnostics"'))
    adb_keys = all(k in body for k in [
        'id="adbAlert"', 'id="adbCommand"', 'id="adbCopyBtn"', "navigator.clipboard",
        "adb_missing", "adb_unauthorized", "install_command", "install_commands",
        "alternatives", "docs_url", "download_url", "terms_url", "detail_ar",
        "adb_docs_url", "function adbContext",
    ])
    adb_no_sudo = "sudo" not in html.lower()
    check("ADB prerequisite alert + copyable command", "gated by USB context, flexible status keys, clipboard copy, no sudo", f"keys={adb_keys} no_sudo={adb_no_sudo}", adb_keys and adb_no_sudo, line_of(html, 'id="adbAlert"'))
    # Regression: an authorized/connected phone (state "ok", usb_interface true)
    # must never trigger the USB-off alert; only explicit non-ok states do.
    usb_interface_inference = "hadb.usb_interface" in body
    ok_state_guard = 'if (hstate === "ok") return null;' in body and 'hstate === "usb_debugging_off"' in body
    check("ADB ok state never alerts + usb_interface not inferred", "state ok returns null; usb_off only from usb_debugging_off; no hadb.usb_interface inference", f"interface_inference={usb_interface_inference} guards={ok_state_guard}", (not usb_interface_inference) and ok_state_guard, line_of(html, "function adbInfo"))
    state_msgs = all(k in body for k in ["adbNoPermissions", "adbOffline", "no_permissions", "adb.unauthorized"])
    check("ADB permission/offline localized states", "no_permissions + offline/error keys/messages present", f"ok={state_msgs}", state_msgs, line_of(html, "adbNoPermissions"))
    install_command_missing_only = (
        'if (info.kind === "missing" && info.command)' in body
        and 'if (info.command)' not in body
    )
    check("install command only for missing adb", "copyable install command gated by kind === missing", f"ok={install_command_missing_only}", install_command_missing_only, line_of(html, 'info.kind === "missing"'))
    throttled_host = all(k in body for k in [
        "function refreshHost(force = false)",
        "HOST_REFRESH_MS",
        "now - ui.hostAt < HOST_REFRESH_MS",
        "refreshHost(true)",
        "if (adbContext()) refreshHost();",
        "if (cableMissing) refreshHost(true);",
        '$("help").addEventListener("toggle"',
        "renderRequirements()",
        "/api/host",
    ]) and body.count("refreshHost(true)") >= 5 and "refreshHost(true);\napi(\"/api/status\")" in body
    check("host state refresh throttled and context-aware", "force + ~4.5s throttle + init/help/settings/USB/req context invocations + /api/host", f"ok={throttled_host} force_calls={body.count('refreshHost(true)')}", throttled_host, line_of(html, "async function refreshHost"))

    removed_pref = all(x not in html.lower() for x in [
        "autotransportrow", "autotransportselect", "autotransport",
        "preferred connection", "تفضيل الاتصال",
    ])
    settings_rows = all(x in body for x in ['id="autoConnectRow"', 'id="launchAppRow"'])
    check(
        "preferred connection option removed",
        "no autoTransport DOM/i18n/CSS; settings keeps Auto-connect + Launch app rows",
        f"removed={removed_pref} rows={settings_rows}",
        removed_pref and settings_rows,
        line_of(html, 'id="autoConnectRow"'),
    )
    help_title_ok = (
        'helpTitle: "كيفية الاستخدام"' in html
        and 'helpTitle: "How to use"' in html
        and "كيف الاستخدام؟" not in html
        and "How to use?" not in html
    )
    help_content_ok = all(k in html for k in [
        "helpIntro", "helpCliLabel",
        "افتح «صوت+» من قائمة ابدأ (يشغّل الخدمة ويفتح الصفحة).",
        "Open “Sawt+” from the Start menu (it starts the service and opens the page).",
        "في تطبيق الاجتماعات/التسجيل اختر CABLE Output («لاقط صوت»).",
        "In your meeting or recording app choose CABLE Output.",
        "Android Platform-Tools", "PipeWire", "pactl", "adb devices",
        "README.md", "README.en.md",
    ])
    win_start = html.find('data-i18n="helpWinTitle"')
    readme_pos = html.find('id="helpReadme"')
    win_help = html[win_start:readme_pos] if 0 <= win_start < readme_pos else ""
    win_links = all(url in win_help for url in [
        "https://developer.android.com/tools/releases/platform-tools",
        "https://developer.android.com/studio/terms",
        "https://vb-audio.com/Cable/",
        "https://shop.vb-audio.com/en/win-apps/11-vb-cable.html",
    ])
    win_no_terminal = (
        bool(win_help)
        and "sawt.exe" not in win_help
        and "<code" not in win_help
        and "sawt.exe audio device" not in html
        and "sawt.exe adb run" not in html
    )
    check(
        "help title and terminal/app wording",
        "exact كيفية الاستخدام / How to use; Windows Start menu steps + manual official links, no terminal blocks in Windows help; Linux CLI kept",
        f"title={help_title_ok} content={help_content_ok} win_links={win_links} win_no_terminal={win_no_terminal}",
        help_title_ok and help_content_ok and win_links and win_no_terminal,
        line_of(html, "helpTitle"),
    )

    req_links = [
        "https://developer.android.com/tools/releases/platform-tools",
        "https://developer.android.com/studio/terms",
        "https://vb-audio.com/Cable/",
        "https://shop.vb-audio.com/en/win-apps/11-vb-cable.html",
    ]
    req_link_attrs = all(
        re.search(re.escape(url) + r'"[^>]*target="_blank"[^>]*rel="noopener"', html)
        for url in req_links
    )
    req_content = all(k in body for k in [
        'id="requirements"', 'requirements-card hidden', 'id="requirementsTitle"',
        'data-i18n="requirementsTitle"', "function renderRequirements()",
        "host.requirements", 'id="reqPlatformRow"', 'id="reqPlatformState"',
        'id="reqPlatformDetail"', 'id="reqPlatformDownload"', 'id="reqPlatformTerms"',
        'id="reqVbCableRow"', 'id="reqVbCableState"', 'id="reqVbCableDetail"',
        'id="reqVbCableDownload"', 'id="reqVbCableDonate"',
        'id="reqFirewallRow"', 'id="reqFirewallDetail"',
        "sawt.exe pair IP:8765 CODE", "CABLE Output", "لاقط صوت",
        "requirementsTitle: \"المتطلبات\"", "requirementsTitle: \"Requirements\"",
        "not affiliated with VB-Audio",
    ])
    check(
        "requirements card, states and official links",
        "hidden M3 card updated from /api/host via DOM APIs, Platform-Tools/VB-CABLE/Firewall rows, official blank+noopener links, 8765 fallback",
        f"content={req_content} links={req_link_attrs} no_innerHTML={'innerHTML' not in body}",
        req_content and req_link_attrs and "innerHTML" not in body,
        line_of(html, 'id="requirements"'),
    )

    # 7. i18n, bidi, digits, accessibility, self-contained/CSP.
    digits = re.findall(r"[\u0660-\u0669\u06F0-\u06F9]", html)
    check("ASCII digits only", "0 Arabic-Indic/Persian digits", f"count={len(digits)}", not digits, line_of(html, "formatCount"))
    check("no Arabic 'ميكروفون'", "0 occurrences", f"count={html.count('ميكروفون')}", "ميكروفون" not in html, 0)
    header_ok = html.startswith('<!doctype html>\n<html lang="ar" dir="rtl">')
    check("RTL root + doctype", "doctype + html lang=ar dir=rtl", f"ok={header_ok}", header_ok, 2)
    brand_ok = 'brand: "صوت+"' in html and "هاتفك لاقط صوت لحاسوبك" in html and "<title>صوت+ — هاتفك لاقط صوت لحاسوبك</title>" in html
    check("brand/title contract", "brand صوت+ + title phrase", f"ok={brand_ok}", brand_ok, line_of(html, "<title>"))
    bidi_ok = 'document.documentElement.dir = lang === "ar" ? "rtl" : "ltr"' in body and ".mono" in css and "direction: ltr" in css
    check("RTL/LTR switching + mono isolate", "dir rtl/ltr + .mono LTR isolate", f"switch={bidi_ok}", bidi_ok, css_line(".mono {"))
    cmd_ok = all((f"\\u2066{cmd}\\u2069" in html or f"\u2066{cmd}\u2069" in html) for cmd in ["sawt web", "sawt daemon", "sawt doctor"])
    check("commands isolated LTR", "sawt web/daemon/doctor wrapped in U+2066..U+2069", f"ok={cmd_ok}", cmd_ok, line_of(html, "sawt web"))
    locale_ok = "toLocaleString(lang)" not in html and "ar-EG" not in html and "toLocaleTimeString" not in html and "formatLogTime" in body
    check("ASCII runtime formatting", "no locale ar-EG/toLocaleString(lang); manual ASCII formatters", f"ok={locale_ok}", locale_ok, line_of(html, "function formatLogTime"))
    aria_count = body.count('aria-modal="true"')
    a11y_ok = aria_count >= 3 and 'role="alertdialog"' in body and "event.key !== \"Escape\"" in body and "event.target === $(\"deviceDialog\")" in body and "event.target === $(\"settingsDialog\")" in body and "event.target === $(\"shutdownDialog\")" in body
    check("dialog accessibility", "3 aria-modal dialogs, Escape, scrim click, focus return", f"aria_modal={aria_count}", a11y_ok, line_of(html, 'aria-modal="true"'))
    self_contained = not re.search(r"<script[^>]+src=|<link[^>]+stylesheet|@import|url\(\s*['\"]?https?:", html, re.I) and "onclick=" not in html
    check("self-contained/CSP compatible", "inline CSS/JS, no external fonts/scripts/images, no inline handlers", f"ok={self_contained}", self_contained, line_of(html, "<style>"))

    print(f"\nSummary: {checks - failures}/{checks} checks passed, {failures} failed.")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
