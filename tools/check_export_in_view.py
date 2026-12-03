#!/usr/bin/env python3
"""Check the HTML export of `inView` animations in a real browser.

A 400 x 4400 page holds three rectangles with one opacity animation each
(0 to 1, 300 ms, linear): `visible` near the top, and `far-once` and
`far-repeat` far below the first screen. Two more nodes sit even further down:
`mixed-repeat` (a long `mount` animation plus a repeating `inView` one) and
`mixed-once` (a repeating and a once `inView` animation on different
properties). The tool exports the document with the real HTML exporter
(`op-codegen`), serves it over http and checks, in headless Chromium:

  1. with the script, only the visible node has played;
  2. scrolling the far nodes into view starts them;
  3. scrolling back resets the repeating node, keeps the once node, and
     scrolling in again replays the repeating node;
  4. re-entering a node replays only its repeat animations: a `mount`
     animation keeps running and a finished once animation stays finished;
  5. without JavaScript every node shows its authored values;
  6. with reduced motion every node shows its authored values, no animation.

No check depends on a fixed sleep: after every scroll the tool waits for the
expected state (up to 5 s) and only then samples it.

Run from the repository root with the Rust 1.94 toolchain on PATH:

    OP_CHROMIUM=<path to a Chromium executable> python3 tools/check_export_in_view.py

`OP_CHROMIUM` is optional; without it Playwright uses its own browser.
Exits non-zero with a message on the first failed check.
"""

import functools
import http.server
import json
import os
import subprocess
import tempfile
import threading
from pathlib import Path

from playwright.sync_api import TimeoutError as PlaywrightTimeoutError
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
CASE = "in-view"
NODES = ["visible", "far-once", "far-repeat"]


def animation(trigger, prop, end, duration_ms, once=None):
    entry = {
        "trigger": trigger,
        "keyframes": [
            {"offset": 0, "values": {prop: 0}},
            {"offset": 1, "values": {prop: end}},
        ],
        "durationMs": duration_ms,
        "easing": "linear",
    }
    if once is not None:
        entry["once"] = once
    return entry


def node(node_id, y, animations):
    return {
        "type": "rectangle", "id": node_id,
        "x": 100, "y": y, "width": 100, "height": 100,
        "fill": [{"type": "solid", "color": "#000000"}],
        "animations": animations,
    }


def fade(node_id, y, once):
    return node(node_id, y, [animation("inView", "opacity", 1, 300, once)])


DOCUMENT = {
    "version": "1.1", "formatVersion": "1.1",
    "children": [{
        "type": "frame", "id": "page", "width": 400, "height": 4400,
        "children": [
            fade("visible", 100, True),
            fade("far-once", 3000, True),
            fade("far-repeat", 3200, False),
            # Mount animation (index 0) plus a repeating inView one (index 1).
            node("mixed-repeat", 3500, [
                animation("mount", "translateX", 10, 60000),
                animation("inView", "opacity", 1, 300, False),
            ]),
            # A repeating (index 0) and a once (index 1) inView animation.
            node("mixed-once", 3800, [
                animation("inView", "opacity", 1, 300, False),
                animation("inView", "translateX", 20, 300, True),
            ]),
        ],
    }],
}

WAIT_MS = 5000

STATE_JS = """
(id) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const style = getComputedStyle(element);
  return {
    opacity: parseFloat(style.opacity),
    inView: element.classList.contains('op-in-view'),
    animationName: style.animationName,
  };
}
"""


# State of one named animation of a node, or null when it does not exist.
ANIMATION_JS = """
([id, name]) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const found = element.getAnimations().find((a) => a.animationName === name);
  return found ? { time: found.currentTime, state: found.playState } : null;
}
"""

# Counts how often the named animation's time ever goes backwards, sampled on
# every frame. A replay (reset to 0) shows up as a decrease.
MONITOR_JS = """
([id, name]) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const found = element.getAnimations().find((a) => a.animationName === name);
  const key = `${id}/${name}`;
  window.__decreases = window.__decreases || {};
  window.__decreases[key] = 0;
  let last = found.currentTime;
  const sample = () => {
    const now = found.currentTime;
    if (now < last) window.__decreases[key] += 1;
    last = now;
    requestAnimationFrame(sample);
  };
  requestAnimationFrame(sample);
}
"""


def export_html(cases_file, directory):
    environment = dict(os.environ,
                       OP_MOTION_VECTORS=str(cases_file),
                       OP_MOTION_HTML_DIR=str(directory))
    result = subprocess.run(
        ["cargo", "test", "-p", "op-codegen", "-p", "op-figma", "--lib",
         "motion_vector_export_html", "--", "--ignored"],
        cwd=ROOT, env=environment, capture_output=True, text=True)
    if result.returncode != 0:
        raise SystemExit(f"FAIL: the HTML export failed\n{result.stdout}\n{result.stderr}")


def serve(directory):
    class QuietHandler(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    handler = functools.partial(QuietHandler, directory=str(directory))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def states(page):
    return {name: page.evaluate(STATE_JS, name) for name in NODES}


def wait_until(page, message, expression, arg=None):
    """Wait for `expression` to become truthy in the page, or fail."""
    try:
        page.wait_for_function(expression, arg=arg, timeout=WAIT_MS)
    except PlaywrightTimeoutError:
        raise SystemExit(f"FAIL: {message} (timed out after {WAIT_MS} ms)")


def animation_state(page, node_id, name):
    return page.evaluate(ANIMATION_JS, [node_id, name])


def decreases(page, node_id, name):
    return page.evaluate("(key) => window.__decreases[key]", f"{node_id}/{name}")


# Page-side conditions for `wait_until`; each takes `[id]` or `[id, name]`.
IN_VIEW_JS = """([id]) => document.querySelector(
  `[data-op-motion-node="${id}"]`).classList.contains('op-in-view')"""
OUT_OF_VIEW_JS = """([id]) => !document.querySelector(
  `[data-op-motion-node="${id}"]`).classList.contains('op-in-view')"""
FINISHED_JS = """([id, name]) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const found = element.getAnimations().find((a) => a.animationName === name);
  return !!found && found.playState === 'finished';
}"""
AT_START_JS = """([id, name]) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const found = element.getAnimations().find((a) => a.animationName === name);
  return !!found && found.currentTime === 0 && found.playState === 'paused';
}"""
SCRIPT_RAN_JS = """() => document.documentElement.classList.contains('op-in-view-js')"""


def scroll_to(page, y):
    page.evaluate(f"window.scrollTo(0, {y})")


def require(condition, message, detail=None):
    if not condition:
        suffix = f" (got {detail})" if detail is not None else ""
        raise SystemExit(f"FAIL: {message}{suffix}")
    print(f"ok: {message}")


def check_scripted(browser, url):
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    # The first observer callback reports every node at once, so once the
    # visible node is in view the far nodes have been reported too.
    wait_until(page, "scripted: the visible node starts", IN_VIEW_JS, ["visible"])
    wait_until(page, "scripted: the visible node finishes",
               "() => parseFloat(getComputedStyle(document.querySelector("
               "'[data-op-motion-node=\"visible\"]')).opacity) === 1")
    now = states(page)
    require(now["visible"]["opacity"] == 1 and now["visible"]["inView"],
            "scripted: the visible node played to opacity 1", now["visible"])
    for name in ("far-once", "far-repeat"):
        require(now[name]["opacity"] == 0 and not now[name]["inView"],
                f"scripted: {name} waits at opacity 0 below the first screen",
                now[name])

    scroll_to(page, 2800)
    for name in ("far-once", "far-repeat"):
        wait_until(page, f"scripted: {name} enters", IN_VIEW_JS, [name])
        wait_until(page, f"scripted: {name} finishes", FINISHED_JS,
                   [name, f"op-{name}-0"])
    now = states(page)
    for name in ("far-once", "far-repeat"):
        require(now[name]["opacity"] == 1 and now[name]["inView"],
                f"scripted: {name} plays after scrolling to it", now[name])

    scroll_to(page, 0)
    wait_until(page, "scripted: far-repeat leaves", OUT_OF_VIEW_JS, ["far-repeat"])
    wait_until(page, "scripted: far-repeat is held at its first keyframe",
               AT_START_JS, ["far-repeat", "op-far-repeat-0"])
    now = states(page)
    require(now["far-repeat"]["opacity"] == 0 and not now["far-repeat"]["inView"],
            "scripted: far-repeat is reset after leaving the screen",
            now["far-repeat"])
    require(now["far-once"]["opacity"] == 1 and now["far-once"]["inView"],
            "scripted: far-once keeps its played state", now["far-once"])

    # The reset animation is paused at 0, so its `finished` promise is pending
    # until a real replay runs it to the end.
    page.evaluate("""() => {
      const element = document.querySelector('[data-op-motion-node="far-repeat"]');
      const found = element.getAnimations()[0];
      window.__replayed = false;
      found.finished.then(() => { window.__replayed = true; });
    }""")
    scroll_to(page, 2800)
    wait_until(page, "scripted: far-repeat re-enters", IN_VIEW_JS, ["far-repeat"])
    wait_until(page, "scripted: far-repeat replays to its end",
               "() => window.__replayed === true")
    now = states(page)
    require(now["far-repeat"]["inView"],
            "scripted: far-repeat replays from the start on re-entry",
            now["far-repeat"])
    require(now["far-repeat"]["opacity"] == 1,
            "scripted: far-repeat ends at opacity 1 after the replay",
            now["far-repeat"])
    page.close()


def check_mixed_repeat(browser, url):
    """A mount animation beside a repeating inView one is not restarted."""
    node_id, mount, repeat = "mixed-repeat", "op-mixed-repeat-0", "op-mixed-repeat-1"
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    wait_until(page, "mixed-repeat: the script ran", SCRIPT_RAN_JS)
    page.evaluate(MONITOR_JS, [node_id, mount])
    scroll_to(page, 3400)
    wait_until(page, "mixed-repeat: enters", IN_VIEW_JS, [node_id])
    wait_until(page, "mixed-repeat: the repeat animation finishes", FINISHED_JS,
               [node_id, repeat])
    wait_until(page, "mixed-repeat: the mount animation runs for a while",
               "([id, name]) => document.querySelector("
               "`[data-op-motion-node=\"${id}\"]`).getAnimations()"
               ".find((a) => a.animationName === name).currentTime > 1000",
               [node_id, mount])
    before = animation_state(page, node_id, mount)
    require(before["time"] > 0 and before["state"] == "running",
            "mixed-repeat: the mount animation runs after the first entry", before)

    scroll_to(page, 0)
    wait_until(page, "mixed-repeat: leaves", OUT_OF_VIEW_JS, [node_id])
    wait_until(page, "mixed-repeat: the repeat animation is reset", AT_START_JS,
               [node_id, repeat])
    require(animation_state(page, node_id, mount)["time"] >= before["time"],
            "mixed-repeat: leaving does not reset the mount animation",
            animation_state(page, node_id, mount))

    scroll_to(page, 3400)
    wait_until(page, "mixed-repeat: re-enters", IN_VIEW_JS, [node_id])
    wait_until(page, "mixed-repeat: the repeat animation replays", FINISHED_JS,
               [node_id, repeat])
    after = animation_state(page, node_id, mount)
    require(after["time"] >= before["time"] and after["state"] == "running",
            "mixed-repeat: the mount animation keeps running after re-entry",
            {"before": before, "after": after})
    require(decreases(page, node_id, mount) == 0,
            "mixed-repeat: the mount animation never went backwards",
            decreases(page, node_id, mount))
    page.close()


def check_mixed_once(browser, url):
    """A finished once animation stays finished when its sibling replays."""
    node_id, repeat, once = "mixed-once", "op-mixed-once-0", "op-mixed-once-1"
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    wait_until(page, "mixed-once: the script ran", SCRIPT_RAN_JS)
    scroll_to(page, 3400)
    wait_until(page, "mixed-once: enters", IN_VIEW_JS, [node_id])
    for name in (repeat, once):
        wait_until(page, f"mixed-once: {name} finishes", FINISHED_JS,
                   [node_id, name])
    page.evaluate(MONITOR_JS, [node_id, once])
    require(animation_state(page, node_id, once)["time"] >= 300,
            "mixed-once: both animations played in full",
            animation_state(page, node_id, once))

    scroll_to(page, 0)
    wait_until(page, "mixed-once: leaves", OUT_OF_VIEW_JS, [node_id])
    wait_until(page, "mixed-once: the repeat animation is reset", AT_START_JS,
               [node_id, repeat])
    held = page.evaluate(STATE_JS, node_id)
    require(held["opacity"] == 0,
            "mixed-once: the repeat animation is back at opacity 0 off-screen",
            held)
    require(animation_state(page, node_id, once)["time"] >= 300,
            "mixed-once: the once animation is not reset off-screen",
            animation_state(page, node_id, once))

    # The reset animation is paused at 0, so its `finished` promise is pending
    # until a real replay runs it to the end.
    page.evaluate("""([id, name]) => {
      const element = document.querySelector(`[data-op-motion-node="${id}"]`);
      const found = element.getAnimations().find((a) => a.animationName === name);
      window.__replayed = false;
      found.finished.then(() => { window.__replayed = true; });
    }""", [node_id, repeat])
    scroll_to(page, 3400)
    wait_until(page, "mixed-once: re-enters", IN_VIEW_JS, [node_id])
    wait_until(page, "mixed-once: the repeat animation replays to its end",
               "() => window.__replayed === true")
    now = page.evaluate(STATE_JS, node_id)
    require(now["opacity"] == 1,
            "mixed-once: the repeat animation replays to opacity 1", now)
    require(animation_state(page, node_id, once)["time"] >= 300
            and decreases(page, node_id, once) == 0,
            "mixed-once: the once animation stays finished after re-entry",
            animation_state(page, node_id, once))
    page.close()


def check_without_javascript(browser, url):
    context = browser.new_context(java_script_enabled=False,
                                  viewport={"width": 800, "height": 600})
    page = context.new_page()
    page.goto(url, wait_until="load")
    # Playwright can still evaluate in a page whose own scripts are disabled;
    # the marker class proves the exported script did not run.
    marked = page.evaluate(
        "document.documentElement.classList.contains('op-in-view-js')")
    require(not marked, "no JavaScript: the exported script did not run")
    now = states(page)
    for name in NODES:
        require(now[name]["opacity"] == 1 and not now[name]["inView"],
                f"no JavaScript: {name} shows its authored opacity", now[name])
    context.close()


def check_reduced_motion(browser, url):
    context = browser.new_context(reduced_motion="reduce",
                                  viewport={"width": 800, "height": 600})
    page = context.new_page()
    page.goto(url, wait_until="load")
    now = states(page)
    for name in NODES:
        require(now[name]["opacity"] == 1 and now[name]["animationName"] == "none",
                f"reduced motion: {name} is static at opacity 1", now[name])
    context.close()


def main():
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        cases_file = scratch / "cases.json"
        cases_file.write_text(json.dumps(
            {"cases": [{"name": CASE, "document": DOCUMENT}]}))
        export_html(cases_file, scratch)
        server = serve(scratch)
        url = f"http://127.0.0.1:{server.server_address[1]}/{CASE}.html"
        launch = {}
        if os.environ.get("OP_CHROMIUM"):
            launch["executable_path"] = os.environ["OP_CHROMIUM"]
        try:
            with sync_playwright() as playwright:
                browser = playwright.chromium.launch(**launch)
                print(f"Chromium {browser.version}")
                check_scripted(browser, url)
                check_mixed_repeat(browser, url)
                check_mixed_once(browser, url)
                check_without_javascript(browser, url)
                check_reduced_motion(browser, url)
                browser.close()
        finally:
            server.shutdown()
    print("all in-view export checks passed")


if __name__ == "__main__":
    main()
