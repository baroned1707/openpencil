#!/usr/bin/env python3
"""Regenerate the browser-measured motion vectors.

Each case is a small OpenPencil document with one animated rectangle named
`subject`. The tool exports every document with the real HTML exporter
(`op-codegen`), loads it in headless Chromium, sets `animation.currentTime`
to each sample time (no waiting) and records the computed values. The result
is `crates/op-preview-core/tests/fixtures/motion-vectors.json`; a Rust test
compares Preview with it, and any other implementation of the motion can use
the same file.

Run from the repository root with the Rust 1.94 toolchain on PATH:

    OP_CHROMIUM=<path to a Chromium executable> python3 tools/motion_vectors.py

`OP_CHROMIUM` is optional; without it Playwright uses its own browser.

Regenerating with a different Chromium may change the last digits, which the
Rust tolerances absorb. The fixture must be regenerated whenever the HTML
exporter changes, because the Rust test does not run the exporter.
"""

import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "crates/op-preview-core/tests/fixtures/motion-vectors.json"
DEFAULT_TIMES = [0, 100, 250, 400, 500, 600, 750, 900, 1000, 1200]


def kf(offset, **values):
    return {"offset": offset, "values": values}


def subject_document(keyframes, easing="linear", duration=1000, delay=0,
                     iterations=1, fill_mode=None, opacity=None, rotation=None):
    animation = {
        "trigger": "mount",
        "keyframes": keyframes,
        "durationMs": duration,
        "easing": easing,
    }
    if delay:
        animation["delayMs"] = delay
    if iterations != 1:
        animation["iterations"] = iterations
    if fill_mode:
        animation["fillMode"] = fill_mode
    subject = {
        "type": "rectangle", "id": "subject",
        "x": 100, "y": 100, "width": 100, "height": 100,
        "fill": [{"type": "solid", "color": "#000000"}],
        "animations": [animation],
    }
    if opacity is not None:
        subject["opacity"] = opacity
    if rotation is not None:
        subject["rotation"] = rotation
    return {
        "version": "1.1", "formatVersion": "1.1",
        "children": [{"type": "frame", "id": "page", "width": 400,
                      "height": 400, "children": [subject]}],
    }


CASES = []


def case(name, keyframes, compare, times=None, **options):
    times = times or DEFAULT_TIMES
    # A finished animation with fill none cannot be sought backwards.
    assert times == sorted(times), f"{name}: sample times must be ascending"
    CASES.append({
        "name": name,
        "document": subject_document(keyframes, **options),
        "compare": compare,
        "times": times,
    })


FADE = [kf(0, opacity=0), kf(1, opacity=1)]
CURVE_TIMES = [0, 100, 250, 400, 500, 600, 750, 900, 1000]

# Sanity: behaviour both sides are expected to share already.
case("sanity-linear-opacity", FADE, ["opacity"])
case("sanity-standard-translate-pair",
     [kf(0, translateX=0, translateY=20), kf(1, translateX=100, translateY=0)],
     ["translateX", "translateY"], easing="standard")
case("sanity-delay", FADE, ["opacity"], delay=300,
     times=[0, 150, 300, 550, 1300, 1500])
case("sanity-fill-none-returns-to-authored", FADE, ["opacity"], delay=200,
     duration=500, fill_mode="none", opacity=0.6,
     times=[0, 100, 200, 450, 700, 900])
case("sanity-iterations", FADE, ["opacity"], duration=500, iterations=2,
     times=[0, 250, 500, 750, 1000, 1200])
case("sanity-rotation", [kf(0, rotation=0), kf(1, rotation=90)], ["rotation"])
case("sanity-scale", [kf(0, scaleX=1, scaleY=1), kf(1, scaleX=2, scaleY=0.5)],
     ["scaleX", "scaleY"])
case("sanity-fill-opaque",
     [kf(0, fill="#000000"), kf(1, fill="#ffffff")], ["fill"])
case("sanity-corner-radius",
     [kf(0, cornerRadius=0), kf(1, cornerRadius=40)], ["cornerRadius"])
case("sanity-named-easing-standard", FADE, ["opacity"], easing="standard",
     times=CURVE_TIMES)
case("sanity-bezier-overshoot-opacity-stays-clamped", FADE, ["opacity"],
     easing={"cubicBezier": [0.3, -0.6, 0.7, 1.6]}, times=CURVE_TIMES)

# B5: the CSS keyword curves.
for keyword in ["ease", "easeIn", "easeOut", "easeInOut"]:
    case(f"curve-{keyword}", FADE, ["opacity"], easing=keyword,
         times=CURVE_TIMES)

# B1: easing applies between each pair of keyframes.
case("multi-keyframe-standard",
     [kf(0, translateX=0), kf(0.5, translateX=100), kf(1, translateX=200)],
     ["translateX"], easing="standard")
case("multi-keyframe-ease-in-out-pulse",
     [kf(0, opacity=1), kf(0.5, opacity=0.3), kf(1, opacity=1)],
     ["opacity"], easing="easeInOut")

# B2: a property missing at the first or last keyframe uses the underlying value.
case("missing-first-keyframe",
     [kf(0, opacity=0), kf(0.5, opacity=1, translateX=100),
      kf(1, opacity=1, translateX=100)],
     ["opacity", "translateX"])
case("missing-last-keyframe",
     [kf(0, opacity=0, translateX=50), kf(0.5, opacity=0.5, translateX=100),
      kf(1, opacity=1)],
     ["opacity", "translateX"])

# B6: a custom bezier may overshoot.
case("bezier-overshoot-translate",
     [kf(0, translateX=0), kf(1, translateX=100)], ["translateX"],
     easing={"cubicBezier": [0.34, 1.56, 0.64, 1]},
     times=[0, 100, 200, 300, 400, 500, 700, 1000])

# B7: colours with different alpha interpolate premultiplied.
case("color-alpha-fade",
     [kf(0, fill="#ff000000"), kf(1, fill="#0000ffff")], ["fill"])
# Intermediate hues at low alpha expose a division by a small alpha.
case("color-alpha-fade-hue",
     [kf(0, fill="#ff800020"), kf(1, fill="#2060c0e0")], ["fill"])

# B3: composition order and authored rotation.
case("compose-rotation-and-nonuniform-scale",
     [kf(0, rotation=0, scaleX=1, scaleY=1),
      kf(1, rotation=45, scaleX=2, scaleY=0.5)],
     ["rotation", "scaleX", "scaleY"])
case("compose-translate-rotate-scale",
     [kf(0, translateX=0, translateY=0, rotation=0, scaleX=1, scaleY=1),
      kf(1, translateX=60, translateY=-40, rotation=30, scaleX=1.5, scaleY=0.75)],
     ["translateX", "translateY", "rotation", "scaleX", "scaleY"])
case("authored-rotation-survives-a-translate-animation",
     [kf(0, translateX=0), kf(1, translateX=100)],
     ["translateX", "rotation"], rotation=30)
case("sanity-authored-rotation-survives-an-opacity-animation",
     FADE, ["opacity", "rotation"], rotation=30)
case("sanity-animated-rotation-replaces-authored-rotation",
     [kf(0, rotation=0), kf(1, rotation=90)], ["rotation"], rotation=30)

MEASURE_JS = """
(t) => {
  for (const animation of document.getAnimations()) {
    animation.pause();
    animation.currentTime = t;
  }
  const element = document.querySelector('[data-op-motion-node="subject"]');
  const style = getComputedStyle(element);
  // getComputedStyle(el).transform ignores the individual translate, rotate
  // and scale properties, so compose them in CSS order: translate, rotate,
  // scale, then transform.
  const parts = (value) => value === 'none' ? [] : value.split(/\\s+/);
  const translate = parts(style.translate).map(parseFloat);
  const rotate = parts(style.rotate);
  const scale = parts(style.scale).map(parseFloat);
  const matrix = new DOMMatrix()
    .translateSelf(translate[0] || 0, translate[1] || 0)
    .rotateSelf(rotate.length ? parseFloat(rotate[0]) : 0)
    .scaleSelf(scale.length ? scale[0] : 1,
               scale.length > 1 ? scale[1] : (scale.length ? scale[0] : 1))
    .multiplySelf(new DOMMatrix(
      style.transform === 'none' ? undefined : style.transform));
  return {
    opacity: parseFloat(style.opacity),
    translateX: matrix.e,
    translateY: matrix.f,
    scaleX: Math.hypot(matrix.a, matrix.b),
    scaleY: Math.hypot(matrix.c, matrix.d),
    rotation: Math.atan2(matrix.b, matrix.a) * 180 / Math.PI,
    fill: style.backgroundColor,
    cornerRadius: parseFloat(style.borderTopLeftRadius) || 0,
  };
}
"""


def parse_color(text):
    """CSS colour text to [r, g, b, alpha], all on a 0 to 255 scale."""
    numbers = [float(n) for n in re.findall(r"-?\d+(?:\.\d+)?(?:e-?\d+)?", text)]
    if text.startswith("color("):  # color(srgb r g b / a), channels 0 to 1
        red, green, blue = (n * 255 for n in numbers[:3])
    else:
        red, green, blue = numbers[:3]
    alpha = numbers[3] if len(numbers) > 3 else 1.0
    return [round(red, 2), round(green, 2), round(blue, 2), round(alpha * 255, 2)]


def keep(case_compare, measured):
    values = {}
    for name in case_compare:
        value = measured[name]
        values[name] = parse_color(value) if name == "fill" else round(value, 4)
    return values


def export_html(vectors_file, directory):
    environment = dict(os.environ,
                       OP_MOTION_VECTORS=str(vectors_file),
                       OP_MOTION_HTML_DIR=str(directory))
    subprocess.run(
        ["cargo", "test", "-p", "op-codegen", "-p", "op-figma", "--lib",
         "motion_vector_export_html", "--", "--ignored"],
        cwd=ROOT, env=environment, check=True)


def main():
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        vectors_file = scratch / "cases.json"
        vectors_file.write_text(json.dumps({"cases": CASES}))
        export_html(vectors_file, scratch)
        launch = {}
        if os.environ.get("OP_CHROMIUM"):
            launch["executable_path"] = os.environ["OP_CHROMIUM"]
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(**launch)
            version = browser.version
            page = browser.new_page()
            for entry in CASES:
                page.set_content((scratch / f"{entry['name']}.html").read_text())
                # Right after load every case's animation is still active; a
                # page without one would record static numbers.
                running = page.evaluate("document.getAnimations().length")
                if running <= 0:
                    raise SystemExit(
                        f"{entry['name']}: the exported page has no CSS animation")
                entry["expected"] = {
                    str(t): keep(entry["compare"], page.evaluate(MEASURE_JS, t))
                    for t in entry["times"]
                }
            browser.close()
    FIXTURE.parent.mkdir(parents=True, exist_ok=True)
    FIXTURE.write_text(json.dumps(
        {"generatedWith": f"Chromium {version}", "cases": CASES}, indent=1) + "\n")
    print(f"wrote {FIXTURE.relative_to(ROOT)}: {len(CASES)} cases, Chromium {version}")


if __name__ == "__main__":
    main()
