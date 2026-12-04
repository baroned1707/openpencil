#!/usr/bin/env python3
"""Check the layout of the HTML and React exports against the layout engine, in a browser.

A small design with auto-layout (vertical and horizontal containers, gap,
padding in 1, 2 and 4-value forms, space_between, space_around, nested
fill_container on both axes, a hidden child, a positioned child inside a flex
container and a `layout: none` stack) is exported with the real HTML exporter
(`op-codegen`) through the real `codegen_export` tool of `op-mcp` called with
`anchors: true`. The result carries `data-op="<nodeId>"` on every element and an
`anchors` array: the layout engine's bounds of each anchored node (the scene
`snapshot_layout` reads), in px relative to the export root. The export is
opened in headless Chromium and, for every `[data-op]` element, the browser's
`getBoundingClientRect()` (relative to the rect of the root element, so the
page margin of the browser does not count) is compared with the bounds of the
anchor of the same node id.

Before any number is compared the tool checks that the page and the anchors
name the same nodes (no element without an anchor, no anchor without an
element, no id twice): a mismatch fails the run whatever the case is marked.

The React export (`React`, inline styles) is checked the same way. It is a
module that needs React to run, so the tool installs `react` and `react-dom`
into the scratch folder with Bun (`bun add --prefer-offline`), renders each
page with `react-dom/server` (`renderToStaticMarkup`: React's own conversion of
the style objects to CSS) and measures that markup in the browser. If Bun or
the packages are not available the React rows are reported UNAVAILABLE and the
tool exits with status 2 after the HTML rows: no React parity is claimed then.

Hidden nodes are neither emitted nor anchored. Anchors do not exist for the
other targets (`react-tailwind`, vue, svelte, ...): they are not measured. The
fixture has no widgets (they nest extra elements) and no rotation (the browser
rect of a rotated element is its axis-aligned box). Strokes appear on a flex
container only; a stroke on an absolute frame is a CSS border and is not measured.

What is and is not mirrored from the engine: explicit `layout: vertical |
horizontal` frames flow as CSS flex, and a `layout: none` frame is a stack whose
flow children (no x / y) start inside its padding, with `fill_container` as the
content box. Not mirrored: a stack's `alignItems` / `justifyContent` (the engine
centres or end-aligns a stack child; the export keeps it at the start), and a
frame with NO `layout`, which the engine treats as a flex row but the export
leaves absolute (a known pre-existing difference, not measured here).

Every case marked `parity` must stay within `--tolerance` px (default 1) on
left, top, width and height of every node, or the tool exits with status 1.
Cases marked `known` are measured and printed but do not fail the run: they
record a documented difference between the engine and CSS.

Run from the repository root (needs `bun` on the PATH for the React rows):

    OP_CHROMIUM=<path to a Chromium executable> python3 tools/check_export_layout.py

`OP_CHROMIUM` is optional; without it Playwright uses its own browser. If
Playwright or the browser cannot start, the tool says so and exits with
status 2: no visual parity is claimed in that case.
"""

import argparse
import functools
import http.server
import json
import os
import shutil
import subprocess
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def rect(node_id, width, height, **extra):
    return {"type": "rectangle", "id": node_id, "width": width, "height": height,
            "fill": [{"type": "solid", "color": "#336699"}], **extra}


def frame(node_id, width, height, children, **extra):
    return {"type": "frame", "id": node_id, "width": width, "height": height,
            "children": children, **extra}


FILL = "fill_container"


def design(root):
    return {"version": "1.1", "formatVersion": "1.1", "children": [root]}


def case(name, root, parity=True, note=""):
    return {"name": name, "document": design(root), "parity": parity, "note": note}


CASES = [
    # space_between with center alignment, 2-value padding and a gap.
    case("row-between", frame(
        "row-between", 552, 60, x=40, y=30, layout="horizontal", justifyContent="space_between",
        alignItems="center", padding=[8, 12], gap=10, children=[
            rect("rb-a", 50, 40), rect("rb-b", 30, 30), rect("rb-c", 70, 50)])),
    # fill_container on the main axis (width) and on the cross axis (height).
    case("row-fill", frame(
        "row-fill", 552, 80, x=40, y=30, layout="horizontal", gap=12, alignItems="center",
        children=[rect("rf-left", 60, 60), rect("rf-mid", FILL, FILL), rect("rf-right", 60, 60)])),
    # Two fill_container siblings share the free width equally.
    case("row-two-fill", frame(
        "row-two-fill", 552, 50, x=40, y=30, layout="horizontal", gap=8, children=[
            rect("r2-a", FILL, 20), rect("r2-fixed", 40, 20), rect("r2-b", FILL, 20)])),
    # space_around, end alignment and a uniform padding.
    case("row-around", frame(
        "row-around", 400, 90, x=40, y=30, layout="horizontal", justifyContent="space_around",
        alignItems="end", padding=5, children=[
            rect("ra-a", 40, 20), rect("ra-b", 40, 40), rect("ra-c", 40, 60)])),
    # A column with 4-value padding, centred children, a nested row and a
    # fill_container height.
    case("col-nested", frame(
        "col-nested", 400, 260, x=40, y=30, layout="vertical", padding=[10, 20, 30, 40], gap=5,
        justifyContent="center", alignItems="center", children=[
            rect("cn-a", 100, 20),
            frame("cn-row", FILL, 50, layout="horizontal", justifyContent="end", gap=4, children=[
                rect("cn-r1", 30, 30), rect("cn-r2", 30, 30)]),
            rect("cn-b", 80, 40)])),
    # fill_container width (cross axis) and height (main axis) in a column with
    # fixed siblings; a nested row with a fill_container child.
    case("col-fill", frame(
        "col-fill", 400, 300, x=40, y=30, layout="vertical", gap=12, padding=16, children=[
            rect("cf-head", FILL, 40),
            frame("cf-row", FILL, 60, layout="horizontal", gap=8, children=[
                rect("cf-icon", 44, 44), rect("cf-grow", FILL, FILL)]),
            rect("cf-body", FILL, FILL),
            rect("cf-foot", 120, 30)])),
    # A flex row inside a flex column inside a layout:none stack with a positioned layer.
    case("nested-mix", frame(
        "nest", 500, 300, x=40, y=30, layout="none", children=[
            rect("nm-bg", 500, 300),
            frame("nm-col", 300, 200, x=20, y=30, layout="vertical", gap=10, padding=12, children=[
                frame("nm-row", FILL, 50, layout="horizontal", justifyContent="space_between",
                      children=[rect("nm-a", 60, 50), rect("nm-b", 60, 50)]),
                rect("nm-c", 100, 40)])])),
    # Known differences, measured and reported but not failing the run.
    case("pinned-in-column", frame(
        "pc", 300, 140, x=40, y=30, layout="vertical", gap=6, children=[
            rect("pc-flow", 50, 50), rect("pc-pinned", 70, 30, x=120, y=10)]), parity=False,
         note="the editor's layout repair re-flows a positioned child of a vertical frame "
              "unless it has `constraints`; the export keeps it absolute"),
    case("pinned-in-row", frame(
        "pr", 300, 140, x=40, y=30, layout="horizontal", gap=6, children=[
            rect("pr-flow", 50, 50), rect("pr-pinned", 70, 30, x=120, y=10)]), parity=False,
         note="same rule for a start-justified horizontal frame (x is re-flowed)"),
    case("hidden-sibling", frame(
        "hs", 300, 40, x=40, y=30, layout="horizontal", gap=10, children=[
            rect("hs-a", 40, 40), rect("hs-hidden", 40, 40, visible=False), rect("hs-b", 40, 40)]),
         parity=False,
         note="the layout engine keeps space for a hidden child; the export omits it"),
    case("fill-column", frame(
        "column", 120, 200, x=10, y=10, layout="vertical", children=[
            frame("fc-content", FILL, FILL, layout="vertical", children=[rect("fc-rect", 100, 60)]),
            rect("fc-empty", FILL, FILL)]),
         note="fill_container heights grow from their content height, as in the engine"),
    case("overflow-fixed-main", frame(
        "of", 200, 100, x=40, y=30, layout="vertical", children=[
            rect("of-a", FILL, 70), rect("of-b", FILL, 70)]),
         note="content taller than the container: a fixed main-axis size is never shrunk"),
    case("stack-fill", frame(
        "sf", 300, 200, x=40, y=30, layout="none", children=[
            rect("sf-bg", FILL, FILL), rect("sf-pin", 20, 20, x=5, y=5)]),
         note="fill_container inside a layout:none frame is the size of the frame"),
    # The engine puts a stack child without x / y in the content box (inside the padding).
    case("stack-fill-padded", frame(
        "sfp", 300, 200, x=40, y=30, layout="none", padding=16, children=[
            rect("sfp-bg", FILL, FILL), rect("sfp-fixed", 40, 20),
            rect("sfp-pin", 20, 20, x=5, y=5)]),
         note="a stack child without x / y starts inside the frame's padding"),
    # A stroke takes no layout space in the engine; the export draws it as an inset shadow.
    case("flex-stroke", frame(
        "fs", 300, 200, x=40, y=30, layout="vertical", padding=16, gap=8,
        stroke={"thickness": 1, "fill": [{"type": "solid", "color": "#ff0000"}]}, children=[
            rect("fs-fill", FILL, FILL), rect("fs-fixed", 80, 20)]),
         note="a stroke on a flex container must not shrink its content box"),
    case("text-box", frame(
        "tb", 400, 100, x=40, y=30, layout="vertical", alignItems="center", children=[
            {"type": "text", "id": "tb-text", "content": "Label", "textGrowth": "fixed-width-height",
             "width": 80, "height": 18}]), parity=False,
         note="text is measured with the engine's font metrics; reported only"),
]

RECTS_JS = """() => {
  const outermost = (element) => {
    let root = element;
    for (let parent = element.parentElement; parent; parent = parent.parentElement) {
      if (parent.hasAttribute('data-op')) root = parent;
    }
    return root;
  };
  return [...document.body.querySelectorAll('[data-op]')].map((element) => {
    const rect = element.getBoundingClientRect();
    const origin = outermost(element).getBoundingClientRect();
    return [element.getAttribute('data-op'), rect.left - origin.left, rect.top - origin.top,
            rect.width, rect.height];
  });
}"""


def cargo_command():
    if shutil.which("rustup"):
        return ["rustup", "run", "1.94", "cargo"]
    return ["cargo"]


def export_case_files(cases_file, directory):
    environment = dict(os.environ,
                       OP_LAYOUT_CASES=str(cases_file),
                       OP_LAYOUT_OUT_DIR=str(directory))
    result = subprocess.run(
        cargo_command() + ["test", "-p", "op-mcp", "--lib", "layout_html_parity_export",
                           "--", "--ignored"],
        cwd=ROOT, env=environment, capture_output=True, text=True)
    if result.returncode != 0:
        raise SystemExit(f"FAIL: the export failed\n{result.stdout}\n{result.stderr}")


RENDER_REACT_JS = """import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { writeFileSync } from 'node:fs';

for (const name of process.argv.slice(2)) {
  const { default: Page } = await import(`./${name}.jsx`);
  const markup = renderToStaticMarkup(React.createElement(Page));
  writeFileSync(`${name}.react.html`, `<!DOCTYPE html><html><body>${markup}</body></html>`);
}
"""


def render_react_pages(names, directory):
    """Render each `<name>.jsx` to `<name>.react.html`; None when it worked, else the reason."""
    bun = shutil.which("bun")
    if not bun:
        return "`bun` is not on the PATH"
    (directory / "package.json").write_text('{"name": "react-export-check", "private": true}')
    (directory / "render.mjs").write_text(RENDER_REACT_JS)
    for command in ([bun, "add", "--prefer-offline", "react@19", "react-dom@19"],
                    [bun, "render.mjs", *names]):
        result = subprocess.run(command, cwd=directory, capture_output=True, text=True)
        if result.returncode != 0:
            return f"`{' '.join(command[1:3])}` failed: {result.stderr.strip()[-300:]}"
    return None


def serve(directory):
    class QuietHandler(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    handler = functools.partial(QuietHandler, directory=str(directory))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def measure(page, url, anchors):
    """Rows `(node id, engine box, browser box, deviation)` of one exported page."""
    page.goto(url)
    boxes = page.evaluate(RECTS_JS)
    in_page = [box[0] for box in boxes]
    in_anchors = [anchor["nodeId"] for anchor in anchors]
    if len(set(in_page)) != len(in_page) or sorted(in_page) != sorted(in_anchors):
        raise SystemExit(f"FAIL: the page and its anchors name different nodes ({url})\n"
                         f"  page:    {sorted(in_page)}\n  anchors: {sorted(in_anchors)}")
    for anchor in anchors:
        if anchor["anchor"] != anchor["nodeId"]:
            raise SystemExit(f"FAIL: anchor {anchor['anchor']} is not node {anchor['nodeId']}")
    by_id = {box[0]: tuple(box[1:]) for box in boxes}
    rows = []
    for anchor in anchors:
        expected = (anchor["x"], anchor["y"], anchor["width"], anchor["height"])
        actual = by_id[anchor["nodeId"]]
        deviation = max(abs(a - e) for a, e in zip(actual, expected))
        rows.append((anchor["nodeId"], expected, actual, deviation))
    return rows


def fmt(box):
    return "(" + ", ".join(f"{v:g}" for v in box) + ")"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tolerance", type=float, default=1.0,
                        help="largest accepted difference in px (default 1)")
    parser.add_argument("--verbose", action="store_true", help="print every node")
    args = parser.parse_args()

    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("UNAVAILABLE: the Python `playwright` package is not installed; "
              "nothing was measured and no visual parity is claimed")
        raise SystemExit(2)

    failed = False
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        cases_file = scratch / "cases.json"
        cases_file.write_text(json.dumps({"cases": CASES}))
        export_case_files(cases_file, scratch)
        react_problem = render_react_pages([c["name"] for c in CASES], scratch)
        server = serve(scratch)
        launch = {}
        if os.environ.get("OP_CHROMIUM"):
            launch["executable_path"] = os.environ["OP_CHROMIUM"]
        try:
            with sync_playwright() as playwright:
                try:
                    browser = playwright.chromium.launch(**launch)
                except Exception as error:  # the browser binary is missing or broken
                    print(f"UNAVAILABLE: Chromium did not start ({error}); "
                          "nothing was measured and no visual parity is claimed")
                    raise SystemExit(2)
                print(f"Chromium {browser.version}, tolerance {args.tolerance:g} px")
                page = browser.new_page(viewport={"width": 1000, "height": 1000})
                targets = [("html", "{name}.html")]
                if react_problem is None:
                    targets.append(("react", "{name}.react.html"))
                for case in CASES:
                    name = case["name"]
                    anchors = json.loads((scratch / f"{name}.anchors.json").read_text())
                    for target, page_name in targets:
                        url = (f"http://127.0.0.1:{server.server_address[1]}/"
                               f"{page_name.format(name=name)}")
                        rows = measure(page, url, anchors)
                        worst = max(rows, key=lambda row: row[3])
                        label = "parity" if case["parity"] else "known difference"
                        print(f"{name} {target} [{label}]: {len(rows)} nodes, max deviation "
                              f"{worst[3]:g} px at {worst[0]}")
                        if case["note"] and worst[3] > args.tolerance:
                            print(f"  note: {case['note']}")
                        for node_id, expected, actual, deviation in rows:
                            if args.verbose or deviation > args.tolerance:
                                print(f"  {node_id:12} engine {fmt(expected)}  "
                                      f"browser {fmt(actual)}  diff {deviation:g}")
                        if case["parity"] and worst[3] > args.tolerance:
                            failed = True
                browser.close()
        finally:
            server.shutdown()
    if failed:
        raise SystemExit("FAIL: an export's layout differs from the layout engine")
    if react_problem is not None:
        print(f"UNAVAILABLE: the React export was not rendered ({react_problem}); "
              "no React parity is claimed")
        raise SystemExit(2)
    print("export layout check passed (html and react)")


if __name__ == "__main__":
    main()
