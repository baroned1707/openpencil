---
name: make-responsive
description: Fix a design or page that breaks at some width - probe on a copy, measure what overflows, find the setting that decides the size, repair the constraint, report the widths checked
phase: [planning]
trigger:
  flags: [responsiveTopicOnly]
priority: 20
budget: 1200
category: knowledge
---

# Fixing a layout that breaks at some width

Read this with `get_guidelines` topic `responsive` when a screen or page falls
apart at some width, or has to work at more widths than it was drawn for. The
rule of the job: measure first, and leave the user's design the size it had.

## Set up a safe probe

Resizing a frame to test it changes the design. Duplicate the frame and probe
the copy, or write down the original width and restore it before you finish.
Delete the copy once the fix is applied to the original.

## Reproduce

Try a ladder of widths: 1440, 1024, 768, 480, 390, 320. Note pass or fail for
each. When two neighbours disagree, test the midpoint, and repeat until you
know the widest width that fails. That width is the one to explain; a failure
at 320 alone is often the late effect of a constraint that broke earlier.

## Measure

- Canvas (the default path): resize the copy, then read `snapshot_layout`. A
  node flagged `clipped` or `collapsed` is a hit, and so is a child whose
  right edge lies beyond its parent's.
- Browser (only when you can open the page, for example an HTML export): an
  element whose `scrollWidth` exceeds its `clientWidth` is overflowing. Find
  the innermost such element; the right-most box inside it is the offender.

## Diagnose

Ask what decides the offender's width, and read it rather than assuming.
- Canvas: its size mode (fixed number, `fill_container` or `fit_content`),
  its parent's layout direction and wrap, padding, and any fixed-width sibling.
- Code: which declaration wins, a fixed `width` or `min-width`, a flex or grid
  child that cannot shrink, `white-space: nowrap`, or an inline style.

## Repair the constraint

Change what makes the size rigid before touching structure: fixed number to
`fill_container`, a row that needs `wrap`, a column that should stack, an
oversized image given a maximum width. In code, let the child shrink, wrap or
size by a ratio. A fix that works at the failing width must be re-tested at
the others.

## Add a breakpoint only if the structure must change

Three columns that cannot become two is a structural change. On the canvas, a
width-specific variant of a screen is a second top-level frame with the same
`screen` path and a `breakpoint` of `minWidth` / `maxWidth`; pick the range
from the failing width you found, not from a device name. If a constraint fix
is enough, skip the variant.

## Report

List every width you checked with its result, the widest failing width, the
setting that caused it, what you changed, and the widths you did not check.
