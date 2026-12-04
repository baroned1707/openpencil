#!/usr/bin/env python3
"""Check the HTML export of `inView` animations in a real browser.

A 400 x 77600 page holds three rectangles with one opacity animation each
(0 to 1, 300 ms, linear): `visible` near the top, and `far-once` and
`far-repeat` far below the first screen. Two more nodes sit even further down:
`mixed-repeat` (a long `mount` animation plus a repeating `inView` one) and
`mixed-once` (a repeating and a once `inView` animation on different
properties). Three more test where an animation may start: `slide-left` and
`slide-edge` (first keyframe `translateX` off-screen) and `tall` (50 x 70000,
over a hundred windows high). Below all of them, `focus-delayed` (a 2 s delay),
a `focus-outer` frame holding `focus-inner`, and a repeating `focus-repeat`
(2 s delay) test keyboard focus. The tool exports the document with the real HTML exporter
(`op-codegen`), serves it over http and checks, in headless Chromium:

  1. with the script, only the visible node has played;
  2. scrolling the far nodes into view starts them;
  3. scrolling back resets the repeating node, keeps the once node, and
     scrolling in again replays the repeating node;
  4. re-entering a node replays only its repeat animations: a `mount`
     animation keeps running and a finished once animation stays finished;
  5. a node whose first keyframe is off-screen still starts and ends in place;
  6. a node taller than ten windows starts once 10% of the window shows it;
  7. without JavaScript every node shows its authored values;
  8. with reduced motion every node shows its authored values, no animation;
  9. keyboard focus on a delayed node reveals it at once, without its delay;
 10. keyboard focus on a nested node also reveals its animated ancestor;
 11. a repeating node that holds focus stays revealed and unreset when it is
     only partly visible or out of view; once focus is gone, the next leave
     drops the reveal and the next entry replays with the original delay;
 12. with reduced motion, keyboard focus starts no animation.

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


def animation(trigger, prop, end, duration_ms, once=None, start=0, delay_ms=0):
    entry = {
        "trigger": trigger,
        "keyframes": [
            {"offset": 0, "values": {prop: start}},
            {"offset": 1, "values": {prop: end}},
        ],
        "durationMs": duration_ms,
        "easing": "linear",
    }
    if once is not None:
        entry["once"] = once
    if delay_ms:
        entry["delayMs"] = delay_ms
    return entry


def node(node_id, y, animations, x=100, width=100, height=100):
    return {
        "type": "rectangle", "id": node_id,
        "x": x, "y": y, "width": width, "height": height,
        "fill": [{"type": "solid", "color": "#000000"}],
        "animations": animations,
    }


def fade(node_id, y, once):
    return node(node_id, y, [animation("inView", "opacity", 1, 300, once)])


# Vertical positions of the nodes that slide in or are very tall. Each one has
# its own scroll offset (see the `*_SCROLL` values) at which no other node of
# the page is inside the 800 x 600 window.
SLIDE_LEFT_Y = 4500
SLIDE_EDGE_Y = 5000
TALL_Y = 6000
TALL_HEIGHT = 70000
SLIDE_LEFT_SCROLL = 4300
SLIDE_EDGE_SCROLL = 4800
# Window 5500..6100 shows 100 px of the tall node: 0.14% of its height, but more
# than 10% of the window height. 5430 shows only 30 px (5% of the window).
TALL_SCROLL = 5500
TALL_BARELY_SCROLL = 5430
# The focus nodes sit below the tall node and far from every scroll window
# above, so only keyboard focus (never scrolling) can reveal them.
FOCUS_Y = TALL_Y + TALL_HEIGHT + 200
FOCUS_NESTED_Y = FOCUS_Y + 200
FOCUS_DELAY_MS = 2000
FOCUS_REPEAT_Y = FOCUS_NESTED_Y + 800
FOCUS_REPEAT_SCROLL = FOCUS_REPEAT_Y - 200
# The window ends 5 px below the node's top: 5% of its height, under the 10%
# threshold, and under a tenth of the window height too.
FOCUS_REPEAT_PARTLY_SCROLL = FOCUS_REPEAT_Y - 595
PAGE_HEIGHT = FOCUS_REPEAT_Y + 600

DOCUMENT = {
    "version": "1.1", "formatVersion": "1.1",
    "children": [{
        "type": "frame", "id": "page", "width": 400, "height": PAGE_HEIGHT,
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
            # The first keyframe is far off-screen to the left: the node's
            # transformed box never meets the window while it is held there.
            node("slide-left", SLIDE_LEFT_Y, [
                animation("inView", "translateX", 0, 300, True, start=-1000),
            ]),
            # Slides in from the left edge by its own width.
            node("slide-edge", SLIDE_EDGE_Y, [
                animation("inView", "translateX", 0, 300, True, start=-100),
            ], x=0),
            # 50 x 70000: its area never reaches 10% of the window area, and one 1% step
            # of its height (700 px) is already more than a tenth of the window.
            node("tall", TALL_Y, [animation("inView", "opacity", 1, 300, True)],
                 x=250, width=50, height=TALL_HEIGHT),
            # A delayed node: only focus can show it before the delay is over.
            node("focus-delayed", FOCUS_Y, [
                animation("inView", "opacity", 1, 300, True, delay_ms=FOCUS_DELAY_MS),
            ]),
            # An animated container with an animated child: focusing the child
            # must reveal the container too.
            dict(node("focus-outer", FOCUS_NESTED_Y, [
                animation("inView", "opacity", 1, 300, True, delay_ms=FOCUS_DELAY_MS),
            ]), type="frame", children=[
                node("focus-inner", 0, [
                    animation("inView", "opacity", 1, 300, True, delay_ms=FOCUS_DELAY_MS),
                ], x=0),
            ]),
            # A repeating delayed node: it must give up the focus reveal on leaving.
            node("focus-repeat", FOCUS_REPEAT_Y, [
                animation("inView", "opacity", 1, 300, False, delay_ms=FOCUS_DELAY_MS),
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
# Left edge of the node's border box in the window (transforms and running
# animations included) and its computed `translate`.
RECT_JS = """(id) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const rect = element.getBoundingClientRect();
  return { left: rect.left, translate: getComputedStyle(element).translate };
}"""
# Box of the node's probe (the element just before it) next to the box of the
# node itself.
PROBE_JS = """(id) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const probe = element.previousElementSibling;
  const a = probe.getBoundingClientRect();
  const b = element.getBoundingClientRect();
  return {
    isProbe: probe.hasAttribute('data-op-in-view-probe'),
    probe: [a.left, a.top, a.width, a.height],
    element: [b.left, b.top, b.width, b.height],
  };
}"""
# Two animation frames: an IntersectionObserver callback caused by a scroll
# has been delivered by then.
TWO_FRAMES_JS = """() => new Promise((resolve) => requestAnimationFrame(
  () => requestAnimationFrame(resolve)))"""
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


def check_slide(browser, url, node_id, scroll, expected_left):
    """A node whose first keyframe is off-screen still starts and ends in place."""
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    wait_until(page, f"{node_id}: the script ran", SCRIPT_RAN_JS)
    held = page.evaluate(STATE_JS, node_id)
    require(not held["inView"], f"{node_id}: waits before it is scrolled to", held)
    scroll_to(page, scroll)
    wait_until(page, f"{node_id}: enters", IN_VIEW_JS, [node_id])
    wait_until(page, f"{node_id}: finishes", FINISHED_JS,
               [node_id, f"op-{node_id}-0"])
    rect = page.evaluate(RECT_JS, node_id)
    require(abs(rect["left"] - expected_left) < 1 and rect["translate"] in ("0px", "none"),
            f"{node_id}: ends at its final pose", rect)
    # Finished, the node has no transform left, so its box is the probe's box.
    boxes = page.evaluate(PROBE_JS, node_id)
    require(boxes["isProbe"] and all(
                abs(a - b) < 1 for a, b in zip(boxes["probe"], boxes["element"])),
            f"{node_id}: the probe has the node's untransformed box", boxes)
    page.close()


def check_tall(browser, url):
    """A node far taller than the window starts once 10% of the window shows it."""
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    wait_until(page, "tall: the script ran", SCRIPT_RAN_JS)
    scroll_to(page, TALL_BARELY_SCROLL)
    page.evaluate(TWO_FRAMES_JS)
    barely = page.evaluate(STATE_JS, "tall")
    require(not barely["inView"] and barely["opacity"] == 0,
            "tall: 30 px (5% of the window) is not enough", barely)
    scroll_to(page, TALL_SCROLL)
    wait_until(page, "tall: enters with 100 px visible", IN_VIEW_JS, ["tall"])
    wait_until(page, "tall: finishes", FINISHED_JS, ["tall", "op-tall-0"])
    now = page.evaluate(STATE_JS, "tall")
    require(now["opacity"] == 1, "tall: ends at opacity 1", now)
    page.close()


FOCUS_CLASSES_JS = """(id) => {
  const classes = document.querySelector(`[data-op-motion-node="${id}"]`).classList;
  return {
    inView: classes.contains('op-in-view'),
    focus: classes.contains('op-in-view-focus'),
  };
}"""
FOCUSED_JS = """([id]) => document.querySelector(
  `[data-op-motion-node="${id}"]`).classList.contains('op-in-view-focus')"""
ANIMATION_DELAY_JS = """(id) => getComputedStyle(
  document.querySelector(`[data-op-motion-node="${id}"]`)).animationDelay"""
FOCUS_JS = """(id) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  element.tabIndex = 0;
  element.focus({ preventScroll: true });
  return document.activeElement === element;
}"""
RUNNING_JS = """([id, name]) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  return element.getAnimations().some((a) => a.animationName === name
    && (a.playState === 'running' || a.playState === 'finished'));
}"""


def check_focus(browser, url):
    """Focus reveals a delayed inView node at once, without its delay."""
    node_id = "focus-delayed"
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    wait_until(page, "focus: the script ran", SCRIPT_RAN_JS)
    # The first observer callback reports every node at once; focusing before
    # it could let that callback undo the reveal.
    wait_until(page, "focus: the first observer callback arrived", IN_VIEW_JS, ["visible"])
    before = page.evaluate(FOCUS_CLASSES_JS, node_id)
    require(not before["inView"] and not before["focus"],
            "focus: focus-delayed does not start before focus", before)
    delay = page.evaluate(ANIMATION_DELAY_JS, node_id)
    require(delay.split(",")[0].strip() == "2s",
            "focus: focus-delayed carries its 2 s delay before focus", delay)
    require(page.evaluate(FOCUS_JS, node_id), "focus: the node took keyboard focus")
    wait_until(page, "focus: focus reveals the node", FOCUSED_JS, [node_id])
    delay = page.evaluate(ANIMATION_DELAY_JS, node_id)
    require(delay.split(",")[0].strip() == "0s",
            "focus: focus drops the delay of a delayed node", delay)
    wait_until(page, "focus: the animation runs", RUNNING_JS,
               [node_id, f"op-{node_id}-0"])
    now = page.evaluate(FOCUS_CLASSES_JS, node_id)
    require(now["inView"] and now["focus"],
            "focus: focus reveals a delayed inView node at once", now)
    page.close()


def check_focus_ancestor(browser, url):
    """Focus on a nested inView node also reveals its animated ancestor."""
    outer, inner = "focus-outer", "focus-inner"
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    wait_until(page, "focus ancestor: the script ran", SCRIPT_RAN_JS)
    wait_until(page, "focus ancestor: the first observer callback arrived",
               IN_VIEW_JS, ["visible"])
    nested = page.evaluate(
        """([outer, inner]) => document.querySelector(
          `[data-op-motion-node="${outer}"]`).contains(document.querySelector(
          `[data-op-motion-node="${inner}"]`))""", [outer, inner])
    require(nested, "focus ancestor: the inner node sits inside the outer one")
    for name in (outer, inner):
        before = page.evaluate(FOCUS_CLASSES_JS, name)
        require(not before["inView"] and not before["focus"],
                f"focus ancestor: {name} does not start before focus", before)
    require(page.evaluate(FOCUS_JS, inner),
            "focus ancestor: the inner node took keyboard focus")
    for name in (inner, outer):
        wait_until(page, f"focus ancestor: focus reveals {name}", FOCUSED_JS, [name])
        now = page.evaluate(FOCUS_CLASSES_JS, name)
        require(now["inView"] and now["focus"],
                f"focus ancestor: {name} carries both reveal classes", now)
        delay = page.evaluate(ANIMATION_DELAY_JS, name)
        require(delay.split(",")[0].strip() == "0s",
                f"focus ancestor: {name} lost its delay", delay)
    page.close()


UNFOCUSED_JS = """([id]) => !document.querySelector(
  `[data-op-motion-node="${id}"]`).classList.contains('op-in-view-focus')"""
BLUR_JS = """() => document.activeElement.blur()"""


def check_focus_release(browser, url):
    """A focused repeating node stays revealed; an unfocused one is released."""
    node_id, name = "focus-repeat", "op-focus-repeat-0"
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    wait_until(page, "focus release: the script ran", SCRIPT_RAN_JS)
    wait_until(page, "focus release: the first observer callback arrived",
               IN_VIEW_JS, ["visible"])
    require(page.evaluate(FOCUS_JS, node_id),
            "focus release: the node took keyboard focus")
    wait_until(page, "focus release: focus reveals the node", FOCUSED_JS, [node_id])
    scroll_to(page, FOCUS_REPEAT_SCROLL)
    wait_until(page, "focus release: the node plays to its end", FINISHED_JS,
               [node_id, name])

    # (ii) Only 5% of the node's height is visible, below the 10% threshold:
    # the observer reports it as left, but a focused node must not fade back.
    scroll_to(page, FOCUS_REPEAT_PARTLY_SCROLL)
    for round_number in range(3):
        page.evaluate(TWO_FRAMES_JS)
        sample = page.evaluate(STATE_JS, node_id)
        require(sample["opacity"] == 1 and sample["inView"],
                f"focus release: a partly visible focused node keeps opacity 1 "
                f"(sample {round_number + 1})", sample)

    # (i) Out of view with focus inside: not hidden, not reset, not replayed.
    scroll_to(page, 0)
    for round_number in range(3):
        page.evaluate(TWO_FRAMES_JS)
        held = page.evaluate(FOCUS_CLASSES_JS, node_id)
        played = animation_state(page, node_id, name)
        require(held["inView"] and held["focus"]
                and played["state"] == "finished" and played["time"] >= 300,
                f"focus release: a focused node out of view keeps its classes and "
                f"its finished animation (sample {round_number + 1})",
                {"classes": held, "animation": played})

    # (iii) Focus leaves while the node is off-screen. Known limitation: the
    # next re-entry does not replay and the node keeps its reveal ...
    page.evaluate(BLUR_JS)
    scroll_to(page, FOCUS_REPEAT_SCROLL)
    page.evaluate(TWO_FRAMES_JS)
    kept = page.evaluate(FOCUS_CLASSES_JS, node_id)
    played = animation_state(page, node_id, name)
    require(kept["focus"] and played["state"] == "finished",
            "focus release: the first re-entry after an off-screen blur does not replay",
            {"classes": kept, "animation": played})
    # ... and the leave after that releases the class and resets the animation.
    scroll_to(page, 0)
    wait_until(page, "focus release: the node leaves again", OUT_OF_VIEW_JS, [node_id])
    wait_until(page, "focus release: leaving without focus drops the reveal",
               UNFOCUSED_JS, [node_id])
    wait_until(page, "focus release: the animation is back at its start",
               AT_START_JS, [node_id, name])
    delay = page.evaluate(ANIMATION_DELAY_JS, node_id)
    require(delay.split(",")[0].strip() == "2s",
            "focus release: the original delay is back after leaving", delay)

    page.evaluate("""([id, name]) => {
      const element = document.querySelector(`[data-op-motion-node="${id}"]`);
      const found = element.getAnimations().find((a) => a.animationName === name);
      window.__replayed = false;
      found.finished.then(() => { window.__replayed = true; });
    }""", [node_id, name])
    scroll_to(page, FOCUS_REPEAT_SCROLL)
    wait_until(page, "focus release: the node re-enters again", IN_VIEW_JS, [node_id])
    wait_until(page, "focus release: the animation replays to its end",
               "() => window.__replayed === true")
    played = animation_state(page, node_id, name)
    require(played["time"] >= FOCUS_DELAY_MS + 300,
            "focus release: the replay waited for the original delay", played)
    page.close()


def check_focus_reduced_motion(browser, url):
    """With reduced motion, keyboard focus starts no animation."""
    node_id = "focus-delayed"
    context = browser.new_context(reduced_motion="reduce",
                                  viewport={"width": 800, "height": 600})
    page = context.new_page()
    page.goto(url)
    wait_until(page, "focus reduced motion: the script ran", SCRIPT_RAN_JS)
    wait_until(page, "focus reduced motion: the first observer callback arrived",
               IN_VIEW_JS, ["visible"])
    require(page.evaluate(FOCUS_JS, node_id),
            "focus reduced motion: the node took keyboard focus")
    wait_until(page, "focus reduced motion: focus reaches the node", FOCUSED_JS, [node_id])
    now = page.evaluate(STATE_JS, node_id)
    running = page.evaluate(
        """(id) => document.querySelector(`[data-op-motion-node="${id}"]`)
          .getAnimations().filter((a) => a.playState === 'running').length""", node_id)
    require(now["animationName"] == "none" and running == 0,
            "focus reduced motion: focus starts no animation", {"state": now, "running": running})
    context.close()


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
                check_slide(browser, url, "slide-left", SLIDE_LEFT_SCROLL, 100)
                check_slide(browser, url, "slide-edge", SLIDE_EDGE_SCROLL, 0)
                check_tall(browser, url)
                check_focus(browser, url)
                check_focus_ancestor(browser, url)
                check_focus_release(browser, url)
                check_focus_reduced_motion(browser, url)
                check_without_javascript(browser, url)
                check_reduced_motion(browser, url)
                browser.close()
        finally:
            server.shutdown()
    print("all in-view export checks passed")


if __name__ == "__main__":
    main()
