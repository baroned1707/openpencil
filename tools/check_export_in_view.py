#!/usr/bin/env python3
"""Check the HTML export of `inView` animations in a real browser.

The export keeps every `inView` animation paused on its first keyframe (inline
`animation: ... paused`), marks the node `data-op-in-view="<name>[:once] ..."`
and ships one `<script>` that observes the nodes and plays the named CSS
animations through the Web Animations API (`document.getAnimations()`). Nothing
is a class or a stylesheet rule, so every check here reads animation state:
`playState`, `currentTime`, the effect's `delay`, and the computed opacity.

A 400 x 77600 page holds three rectangles with one opacity animation each
(0 to 1, 300 ms, linear): `visible` near the top, and `far-once` and
`far-repeat` far below the first screen. Two more nodes sit even further down:
`mixed-repeat` (a long `mount` animation plus a repeating `inView` one) and
`mixed-once` (a repeating and a once `inView` animation on different
properties). `slide-left` and `slide-edge` (first keyframe `translateX`
off-screen) test where an animation may start, `tall` (50 x 70000, over a
hundred windows high) probes the 10% rule. Below all of them, `focus-delayed`
(a 2 s delay), a `focus-outer` frame holding `focus-inner`, and a repeating
`focus-repeat` (2 s delay) test keyboard focus. `rotated` (rotation 30, a
`translateX` mount animation and a three-property transition) tests the plain
CSS mapping. The tool exports the document with the real HTML exporter
(`op-codegen`), serves it over http and checks, in headless Chromium:

  1. with the script, only the visible node has played; the far nodes are
     paused on their first keyframe, at opacity 0;
  2. scrolling the far nodes into view plays them to the end;
  3. scrolling back rewinds the repeating node, keeps the once node, and
     scrolling in again replays the repeating node;
  4. re-entering a node replays only its repeat animations: a `mount`
     animation keeps running and a finished once animation stays finished;
  5. a node whose first keyframe is off-screen still starts and ends in place
     (the observer watches an untransformed probe, not the animated node);
  6. a node taller than ten windows starts once 10% of the WINDOW height shows
     it (Preview's rule is 10% of the node's height; the export deliberately
     deviates for such nodes, which could never reach it), and 5% is not
     enough;
  7. without JavaScript the `<noscript>` rule plays every animation, so no
     node stays hidden on its first keyframe;
  8. with reduced motion every node is at its final state (opacity 1) with
     zero-length animations, with and without JavaScript, even a node that
     was never scrolled to;
  9. keyboard focus on a delayed node plays it at once, with delay 0;
 10. keyboard focus on a nested node also plays its animated ancestor;
 11. a repeating node that holds focus stays played when it is only partly
     visible or out of view; once focus is gone, the next leave rewinds it
     and restores the original delay, and the next entry replays with it;
 12. with reduced motion, keyboard focus leaves the node at its final state
     and starts no animation with a length;
 13. an authored rotation survives a translate animation, and a transition
     with several properties is valid CSS (computed `transition-property`).

No check depends on a fixed sleep: after every scroll the tool waits for the
expected state (up to 5 s) and only then samples it.

Run from the repository root with the Rust toolchain on PATH:

    OP_CHROMIUM=<path to a Chromium executable> python3 tools/check_export_in_view.py

`OP_CHROMIUM` is optional; without it Playwright uses its own browser.
Exits non-zero with a message on the first failed check.
"""

import functools
import http.server
import json
import math
import os
import subprocess
import tempfile
import threading
import time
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


def node(node_id, y, animations, x=100, width=100, height=100, **extra):
    return {
        "type": "rectangle", "id": node_id,
        "x": x, "y": y, "width": width, "height": height,
        "fill": [{"type": "solid", "color": "#000000"}],
        "animations": animations,
        **extra,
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
# above, so only keyboard focus (never scrolling) can start them.
FOCUS_Y = TALL_Y + TALL_HEIGHT + 200
FOCUS_NESTED_Y = FOCUS_Y + 200
FOCUS_DELAY_MS = 2000
FOCUS_REPEAT_Y = FOCUS_NESTED_Y + 800
FOCUS_REPEAT_SCROLL = FOCUS_REPEAT_Y - 200
# The window ends 5 px below the node's top: 5% of the node, under the 10%
# threshold.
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
            # 50 x 70000: its height never reaches 10% in one window, and one 1% step
            # of its height (700 px) is already more than a tenth of the window.
            node("tall", TALL_Y, [animation("inView", "opacity", 1, 300, True)],
                 x=250, width=50, height=TALL_HEIGHT),
            # A delayed node: only focus can start it before the delay is over.
            node("focus-delayed", FOCUS_Y, [
                animation("inView", "opacity", 1, 300, True, delay_ms=FOCUS_DELAY_MS),
            ]),
            # An animated container with an animated child: focusing the child
            # must start the container too.
            dict(node("focus-outer", FOCUS_NESTED_Y, [
                animation("inView", "opacity", 1, 300, True, delay_ms=FOCUS_DELAY_MS),
            ]), type="frame", children=[
                node("focus-inner", 0, [
                    animation("inView", "opacity", 1, 300, True, delay_ms=FOCUS_DELAY_MS),
                ], x=0),
            ]),
            # A repeating delayed node: it must get its delay back on rewinding.
            node("focus-repeat", FOCUS_REPEAT_Y, [
                animation("inView", "opacity", 1, 300, False, delay_ms=FOCUS_DELAY_MS),
            ]),
            # Authored rotation + a translate mount animation + a transition
            # with several properties (inside the first screen).
            node("rotated", 300, [animation("mount", "translateX", 40, 300)],
                 x=300, rotation=30,
                 transition={"durationMs": 150, "easing": "linear",
                             "properties": ["opacity", "fill", "translateX"]}),
        ],
    }],
}

WAIT_MS = 5000

# One named animation of a node, or null.
ANIMATION_JS = """
([id, name]) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const found = element.getAnimations().find((a) => a.animationName === name);
  if (!found) return null;
  const timing = found.effect.getTiming();
  return { time: found.currentTime, state: found.playState,
           delay: timing.delay, duration: timing.duration };
}
"""

# Computed look of a node: opacity and its first animation's computed length.
STATE_JS = """
(id) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const style = getComputedStyle(element);
  return {
    opacity: parseFloat(style.opacity),
    duration: style.animationDuration.split(",")[0].trim(),
    playState: style.animationPlayState.split(",")[0].trim(),
  };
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

# Page-side conditions for `wait_until`; each takes `[id, name]`.
_FIND = """const found = document.querySelector(`[data-op-motion-node="${id}"]`)
    .getAnimations().find((a) => a.animationName === name);"""
STARTED_JS = f"""([id, name]) => {{
  {_FIND}
  return !!found && (found.playState === 'running' || found.playState === 'finished');
}}"""
FINISHED_JS = f"""([id, name]) => {{
  {_FIND}
  return !!found && found.playState === 'finished';
}}"""
AT_START_JS = f"""([id, name]) => {{
  {_FIND}
  return !!found && found.currentTime === 0 && found.playState === 'paused';
}}"""
DELAY_IS_JS = f"""([id, name, delay]) => {{
  {_FIND}
  return !!found && found.effect.getTiming().delay === delay;
}}"""
# Resolves once the named animation has finished a real run.
WATCH_FINISH_JS = f"""([id, name]) => {{
  {_FIND}
  window.__replayed = false;
  found.finished.then(() => {{ window.__replayed = true; }});
}}"""
SCRIPT_RAN_JS = """() => document.querySelector('[data-op-in-view-probe]') !== null"""
# Left edge of the node's border box in the window (transforms and running
# animations included) and its computed `transform`.
RECT_JS = """(id) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  const rect = element.getBoundingClientRect();
  return { left: rect.left, transform: getComputedStyle(element).transform };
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
FOCUS_JS = """(id) => {
  const element = document.querySelector(`[data-op-motion-node="${id}"]`);
  element.tabIndex = 0;
  element.focus({ preventScroll: true });
  return document.activeElement === element;
}"""
BLUR_JS = """() => document.activeElement.blur()"""
RUNNING_COUNT_JS = """(id) => document.querySelector(`[data-op-motion-node="${id}"]`)
  .getAnimations().filter((a) => a.playState === 'running').length"""
COMPUTED_JS = """([id, property]) => getComputedStyle(
  document.querySelector(`[data-op-motion-node="${id}"]`))[property]"""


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


def wait_until(page, message, expression, arg=None):
    """Wait for `expression` to become truthy in the page, or fail."""
    try:
        page.wait_for_function(expression, arg=arg, timeout=WAIT_MS)
    except PlaywrightTimeoutError:
        raise SystemExit(f"FAIL: {message} (timed out after {WAIT_MS} ms)")


def poll_until(page, message, expression, arg=None):
    """Like `wait_until`, but polls with `evaluate`: `wait_for_function` does
    not run in a page whose own scripts are disabled."""
    deadline = time.monotonic() + WAIT_MS / 1000
    while time.monotonic() < deadline:
        if page.evaluate(expression, arg):
            return
        time.sleep(0.05)
    raise SystemExit(f"FAIL: {message} (timed out after {WAIT_MS} ms)")


def animation_state(page, node_id, name):
    return page.evaluate(ANIMATION_JS, [node_id, name])


def first_animation(node_id):
    return f"op-{node_id}-0"


def decreases(page, node_id, name):
    return page.evaluate("(key) => window.__decreases[key]", f"{node_id}/{name}")


def scroll_to(page, y):
    page.evaluate(f"window.scrollTo(0, {y})")


def require(condition, message, detail=None):
    if not condition:
        suffix = f" (got {detail})" if detail is not None else ""
        raise SystemExit(f"FAIL: {message}{suffix}")
    print(f"ok: {message}")


def open_page(browser, url, label, **context_options):
    context = browser.new_context(viewport={"width": 800, "height": 600}, **context_options)
    page = context.new_page()
    page.goto(url)
    return context, page


def wait_for_script(page, label):
    """The script ran, and its first observer callback has reported every node."""
    wait_until(page, f"{label}: the script ran", SCRIPT_RAN_JS)
    wait_until(page, f"{label}: the first observer callback arrived",
               STARTED_JS, ["visible", first_animation("visible")])


def replay_to_the_end(page, node_id, name, label):
    page.evaluate(WATCH_FINISH_JS, [node_id, name])
    return lambda: wait_until(page, f"{label}: the animation replays to its end",
                              "() => window.__replayed === true")


def check_scripted(browser, url):
    context, page = open_page(browser, url, "scripted")
    wait_for_script(page, "scripted")
    wait_until(page, "scripted: the visible node finishes", FINISHED_JS,
               ["visible", first_animation("visible")])
    now = page.evaluate(STATE_JS, "visible")
    require(now["opacity"] == 1, "scripted: the visible node played to opacity 1", now)
    for name in ("far-once", "far-repeat"):
        held = animation_state(page, name, first_animation(name))
        look = page.evaluate(STATE_JS, name)
        require(held["state"] == "paused" and held["time"] == 0 and look["opacity"] == 0,
                f"scripted: {name} is paused on its first keyframe below the first screen",
                {"animation": held, "look": look})

    scroll_to(page, 2800)
    for name in ("far-once", "far-repeat"):
        wait_until(page, f"scripted: {name} plays to its end", FINISHED_JS,
                   [name, first_animation(name)])
        look = page.evaluate(STATE_JS, name)
        require(look["opacity"] == 1,
                f"scripted: {name} ends at opacity 1 after scrolling to it", look)

    scroll_to(page, 0)
    wait_until(page, "scripted: far-repeat is rewound after leaving",
               AT_START_JS, ["far-repeat", first_animation("far-repeat")])
    look = page.evaluate(STATE_JS, "far-repeat")
    require(look["opacity"] == 0, "scripted: far-repeat is back at opacity 0", look)
    once = animation_state(page, "far-once", first_animation("far-once"))
    require(once["state"] == "finished" and
            page.evaluate(STATE_JS, "far-once")["opacity"] == 1,
            "scripted: far-once keeps its played state", once)

    # The rewound animation is paused at 0, so its `finished` promise is pending
    # until a real replay runs it to the end.
    wait_replayed = replay_to_the_end(page, "far-repeat", first_animation("far-repeat"),
                                      "scripted")
    scroll_to(page, 2800)
    wait_replayed()
    look = page.evaluate(STATE_JS, "far-repeat")
    require(look["opacity"] == 1, "scripted: far-repeat replays to opacity 1", look)
    context.close()


def check_mixed_repeat(browser, url):
    """A mount animation beside a repeating inView one is not restarted."""
    node_id, mount, repeat = "mixed-repeat", "op-mixed-repeat-0", "op-mixed-repeat-1"
    context, page = open_page(browser, url, "mixed-repeat")
    wait_for_script(page, "mixed-repeat")
    page.evaluate(MONITOR_JS, [node_id, mount])
    scroll_to(page, 3400)
    wait_until(page, "mixed-repeat: the repeat animation plays", FINISHED_JS, [node_id, repeat])
    wait_until(page, "mixed-repeat: the mount animation runs for a while",
               "([id, name]) => document.querySelector("
               "`[data-op-motion-node=\"${id}\"]`).getAnimations()"
               ".find((a) => a.animationName === name).currentTime > 1000",
               [node_id, mount])
    before = animation_state(page, node_id, mount)
    require(before["time"] > 0 and before["state"] == "running",
            "mixed-repeat: the mount animation runs after the first entry", before)

    scroll_to(page, 0)
    wait_until(page, "mixed-repeat: the repeat animation is rewound", AT_START_JS,
               [node_id, repeat])
    require(animation_state(page, node_id, mount)["time"] >= before["time"],
            "mixed-repeat: leaving does not rewind the mount animation",
            animation_state(page, node_id, mount))

    scroll_to(page, 3400)
    wait_until(page, "mixed-repeat: the repeat animation replays", FINISHED_JS,
               [node_id, repeat])
    after = animation_state(page, node_id, mount)
    require(after["time"] >= before["time"] and after["state"] == "running",
            "mixed-repeat: the mount animation keeps running after re-entry",
            {"before": before, "after": after})
    require(decreases(page, node_id, mount) == 0,
            "mixed-repeat: the mount animation never went backwards",
            decreases(page, node_id, mount))
    context.close()


def check_mixed_once(browser, url):
    """A finished once animation stays finished when its sibling replays."""
    node_id, repeat, once = "mixed-once", "op-mixed-once-0", "op-mixed-once-1"
    context, page = open_page(browser, url, "mixed-once")
    wait_for_script(page, "mixed-once")
    scroll_to(page, 3400)
    for name in (repeat, once):
        wait_until(page, f"mixed-once: {name} finishes", FINISHED_JS, [node_id, name])
    page.evaluate(MONITOR_JS, [node_id, once])
    require(animation_state(page, node_id, once)["time"] >= 300,
            "mixed-once: both animations played in full",
            animation_state(page, node_id, once))

    scroll_to(page, 0)
    wait_until(page, "mixed-once: the repeat animation is rewound", AT_START_JS,
               [node_id, repeat])
    held = page.evaluate(STATE_JS, node_id)
    require(held["opacity"] == 0,
            "mixed-once: the repeat animation is back at opacity 0 off-screen", held)
    require(animation_state(page, node_id, once)["time"] >= 300,
            "mixed-once: the once animation is not rewound off-screen",
            animation_state(page, node_id, once))

    wait_replayed = replay_to_the_end(page, node_id, repeat, "mixed-once")
    scroll_to(page, 3400)
    wait_replayed()
    now = page.evaluate(STATE_JS, node_id)
    require(now["opacity"] == 1, "mixed-once: the repeat animation replays to opacity 1", now)
    require(animation_state(page, node_id, once)["time"] >= 300
            and decreases(page, node_id, once) == 0,
            "mixed-once: the once animation stays finished after re-entry",
            animation_state(page, node_id, once))
    context.close()


def check_slide(browser, url, node_id, scroll, expected_left):
    """A node whose first keyframe is off-screen still starts and ends in place."""
    context, page = open_page(browser, url, node_id)
    wait_for_script(page, node_id)
    held = animation_state(page, node_id, first_animation(node_id))
    require(held["state"] == "paused" and held["time"] == 0,
            f"{node_id}: waits before it is scrolled to", held)
    scroll_to(page, scroll)
    wait_until(page, f"{node_id}: plays to its end", FINISHED_JS,
               [node_id, first_animation(node_id)])
    rect = page.evaluate(RECT_JS, node_id)
    require(abs(rect["left"] - expected_left) < 1
            and rect["transform"] in ("none", "matrix(1, 0, 0, 1, 0, 0)"),
            f"{node_id}: ends at its final pose", rect)
    # Finished, the node has no transform left, so its box is the probe's box.
    boxes = page.evaluate(PROBE_JS, node_id)
    require(boxes["isProbe"] and all(
                abs(a - b) < 1 for a, b in zip(boxes["probe"], boxes["element"])),
            f"{node_id}: the probe has the node's untransformed box", boxes)
    context.close()


def check_tall(browser, url):
    """A node far taller than the window starts once 10% of the window shows it."""
    context, page = open_page(browser, url, "tall")
    wait_for_script(page, "tall")
    scroll_to(page, TALL_BARELY_SCROLL)
    page.evaluate(TWO_FRAMES_JS)
    barely = animation_state(page, "tall", first_animation("tall"))
    require(barely["state"] == "paused" and barely["time"] == 0,
            "tall: 30 px (5% of the window) is not enough", barely)
    scroll_to(page, TALL_SCROLL)
    wait_until(page, "tall: starts with 100 px visible and plays to its end", FINISHED_JS,
               ["tall", first_animation("tall")])
    now = page.evaluate(STATE_JS, "tall")
    require(now["opacity"] == 1, "tall: ends at opacity 1", now)
    context.close()


def check_focus(browser, url):
    """Focus plays a delayed inView node at once, without its delay."""
    node_id, name = "focus-delayed", first_animation("focus-delayed")
    context, page = open_page(browser, url, "focus")
    wait_for_script(page, "focus")
    before = animation_state(page, node_id, name)
    require(before["state"] == "paused" and before["time"] == 0
            and before["delay"] == FOCUS_DELAY_MS,
            "focus: focus-delayed waits with its 2 s delay before focus", before)
    require(page.evaluate(FOCUS_JS, node_id), "focus: the node took keyboard focus")
    wait_until(page, "focus: focus drops the delay", DELAY_IS_JS, [node_id, name, 0])
    wait_until(page, "focus: the animation plays", STARTED_JS, [node_id, name])
    wait_until(page, "focus: the animation finishes well before the 2 s delay", FINISHED_JS,
               [node_id, name])
    require(page.evaluate(STATE_JS, node_id)["opacity"] == 1,
            "focus: the focused node is visible", page.evaluate(STATE_JS, node_id))
    context.close()


def check_focus_ancestor(browser, url):
    """Focus on a nested inView node also plays its animated ancestor."""
    outer, inner = "focus-outer", "focus-inner"
    context, page = open_page(browser, url, "focus ancestor")
    wait_for_script(page, "focus ancestor")
    nested = page.evaluate(
        """([outer, inner]) => document.querySelector(
          `[data-op-motion-node="${outer}"]`).contains(document.querySelector(
          `[data-op-motion-node="${inner}"]`))""", [outer, inner])
    require(nested, "focus ancestor: the inner node sits inside the outer one")
    for name in (outer, inner):
        before = animation_state(page, name, first_animation(name))
        require(before["state"] == "paused" and before["time"] == 0,
                f"focus ancestor: {name} waits before focus", before)
    require(page.evaluate(FOCUS_JS, inner), "focus ancestor: the inner node took focus")
    for name in (inner, outer):
        wait_until(page, f"focus ancestor: {name} loses its delay", DELAY_IS_JS,
                   [name, first_animation(name), 0])
        wait_until(page, f"focus ancestor: {name} plays to its end", FINISHED_JS,
                   [name, first_animation(name)])
        require(page.evaluate(STATE_JS, name)["opacity"] == 1,
                f"focus ancestor: {name} is visible", page.evaluate(STATE_JS, name))
    context.close()


def check_focus_release(browser, url):
    """A focused repeating node stays played; an unfocused one is rewound."""
    node_id, name = "focus-repeat", first_animation("focus-repeat")
    context, page = open_page(browser, url, "focus release")
    wait_for_script(page, "focus release")
    require(page.evaluate(FOCUS_JS, node_id), "focus release: the node took keyboard focus")
    wait_until(page, "focus release: focus starts the node", STARTED_JS, [node_id, name])
    scroll_to(page, FOCUS_REPEAT_SCROLL)
    wait_until(page, "focus release: the node plays to its end", FINISHED_JS, [node_id, name])

    # (ii) Only 5% of the node is visible, below the 10% threshold: the
    # observer reports it as left, but a focused node must not be rewound.
    scroll_to(page, FOCUS_REPEAT_PARTLY_SCROLL)
    for round_number in range(3):
        page.evaluate(TWO_FRAMES_JS)
        sample = page.evaluate(STATE_JS, node_id)
        played = animation_state(page, node_id, name)
        require(sample["opacity"] == 1 and played["state"] == "finished",
                f"focus release: a partly visible focused node stays played "
                f"(sample {round_number + 1})", {"look": sample, "animation": played})

    # (i) Out of view with focus inside: not rewound, not replayed.
    scroll_to(page, 0)
    for round_number in range(3):
        page.evaluate(TWO_FRAMES_JS)
        played = animation_state(page, node_id, name)
        require(played["state"] == "finished" and played["time"] >= 300
                and played["delay"] == 0,
                f"focus release: a focused node out of view keeps its finished "
                f"animation (sample {round_number + 1})", played)

    # (iii) Focus leaves while the node is off-screen. Known limitation: the
    # next re-entry does not replay (the node is still marked as played) ...
    page.evaluate(BLUR_JS)
    scroll_to(page, FOCUS_REPEAT_SCROLL)
    page.evaluate(TWO_FRAMES_JS)
    played = animation_state(page, node_id, name)
    require(played["state"] == "finished",
            "focus release: the first re-entry after an off-screen blur does not replay",
            played)
    # ... and the leave after that rewinds the animation and restores its delay.
    scroll_to(page, 0)
    wait_until(page, "focus release: leaving without focus rewinds the animation",
               AT_START_JS, [node_id, name])
    wait_until(page, "focus release: the original delay is back", DELAY_IS_JS,
               [node_id, name, FOCUS_DELAY_MS])

    wait_replayed = replay_to_the_end(page, node_id, name, "focus release")
    scroll_to(page, FOCUS_REPEAT_SCROLL)
    wait_replayed()
    played = animation_state(page, node_id, name)
    require(played["time"] >= FOCUS_DELAY_MS + 300,
            "focus release: the replay waited for the original delay", played)
    context.close()


def check_without_javascript(browser, url):
    """The <noscript> rule plays every in-view animation; no node stays hidden."""
    context = browser.new_context(java_script_enabled=False,
                                  viewport={"width": 800, "height": 600})
    page = context.new_page()
    page.goto(url, wait_until="load")
    # Playwright can still evaluate in a page whose own scripts are disabled;
    # the missing probes prove the exported script did not run.
    require(not page.evaluate(SCRIPT_RAN_JS), "no JavaScript: the exported script did not run")
    for name in NODES:
        poll_until(page, f"no JavaScript: {name} plays to its end", FINISHED_JS,
                   [name, first_animation(name)])
        look = page.evaluate(STATE_JS, name)
        require(look["opacity"] == 1, f"no JavaScript: {name} ends visible", look)
    context.close()


def check_reduced_motion(browser, url, java_script):
    """Reduced motion: every node is at its final state, with zero-length animations."""
    label = "reduced motion" + ("" if java_script else ", no JavaScript")
    context = browser.new_context(reduced_motion="reduce", java_script_enabled=java_script,
                                  viewport={"width": 800, "height": 600})
    page = context.new_page()
    page.goto(url, wait_until="load")
    if java_script:
        wait_for_script(page, label)
    # Also the far nodes, which were never scrolled to: paused on their first
    # keyframe, but zero-length, so already at the end.
    waiter = wait_until if java_script else poll_until
    for name in NODES:
        waiter(page, f"{label}: {name} reaches opacity 1",
               """(id) => parseFloat(getComputedStyle(document.querySelector(
                  `[data-op-motion-node="${id}"]`)).opacity) === 1""", name)
        look = page.evaluate(STATE_JS, name)
        require(look["opacity"] == 1 and look["duration"] == "0s",
                f"{label}: {name} is at its final state with a zero-length animation", look)
    context.close()


def check_focus_reduced_motion(browser, url):
    """With reduced motion, keyboard focus leaves the node final and starts no real animation."""
    node_id = "focus-delayed"
    context, page = open_page(browser, url, "focus reduced motion", reduced_motion="reduce")
    wait_for_script(page, "focus reduced motion")
    before = page.evaluate(STATE_JS, node_id)
    require(before["opacity"] == 1 and before["duration"] == "0s",
            "focus reduced motion: the node is final before focus", before)
    require(page.evaluate(FOCUS_JS, node_id), "focus reduced motion: the node took focus")
    wait_until(page, "focus reduced motion: focus starts the (zero-length) animation",
               FINISHED_JS, [node_id, first_animation(node_id)])
    now = page.evaluate(STATE_JS, node_id)
    running = page.evaluate(RUNNING_COUNT_JS, node_id)
    require(now["opacity"] == 1 and now["duration"] == "0s" and running == 0,
            "focus reduced motion: focus leaves the node final, nothing runs",
            {"look": now, "running": running})
    context.close()


def check_motion_css(browser, url):
    """Plain CSS mapping: authored rotation survives a translate; transitions are valid CSS."""
    context, page = open_page(browser, url, "motion css")
    wait_until(page, "motion css: the translate animation finishes", FINISHED_JS,
               ["rotated", first_animation("rotated")])
    matrix = page.evaluate(COMPUTED_JS, ["rotated", "transform"])
    values = [float(part) for part in matrix.removeprefix("matrix(").removesuffix(")").split(",")]
    angle = math.degrees(math.atan2(values[1], values[0]))
    require(abs(angle - 30) < 0.01,
            "motion css: the authored 30 degree rotation survives the translate animation",
            matrix)
    transition = page.evaluate(COMPUTED_JS, ["rotated", "transitionProperty"])
    require(transition == "opacity, background-color, transform",
            "motion css: a multi-property transition is valid CSS, one entry per property",
            transition)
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
                check_reduced_motion(browser, url, java_script=True)
                check_reduced_motion(browser, url, java_script=False)
                check_motion_css(browser, url)
                browser.close()
        finally:
            server.shutdown()
    print("all in-view export checks passed")


if __name__ == "__main__":
    main()
