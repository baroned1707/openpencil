#!/usr/bin/env python3
"""Check the HTML export of `inView` animations in a real browser.

A 400 x 4000 page holds three rectangles with one opacity animation each
(0 to 1, 300 ms, linear): `visible` near the top, and `far-once` and
`far-repeat` far below the first screen. The tool exports the document with
the real HTML exporter (`op-codegen`), serves it over http and checks, in
headless Chromium:

  1. with the script, only the visible node has played;
  2. scrolling the far nodes into view starts them;
  3. scrolling back resets the repeating node, keeps the once node, and
     scrolling in again replays the repeating node;
  4. without JavaScript every node shows its authored values;
  5. with reduced motion every node shows its authored values, no animation.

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

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
CASE = "in-view"
NODES = ["visible", "far-once", "far-repeat"]


def node(node_id, y, once):
    return {
        "type": "rectangle", "id": node_id,
        "x": 100, "y": y, "width": 100, "height": 100,
        "fill": [{"type": "solid", "color": "#000000"}],
        "animations": [{
            "trigger": "inView",
            "keyframes": [
                {"offset": 0, "values": {"opacity": 0}},
                {"offset": 1, "values": {"opacity": 1}},
            ],
            "durationMs": 300,
            "easing": "linear",
            "once": once,
        }],
    }


DOCUMENT = {
    "version": "1.1", "formatVersion": "1.1",
    "children": [{
        "type": "frame", "id": "page", "width": 400, "height": 4000,
        "children": [
            node("visible", 100, True),
            node("far-once", 3000, True),
            node("far-repeat", 3200, False),
        ],
    }],
}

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


def require(condition, message, detail=None):
    if not condition:
        suffix = f" (got {detail})" if detail is not None else ""
        raise SystemExit(f"FAIL: {message}{suffix}")
    print(f"ok: {message}")


def check_scripted(browser, url):
    page = browser.new_page(viewport={"width": 800, "height": 600})
    page.goto(url)
    page.wait_for_timeout(800)
    now = states(page)
    require(now["visible"]["opacity"] == 1 and now["visible"]["inView"],
            "scripted: the visible node played to opacity 1", now["visible"])
    for name in ("far-once", "far-repeat"):
        require(now[name]["opacity"] == 0 and not now[name]["inView"],
                f"scripted: {name} waits at opacity 0 below the first screen",
                now[name])

    page.evaluate("window.scrollTo(0, 2800)")
    page.wait_for_timeout(800)
    now = states(page)
    for name in ("far-once", "far-repeat"):
        require(now[name]["opacity"] == 1 and now[name]["inView"],
                f"scripted: {name} plays after scrolling to it", now[name])

    page.evaluate("window.scrollTo(0, 0)")
    page.wait_for_timeout(300)
    now = states(page)
    require(now["far-repeat"]["opacity"] == 0 and not now["far-repeat"]["inView"],
            "scripted: far-repeat is reset after leaving the screen",
            now["far-repeat"])
    require(now["far-once"]["opacity"] == 1 and now["far-once"]["inView"],
            "scripted: far-once keeps its played state", now["far-once"])

    page.evaluate("window.scrollTo(0, 2800)")
    page.wait_for_timeout(100)
    now = states(page)
    require(now["far-repeat"]["inView"] and 0 < now["far-repeat"]["opacity"] < 1,
            "scripted: far-repeat replays from the start on re-entry",
            now["far-repeat"])
    page.wait_for_timeout(700)
    now = states(page)
    require(now["far-repeat"]["opacity"] == 1,
            "scripted: far-repeat ends at opacity 1 after the replay",
            now["far-repeat"])
    page.close()


def check_without_javascript(browser, url):
    context = browser.new_context(java_script_enabled=False,
                                  viewport={"width": 800, "height": 600})
    page = context.new_page()
    page.goto(url)
    page.wait_for_timeout(800)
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
    page.goto(url)
    page.wait_for_timeout(800)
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
                check_without_javascript(browser, url)
                check_reduced_motion(browser, url)
                browser.close()
        finally:
            server.shutdown()
    print("all in-view export checks passed")


if __name__ == "__main__":
    main()
