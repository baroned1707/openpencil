---
name: make-responsive
description: Fix a layout that breaks at some width - find the first failing width, measure the overflow, find the rule that wins, change the constraint before adding a breakpoint
phase: [planning]
trigger:
  keywords: [make responsive, make it responsive, make this responsive, fix responsive, fix the responsive, responsive bug, responsive issue, layout breaks, layout breaks on mobile]
priority: 20
budget: 1200
category: knowledge
---

# Making a layout hold at every width

Use this when a page or screen breaks at some width, or has to be adapted to
other widths. Work from measurements, one width at a time, never from a guess
at the cause.

## 1. Find the first width where it breaks

Walk down from the design width in fixed steps: 1440, 1024, 768, 480, 390, 320.
When one step fails and the step above passed, bisect between the two until you
know the first failing width. That width points at the constraint that gave out;
a break at 320 alone is usually a symptom of a rule that already failed higher
up.

## 2. Measure the overflow

- In a browser, at that width, compare `document.documentElement.scrollWidth`
  with `clientWidth`. Equal means nothing overflows the page. Larger means
  something does: list the elements whose `getBoundingClientRect().right`
  exceeds `clientWidth` and start with the right-most. Repeat the comparison on
  a container whose content looks cut off.
- On an OpenPencil canvas, resize the frame to that width and read
  `snapshot_layout`: a node flagged `clipped` or `collapsed`, or a child whose
  bounds leave its parent's, is the overflow.

## 3. Find the rule that wins

Read what actually sets the culprit's width, not what you expect to set it.
- In code, list the declarations that apply and which one wins by specificity,
  order or an inline style. Usual suspects: a fixed `width` or `min-width`, a
  flex or grid child that cannot shrink (`min-width: auto`), `white-space:
  nowrap`, a media query that applies later than you think.
- On the canvas, read the node's size mode (fixed number, `fill_container`,
  `fit_content`), its layout direction, wrap and padding.

## 4. Fix the constraint before adding a breakpoint

Prefer a change that makes the layout fluid: drop the fixed width, let the child
shrink (`min-width: 0`), allow wrapping (`flex-wrap`, a grid with `minmax`),
size with `max-width`, percentages or `clamp()`; on the canvas use
`fill_container` and wrapping rows instead of numbers. Add a breakpoint only
when the structure itself has to change (three columns to one), and set it at
the width found in step 1, not at a device name.

## 5. Re-check and report

After each fix repeat the sweep, including the widths above the one you changed:
a fix for 390 must not break 1024. End with a short report: the widths checked
and the result at each, the first failing width, the rule that caused it, the
change you made, and any width you did not check.
