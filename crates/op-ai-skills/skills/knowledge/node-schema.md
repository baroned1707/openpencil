---
name: node-schema
description: Reference for the .op node JSON written through batch_design - node types, fields, enum values, units, and what the tool silently repairs
phase: [planning]
trigger:
  flags: [schemaTopicOnly]
priority: 20
budget: 2000
category: knowledge
---

# The `.op` node schema (what `batch_design` writes)

A node is a JSON object with `type` and `id`. Keys are camelCase single identifiers. `I` and `R` ignore keys a type does not have without an error, so a misspelt key does nothing: use the names below. `x`, `y`, `width`, `height`, `gap`, `padding`, `cornerRadius`, `fontSize`, `letterSpacing` and stroke `thickness` are document pixels; a child's `x`/`y` are relative to its parent. In `layout:"none"` the first child paints on top.

Shared by every node: `id` `type` `name` `role` `x` `y` `rotation` `opacity` `visible` `locked` `flipX` `flipY`

Container fields (frame, group, rectangle): `width` `height` `minWidth` `maxWidth` `minHeight` `maxHeight` `layout` `gap` `padding` `justifyContent` `alignItems` `clipContent` `cornerRadius` `fill` `stroke` `effects` `children`

## Node types
A type may appear in several rows.

| type | fields |
| --- | --- |
| `frame` | `screen` `breakpoint` `reusable` `slot` `imageSearchQuery` - plus the container fields; `screen` is the route path of a top-level screen |
| `group` `rectangle` | `children` - plus the container fields; a rectangle may hold children |
| `ellipse` | `width` `height` `cornerRadius` `innerRadius` `startAngle` `sweepAngle` `fill` `stroke` `effects` - `cornerRadius` is one number; angles in degrees |
| `polygon` | `polygonCount` `width` `height` `cornerRadius` `fill` `stroke` `effects` - `polygonCount` is required; `cornerRadius` is one number |
| `line` | `x2` `y2` `stroke` `effects` - runs from (`x`,`y`) to (`x2`,`y2`); no `width`, `height` or `fill` |
| `path` | `d` `anchors` `closed` `fillRule` `mask` `width` `height` `fill` `stroke` `effects` - `d` is SVG path data in local px; not for icons |
| `text` | `content` `fontFamily` `fontSize` `fontWeight` `fontStyle` `letterSpacing` `lineHeight` `textAlign` `textAlignVertical` `textGrowth` `underline` `strikethrough` `width` `height` `fill` `effects` - `content` is required; no `stroke` or `cornerRadius`; `lineHeight` is a multiplier (0 to 4 only) |
| `image` | `src` `objectFit` `width` `height` `cornerRadius` `effects` `imageSearchQuery` `imagePrompt` `video` - `src` is required (empty = placeholder slot); no `fill` or `stroke` |
| `icon_font` | `iconFontName` `iconFontFamily` `width` `height` `fill` `stroke` - `iconFontName` is required (lucide name); no `effects` |
| `ref` | `ref` `descendants` `children` - `ref` is required: the id of the component node to instantiate (usually a `reusable` frame); `descendants` maps a descendant id to its overrides |
| `text_input` `text_area` `number_input` `select` `radio_group` `switch` `checkbox` `slider` `progress` `tabs` | `width` `height` `fill` `stroke` `cornerRadius` `effects` - native controls; never fake them with frames |
| `text_input` `text_area` `number_input` | `placeholder` `value` `leadingIcon` `trailingIcon` |
| `select` `radio_group` | `options` `value` - `options` is `[{value,label}]` |
| `slider` `number_input` | `min` `max` `step` `value` |
| `switch` `checkbox` | `checked` |
| `checkbox` | `label` |
| `progress` | `value` `max` `indeterminate` |
| `tabs` | `tabs` `value` `children` - `tabs` is `[{value,label}]`, one child panel per tab |

## Values
`width`/`height` also take a number. `padding` is a number, `[vertical, horizontal]` or `[top, right, bottom, left]`. `cornerRadius` on containers, images and controls is a number or `[topLeft, topRight, bottomRight, bottomLeft]`. `fill` is always an array. Linear `angle`: 0 is bottom to top, 90 left to right, 180 top to bottom. Stops are `{offset 0..1, color}`.

| field | values |
| --- | --- |
| `layout` | `none` `vertical` `horizontal` |
| `justifyContent` | `start` `center` `end` `space_between` `space_around` |
| `alignItems` | `start` `center` `end` `stretch` - `stretch` renders as `start` |
| `width` | `fit_content` `fill_container` |
| `fill.type` | `solid` `linear_gradient` `radial_gradient` `mesh_gradient` `shader` `image` |
| `fill.mode` | `fill` `fit` `crop` `tile` `stretch` - an image fill's `mode`, with `url` |
| `objectFit` | `fill` `fit` `crop` `tile` - the image node's field; there is no `stretch` or `cover` |
| `stroke.align` | `inside` `center` `outside` |
| `effects.type` | `shadow` `blur` `background_blur` |
| `textAlign` | `left` `center` `right` `justify` |
| `textAlignVertical` | `top` `middle` `bottom` |
| `textGrowth` | `auto` `fixed-width` `fixed-width-height` - `auto` is one line that hugs; `fixed-width` wraps at `width`; `fixed-width-height` clips |

Shapes: `fill` `[{type:"solid",color:"#hex"}]`; `stroke` `{thickness, fill:[...]}`, `thickness` a number, `[t,r,b,l]` or `{top,right,bottom,left}`; shadow `{type:"shadow",offsetX,offsetY,blur,spread,color}` (all required); blur `{type:"blur",radius}`.

## Silently repaired
`I`, `U` and `R` fix these spellings before the node is stored (a few apply to `I`/`R` only). Write the canonical form: a repair may be lossy, and an unrecognised value elsewhere rejects the node, which fails the whole transactional batch.

| you write | stored as |
| --- | --- |
| `layoutMode`/`direction` `row` `column`, `itemSpacing` | `layout` `horizontal` `vertical`, `gap` |
| `primaryAxisAlignItems`/`counterAxisAlignItems` `MIN` `MAX` | `justifyContent`/`alignItems` `start` `end` |
| `layout:{type,gap,padding}` object | flat `layout` string with `gap`, `padding` on the node |
| `flex-start` `flex-end` `space-between` | `start` `end` `space_between` |
| `space-evenly` | `space_between` (not the same layout) |
| `width`/`height` `fill` `fill-container` `hug` `fit` | `fill_container` `fit_content` |
| `width`/`height` `auto` | key removed, default applies |
| `fill:"#hex"` or one object | `[{type:"solid",color}]` |
| `linear-gradient` `linearGradient`, stop `pos` | `linear_gradient`, `offset` |
| image fill `src` or `fit:"cover"` `"contain"` | `url`, `mode` `crop` `fit` |
| `stroke:"#hex"`, stroke `color` `width` | `thickness:1` with a solid `fill`, `fill`, `thickness` |
| missing stroke `thickness`, `strokeWeight` | `thickness` 1, `thickness` |
| `padding:[a,b,c]` | `[a,b,c,b]` |
| `effect`, one shadow object | `effects`, an array |
| shadow missing `spread`, `blur`, `color` | `0`, `0`, `#00000040` |
| image `url` or `source` instead of `src` | `src` |
| `textGrowth` `fit_content` `hug` `fixed` | `auto`, `auto`, `fixed-width-height` |
| `textAlign` `start` `end` | `left` `right` |
| `textAlignVertical` `center` | `middle` |
| `cornerRadius` as `{topLeft,...}`, `"8px"`, `[a,b]` | a number or `[tl,tr,br,bl]` |
| `leadingIcon` as an icon object | its glyph name |
| no `type`, or `button` `badge` `td` `spacer` `divider` | an inferred type, or `frame` / `rectangle` |
| `type:"video"` with `src` and `poster` | image node, `src` is the poster, `video.src` the clip |
| text with no `width`/`height` (`I` and `R`; the `replace_node` tool leaves it) | `fit_content` for both |

`width`/`height` strings such as `"100%"` and `"158px"` are not converted: write numbers. Other spellings of a fill or effect `type` may be mapped, but write the values listed above.
