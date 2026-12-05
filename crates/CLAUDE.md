# Rust Shell

Native + web editor chrome implemented in Rust against jian-skia. This is the **canonical** OpenPencil implementation — the original TypeScript editor (`apps/web`, `apps/desktop`, `apps/cli`, `pen-*`) has been **retired**, so the Rust shell is the product, not a parity port. `// ported from pen-*` comments below name the retired TS as historical origin; that code lives only in git history now.

## Crate layout

> **Phase 7.3 reorg — read before trusting paths below.** The old
> `openpencil-shell-*` crates were dissolved/renamed; deeper sections in this doc
> may still cite pre-reorg paths. Map them: `openpencil-shell-native` →
> **`op-host-native`**, `openpencil-shell-web` → **`op-host-web`**,
> `openpencil-desktop` → **`op-host-desktop`**. `openpencil-shell-core` was
> **split**, not just renamed: widgets / Document / `RenderBackend` →
> **`op-editor-ui`**, the MCP wire layer → **`op-mcp`** (flat `op-mcp/src/*.rs`,
> no `mcp/` subdir). The `wasm-libc-shim` + `vendor/skia-safe-op` wasm-skia fork
> are **retired** — the browser renders through the official CanvasKit skia WASM
> (loaded separately), so the Rust wasm bundle is pure logic; the **"Web runner"
> section below is stale** (it describes the old wasm32 skia-raster + EMSDK path).
>
> **2026-07 dedupe + split campaign (`839f474a..d2d8104c`) — second stale-path
> layer.** Three structural changes ripple through the sections below. (1) The
> canonical editor state is `EditorState` in **`op-editor-core/src/state.rs`**;
> there is no `document/` directory in any crate, so every `shell-core/src/document/*.rs`
> path in the "Document model", pen-tool, colour-picker, and hot-path sections
> names a file that no longer exists — the behaviour they describe is still
> accurate, the paths are not. (2) The native↔web `widget_host` fork is
> **single-sourced** — see "Shared host logic" below for where the real logic
> lives. (3) The 800-line cap now holds **workspace-wide with zero violations**,
> so nearly every module named below is a spine plus sibling files; a path that
> resolves to a directory instead of a single file is the split, not a rename.

```
crates/
├── op-editor-ui/         Platform-free widgets + RenderBackend facade (wasm32-clean); re-exports the render scene from jian-scene + scene_vars from op-editor-core
├── op-editor-core/       Canonical `.op` (PenDocument) editor state + EditorCommand + scene_vars (design-variable resolution)
├── op-editor-host-core/  Transport-free host state machines shared by all hosts
├── op-collab/            Open, transport-free collaboration protocol + canonical hash + exact document apply (wasm32-clean)
├── op-collab-host/       Host-agnostic collaboration session runtime (`CollabRuntime` + `CollabHost`); desktop and the serve-web daemon both drive it
├── op-hosted-models/     Verified Hosted account/catalog/transport shared by desktop, daemon and mobile; hosts poll catalogs and reject stale session output
├── op-host-native/       Native host lib: WidgetHostNative + skia-safe GL backend (desktop + mobile)
├── op-engine-ffi/        Player C ABI: embed the canvas in iOS / Android shells (metal / gl / raster surfaces)
├── op-engine-jni/        Android JNI marshalling layer for op-engine-ffi (engine thread, registry, callbacks)
├── op-engine-napi/       OpenHarmony (OHOS) Node-API layer → `libopenpencil.so`; reuses op-engine-jni's engine thread + registry, everything else target-gated on `target_env = "ohos"` (see its README for the ArkTS API table)
├── op-host-web/          Browser bundle entry: wasm32-unknown-unknown cdylib, CanvasKit renderer
├── op-host-desktop/      Desktop binary `openpencil-desktop` (winit + skia-safe GL); also the `--serve-web` daemon
├── op-cli/               `op` command-line tool
├── op-util/              Dependency-free leaf: shared collaboration-id grammar + hex-colour / JSON / XML helpers
├── op-brand/             Pure brand extraction: website HTML/CSS (fetcher injected) or screenshot pixels → shadcn-vocabulary design variables + design.md (`BrandKit`); applied via `EditorState::apply_brand_kit` (one undo step), MCP `brand_extract`, `op brand:extract`, Studio Home 加链接
└── …                     op-mcp / op-ai / op-ai-skills / op-codegen / op-orchestrator / op-figma /
                          op-git / op-opmerge / op-pen-loader / op-design-lint / op-config-store /
                          op-process-io / op-acp / op-i18n / op-rpc-transport / op-smoke /
                          op-host-services / op-host-web-server / op-html / op-auth-bridge / op-web-sdk
```

`op-util` is the workspace's single source for the collaboration namespace/id
grammar and three helpers that had drifted
into many copies: `hex_color` (nine divergent implementations, one of which
panicked on non-ASCII input), `json_escape` (one copy was lossy), and
`xml_escape` (one copy omitted the quote entity — an attribute-injection gap).
It must stay dependency-free and wasm32-clean: it sits in the browser host's
build graph via op-editor-core / op-editor-ui. Reach for it instead of writing
a local `parse_hex` / `escape_json` again.

`vendor/jian/` is a submodule providing the rendering primitive layer (`jian-skia` Skia adapter, `jian-host-desktop` GL plumbing, `jian-core` event types + taffy layout, `jian-scene` canonical render scene — `LayoutScene` + hit-test + path geometry, consumed by OP and any jian app); `vendor/casement` is the winit fork; `vendor/agent` is the cross-product Rust agent runtime. All are referenced by path in the workspace Cargo.toml.

## Key invariants

- **op-host-native tests need `--features gl-host`.** `gl-host` is a non-default feature (keeps `skia-safe/gl` out of mobile builds), and the entire `widget_host` module is gated behind it — a default-feature `cargo test -p op-host-native` runs 55 tests instead of 676 and gives ZERO coverage of `widget_host/` changes. Always test native with `--features gl-host`.

- **Cross-crate duplication only ratchets down.** `tools/check-duplication.py` (CI: `rust-check.yml`, Linux leg) scans production sources in `crates/` and `vendor/jian/crates/` for copy-paste between crates. It fails when any crate pair gains duplicated lines or an identical function gains a copy, compared with `tools/duplication-baseline.json`. The native↔web `widget_host` twins were single-sourced in v0.8.3 and grew back to ~3.8k duplicated lines per side by 2026-11 (the web host stopped mirroring the page scroll), so share instead of copying: `op_editor_core::host_*_transitions`, `op_editor_ui::widgets::*_flow`, or the Jian crate that owns the type. After removing duplication, run `tools/check-duplication.py --update-baseline` to lock the gain in; `--report` lists the largest offenders.

- **op-editor-ui (widgets) stays wasm32-clean** (spec v19 §1.2). No skia-safe / winit / accesskit_winit. The `RenderBackend` trait is the only seam between widget code and platform.
- **Widget code lives in op-editor-ui only.** Hosts (op-host-native `widget_host.rs`, op-host-web `widget_host.rs`) are the ONLY files allowed to call `op_editor_ui::widgets::*`. Boundary script: `tools/check-widget-boundary.sh`.
- **Max 800 lines per file — zero violations workspace-wide.** As of `d2d8104c` no `.rs` file in `crates/` exceeds the cap, and the sibling-module split is the universal shape: a spine keeps the public surface and `mod` declarations, cohesive clusters move into siblings, and re-exports keep every import path and test name stable. Splits are pure code motion — when you split, do not also change behaviour. Test modules follow the same rule (`foo_tests.rs`, or a `foo/tests/` directory when the tests themselves outgrow the cap). Check with `find crates -name '*.rs' -exec wc -l {} + | awk '$1>800'`.
- **Blocking on a future from sync host code goes through `op_host_services::chat_runtime::block_on_anywhere`.** A bare `Runtime::block_on` (or a privately-built current-thread runtime) aborts with "runtime within runtime" when the caller happens to sit on a tokio worker. `block_on_anywhere` picks the safe strategy for whichever context it is called from; it is the only sanctioned entry point and is exercised by tests for the no-runtime, multi-thread-worker, and borrowing-non-`Send`-future cases.
- **Fallible paths carry typed error enums, not `String`.** The whole workspace is converted (80+ enums; `Result<_, String>` survives at exactly two documented boundary sites). Find the domain's enum in its `*_error.rs` / `error.rs` sibling module (e.g. `CliError`, `ProgramError`, `WebCanvasError`, `McpServeError`, `ExportError`, `McpLiveError`, `DocIoError`, `ImageGenerateError`). The pattern to copy: one enum per failure domain in its own sibling module, structured fields instead of pre-formatted text, a `Display` impl that reproduces the previous message **byte-identically** (so user-visible strings and their tests don't move), and `From` impls that collapse the `map_err` adapters at the call sites. New fallible code should introduce or reuse an enum rather than add another `Result<_, String>`.
- **Web bundle ceiling: 6 MiB gzip + 0 env.\* imports.** Enforced by `tools/check-wasm-bundle.sh`. The CanvasKit bundle carries the full app logic (codegen AI pipeline, Figma parser, AI/live-sync, collaboration) plus the still-embedded AI skill corpus (~1.1 MiB of markdown via `include_dir!`), so the ceiling sits well above the retired skia raster path's 1 MiB (**4.99 MiB today**, measured 2026-09-26 after the schema serde de-duplication cut ~0.7 MiB; the ceiling is a runaway-regression tripwire, not a budget). Re-baselined from 8 MiB once the ~2.4 MiB of preview JPEGs moved out — see below. The 0 env.\* guard still holds — CanvasKit needs no libc shim.
- **Product assets are embedded on native and fetched on wasm.** `op-editor-core/src/web_assets.rs` is the platform-free half: a process-global `route -> bytes` registry with single-flight, a widget-records / host-drains request queue, and `Absent/Pending/Ready/Failed` states. The widget layer calls `web_assets::request(route)` from paint and draws a placeholder; `op-host-web/src/web_asset_fetch.rs` drains it once per frame over XHR and installs the bytes. Native keeps its `include_bytes!` unchanged behind `#[cfg(not(target_arch = "wasm32"))]`, so desktop behaviour is byte-identical. Assets are served from `/pkg/assets/…` (**not** `/assets/`, which belongs to the hub frontend) and staged into the bundle by `tools/stage-web-assets.sh`, which `check-wasm-bundle.sh` runs as step 4 and both the CI workflow and `Dockerfile.web-rust` inherit. Moved: the Prompt Center (~2.1 MiB) and 96 Scene Template preview JPEGs (~4.4 MiB), the 96 scene-template `.op` documents (~7.8 MiB), and `iconify-catalog-core.json` (~452 KiB) — ~14.8 MiB of staged assets in total. Still embedded everywhere: the `op-ai-skills` corpus (~1.1 MiB, `include_dir!`).
- **The icon-catalog split is opt-in, the rest is `cfg(target_arch = "wasm32")`.** `op-editor-ui`'s `runtime-icon-catalog` feature is enabled only by `op-host-web`, which has a daemon to fetch from and a frame pump to install on. `op-web-sdk` renders iconFont nodes but has no daemon, so it keeps the embed — for that viewer "not fetched yet" would mean "never". Bundle ceilings are per-bundle and measured: op-host-web 6 MiB (4.99 MiB measured 2026-09-26), op-web-sdk 6 MiB (5.20 MiB measured).

## Document model (`shell-core/src/document/`)

Single source of truth for editor state — mirrors TS `useCanvasStore` + `useDocumentStore` + `useAIStore` collapsed into one.

```text
Document
├── pages: Vec<Page>          (id + name + nodes)
├── active_page_index
├── selected: NodeId          (NONE = no selection)
├── tool: Tool                (Select / Rect / Ellipse / Polygon / Line / Pen / Text / Frame / Hand)
├── viewport: Viewport        (pan_x / pan_y / zoom + zoom_at + pan)
├── chat: ChatState           (messages, input, focused, anchor, collapsed)
└── ui: UiState               (sidebar_open, layer_panel_width, property_panel_width,
                               property_focus, property_input: TextInputState,
                               settings_input: TextInputState,
                               agent_settings_open, agent_settings (focus, tab, connected[5],
                               mcp_server, mcp_cli_enabled[8], images_*, hover_provider),
                               color_picker, pen_in_progress, pen_cursor_doc,
                               pending_pen_history,
                               layer_context_menu, page_context_menu,
                               theme_mode, locale, locale_picker_open,
                               shape_picker_open, shape_tool,
                               flex_layout, size_fill_width / fill_height / hug_width /
                               hug_height / clip_content, fill_type, fill_type_picker_open,
                               property_tab (Design|Code))
```

Mutators on `Document`:

- `commit_property_edit(focus, value)` — write parsed f32 to position / size / rotation / stroke width.
- `set_selected_color(is_fill, color)` — write hex-parsed `Color` to fill or stroke.
- `set_selected_bounds(rect)` — handle-drag resize.
- `set_selected_rotation(radians)` — rotation-ring drag.
- `translate_selected(dx, dy)` — node-drag move (recurses into descendants when the matched node is bounded so children don't detach).
- `delete_selected()` — remove the selected node from its parent's children (Delete / Backspace shortcut).
- `duplicate_selected(&mut next_id, offset_doc_px)` — deep-clone with fresh ids; lifts the allocator past `max_node_id() + 1` (`checked_add` so `u64::MAX` returns None instead of colliding).
- `reorder_selected(ReorderDirection::Up | Down)` — swap with next/prev sibling (`[` / `]`).
- `deselect_all()` — clear selection (Escape last tier).
- `max_node_id()` — largest raw id across pages + children, for the duplicate allocator guard.
- `node_at_doc_point(p)` — top-most-first hit-test honoring per-node rotation.
- `start_pen_path` / `add_pen_point` / `finish_pen_path` (`document/pen.rs`) — multi-anchor `NodeKind::Path` builder; history snapshot captured BEFORE the first anchor so undo restores pre-pen state; finish strips 1-anchor (invisible) paths instead of polluting the undo stack.
- `group_selected` / `ungroup_selected` (`document/grouping.rs`) — Cmd+G / Cmd+Shift+G; group wraps selected siblings under a fresh `NodeKind::Group` whose `aggregate_bounds` covers the union.
- `add_page` / `duplicate_page` / `remove_page` / `rename_page_committed` (`document/page_mutators.rs`).
- `open_color_picker(target, click_y)` (`document/color_picker.rs`) — anchors a floating HSV picker; HSV stays anchored across the RGB-rounding cycle so dragging the hue slider doesn't visibly snap.

`Node.rotation: f32` (radians, cw +); paint applies `RenderBackend::rotate(radians, pivot)` around the node's centre. Bounded-Frame drag carries descendants — children's bounds are document-space-absolute. `Node.corner_radius: f32` (doc-px) is honored by Rect / Frame paint via `fill_round_rect` / `stroke_round_rect` when `radius * zoom > 0.5`; below that threshold paint collapses to `fill_rect` / `stroke_rect`.

`Node::aggregate_bounds` returns child-union bounds for container nodes (Group / unbounded Frame) so the property panel reports meaningful W/H.

`NodeKind` now spans Frame / Group / Rect / Ellipse / Polygon / Line / Text / Path / Other; each has its own canvas paint (oval, triangle polygon, diagonal line, fill+stroke rect, polyline through `node.points`, draw_str). The `RenderBackend` trait grew `fill_oval` / `stroke_oval` / `fill_polygon` / `stroke_polygon` / `rotate` / `fill_svg_path` so both native + web backends can paint them; `fill_svg_path` covers brand logos that ship as filled SVG paths in a non-24×24 viewBox.

`FillType { Solid, LinearGradient, RadialGradient, Image }` + `FlexLayout { Free, Vertical, Horizontal }` drive the property panel's dropdowns / button groups; both live on `Document.ui` so toggles persist across selection changes.

## Widgets (`shell-core/src/widgets/`)

| Widget            | Section                                                                                                                              | File                                                                                                                                    |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------- |
| TopBar            | Top — file name, agent chip, theme/i18n/fullscreen, sidebar toggle                                                                   | `top_bar.rs`                                                                                                                            |
| LayerPanel        | Left rail — Pages + Layers sections                                                                                                  | `layer_panel.rs`                                                                                                                        |
| Toolbar           | Vertical floating column — Select / shape slot / Text / Frame / Hand                                                                 | `toolbar.rs`                                                                                                                            |
| ShapePicker       | Toolbar shape-slot dropdown (Rect / Ellipse / Polygon / Line / Pen / Icon / Import)                                                  | `shape_picker.rs`                                                                                                                       |
| CanvasViewport    | Center — node tree + grid + viewport transform                                                                                       | `canvas_viewport.rs`                                                                                                                    |
| PropertyPanel     | Right rail — 设计/代码 tabs + 10 sections + interactive inputs (X/Y/W/H/R, hex, stroke width) + flex/size toggles + fill-type picker | `property_panel.rs` + the `property_panel_*.rs` family + `property_panel/`, `property_panel_snapshot/`, `property_panel_tests/` |
| AIChatPlaceholder | Floating — chat with drag + 4-corner snap + collapse pill                                                                            | `ai_chat_panel.rs`                                                                                                                      |
| LocalePicker      | TopBar Globe-button dropdown (15 native names + Check)                                                                               | `locale_picker.rs`                                                                                                                      |
| StatusBar         | Floating bottom-right — zoom controls + the motion timeline toggle (film glyph, desktop editor only)                                 | `status_bar.rs`                                                                                                                         |
| MotionTimeline    | Docked under the canvas (toggle: StatusBar film or `M`) — one screen's animations for one trigger on absolute time: screen dropdown, tabs, play/loop/zoom, ruler, tree-indented lanes with property sub-tracks, playhead; top-edge height drag | `motion_timeline.rs` (view) + `_rows.rs` + `_layout.rs` (one walk for paint + hit) + `_paint.rs` + `_flow.rs` (shared input) + `canvas_paint_scene.rs` |
| icons             | lucide d-string library (50+ icons; 24×24 viewBox stroke art)                                                                        | `icons.rs`                                                                                                                              |
| brand_icons       | Claude / OpenAI / Gemini / Copilot / Antigravity / Grok filled logos + OpenCode primitive logo                                      | `brand_icons.rs`                                                                                                                        |
| ColorPicker       | HSV overlay (Cmd-Shift-C or fill/stroke swatch click) — sat/value box + hue strip + hex input                                        | `color_picker.rs`                                                                                                                       |
| LayerContextMenu  | Right-click overlay on layer rows + page tabs (Rename / Duplicate / Delete / Group / Ungroup / Lock / Hide; subset on page tabs)     | `layer_context_menu.rs`                                                                                                                 |
| AgentSettings     | Cmd+, modal — 880×640 with sidebar nav (Agents / MCP / Images / System) + scrollable right pane                                      | `agent_settings_panel.rs` + `agent_settings_{i18n,images,mcp,system}.rs`                                                                |
| theme             | shadcn-dark palette tokens (incl. `canvas_surface`)                                                                                  | `theme.rs`                                                                                                                              |
| i18n              | 15 canonical locale catalogs, 2,347 direct keys each, sharded main → `_git` → `_panel` → `_collab` → `_motion` in the `op-i18n` crate                       | `op-i18n/src/i18n/{en,zh_cn,zh_tw,ja,ko,fr,es,de,pt,ru,hi,tr,th,vi,id}{,_git,_panel,_collab,_motion}.rs`                                                 |

## Theme + i18n

`Document.ui` carries chrome-level state including `theme_mode` (Dark/Light), `locale`, and `locale_picker_open`:

- `Document::theme()` returns the active `Theme`. Widget builders read it instead of hardcoding `Theme::dark()`, so flipping the TopBar Sun icon reflows the entire chrome.
- `Document::t(key)` translates via `i18n::translate(self.ui.locale, key)`. Keys retain the retired TS app's dot.case convention (`common.untitled`, `pages.title`, `layers.title`, `ai.newChat`, `ai.tipSelectElements`, `rightPanel.design`, `layout.flexLayout`, `fill.title`, `stroke.title`, `effects.title`, `export.title`, `property.createComponent`, `topbar.agentsAndMcp`), but the Rust tables are now the canonical source.
- 15 supported locales (matches TS dropdown order): EnUs / ZhCn / ZhTw / Ja / Ko / Fr / Es / De / Pt / Ru / Hi / Tr / Th / Vi / Id. Each carries a `display_name()` (English / 简体中文 / 繁體中文 / 日本語 / 한국어 / Français / Español / Deutsch / Português / Русский / हिन्दी / Türkçe / ไทย / Tiếng Việt / Bahasa Indonesia).
- TopBar Globe-button is a 44 px-wide compound (globe + chevron-down) opening a `LocalePicker` dropdown. Native applies a clicked locale immediately; web closes the picker but keeps the old locale while an uninstalled runtime catalog is pending, then mutates `Document.ui.locale` once the JSON is ready. Clicking outside (or the Globe again) closes silently. The picker paints as the top-most overlay so it covers chat / status / canvas.
- Multi-script chrome strings (한국어 / हिन्दी / ไทย / Tiếng Việt) render against per-codepoint typeface lookups (`FontMgr::match_family_style_character` cached per `i32` in `NativeBackend`), with each string broken into contiguous-typeface segments before draw.
- Locale tables are hand-maintained in Rust, and each locale is **five files, chained by fall-through**: the main table `<locale>.rs` ends its `match` with `_ => return super::<locale>_git::lookup(key)`, the Git shard ends with `_ => return super::<locale>_panel::lookup(key)`, the `_panel` shard ends with `_ => return super::<locale>_collab::lookup(key)`, the `_collab` shard ends with `_ => return super::<locale>_motion::lookup(key)`, and the `_motion` overflow shard (motion, audio and cursor-swarm strings) ends with `_ => return None`. The catalog is 2,347 direct keys per locale (`catalog_integrity_tests.rs` asserts the exact number). Native builds compile all 15 tables. On wasm32, `op-host-web` enables `op-editor-ui`'s forwarding `runtime-locale-catalog` feature; `op-i18n`'s source-side feature + target double gate then keeps only en-US + zh-CN embedded. `tools/export-i18n-catalogs.py` validates the same 2,347-key equality and generates the other 13 BCP-47 JSON files for `tools/stage-web-assets.sh` to place under `/pkg/assets/i18n/`.

  **Adding a new key: put it in `<locale>_motion.rs` (the terminal overflow shard), in all 15 locales; start a further shard when it nears 800 lines.** The main tables sit at or just under the repo's 800-line ceiling (`zh_cn.rs` is exactly 800, `en.rs` 798), so a new entry there does not fit — the `_panel` shards exist precisely to absorb overflow and have room. Only edit a main or `_git` table when you are changing the wording of a key that already lives there. Then bump the expected count in `catalog_integrity_tests.rs` and run:

  ```sh
  cargo test -p op-i18n
  ```

  Catalog integrity tests enforce the exact cross-locale key set across all four shards, reject duplicate or unsupported match arms, and require every translation to preserve the English placeholder set. The `i18n/mod.rs` tests were split into sibling modules alongside it (`tests.rs`, `catalog_integrity_tests.rs`, plus per-feature key guards: `figma_property_panel_key_tests.rs`, `html_import_key_tests.rs`, `missing_fonts_key_tests.rs`, `preview_device_key_tests.rs`, `vector_fidelity_property_keys.rs`) — add a feature's key guard next to those rather than growing `mod.rs`. `tools/convert-locales.py` is a deliberate failing shim because its retired TypeScript source no longer exists. Runtime lookup still falls back through English and then the raw key for debug visibility, while the tests prevent shipped locale gaps.

## Several documents, projects and agents

The desktop holds several documents open as tabs in one window; `WidgetHostNative.editor_state` is always the document ON SCREEN and every other open document is parked in `op-host-desktop/src/document_registry.rs` (`DocumentSlot`). The split between what moves with a document and what stays app-level is `op-editor-core/src/document_scope.rs` (`DocumentScope`, exhaustive destructure: a new `EditorState` / `EditorUiState` / `ChatState` field fails to compile until classified). `WidgetHostNative::swap_document` (user-visible switch) and `with_parked_document` (a side-effect-free lens used to run a parked document's agent pump or an MCP call) are the only two seams; both swap the derived caches (`DocumentCaches`) and a process-unique document epoch together with the document. Never reuse the older `replace_editor_state` / `install_open_document` for a tab switch.

- **Info bar (replaces the old tab strip)**: the middle of the TopBar shows the ACTIVE file, not a strip of tabs; the Projects dock is the file navigator. `ActiveFileInfo` (`op-editor-core/src/active_file_info*.rs`, built by `TopBar::for_editor_state`) feeds `top_bar_info{,_paint,_text,_flow}.rs`: breadcrumb `project › folder › file` (click = reveal the row in the dock via `ProjectRequest::RevealFile`; rename stays in the dock), save state, a Git branch, an 'N other unsaved' chip (opens the Cmd+K switcher on the first dirty row), an agent dot when a run is in ANOTHER tab, and a page chip (>= 2 pages; native only) opening a dropdown that switches pages through the shared `switch_page` helper (`page_switch*.rs`, also used by the left rail). A drop ladder (`DROP_LADDER`) removes items in a fixed order at narrow widths and never overlaps the Home button, Git button or agent chip. Autosave runs only after a successful agent run, so the bar never implies periodic autosave. Kept from the old design: `document_tabs.rs` (`DocumentTabView` / `DocumentTabRequest`), Cmd+1..9, Cmd+W, Cmd+K. Every open path (menu, Finder, drag-drop, second launch) still opens a document; an already-open file switches instead.
- **Projects dock**: far-right column (`projects_dock*.rs`, `host_canvas_geometry::projects_dock_rect`), always visible when the host supports tabs and a project is known, collapsible; the Design/Code panel sits beside it. A project is the root `op-host-services/src/project_root.rs` resolves for a file (nearest `.git` / `package.json` / ... ancestor; a file in `designs/` belongs to the folder above). The host (`op-host-desktop/src/projects_host.rs`) fills `editor_ui.projects_panel` from open documents plus `<root>/designs/*.op` and executes its requests. Right-edge geometry is single-sourced: anything anchored to the right edge goes through `host_canvas_geometry`.
- **Agent runs belong to a document** (`document_runs.rs`, `document_runs_host.rs`): each slot owns its chat / design / sub-agent runs, pumped every frame (the on-screen one directly, parked ones through the lens). A run only ever touches its own document; `agent_indicators` is scoped per `DocumentId`. Tab status (Running / NeedsReview / Done / Error) comes from the run. Chat transcripts are in-memory only. Agents start in their document's project root (`ChatLaunchContext`).
- **Background documents keep working without a view switch**: render, layout, write diagnostics, finalize and export already ran on a parked document through the lens (`mcp_parked_document_lens_tests.rs` proves it and that the on-screen document's selection, viewport, page, epoch, undo depth and tab order stay untouched). Image-slot filling is now per document (`DocumentRuns.image_search`, `image_enrichment_host.rs`, `image_search_session/parked.rs`): it travels with the document, is not reset on a tab switch, results apply inside the lens to the document that owns the slot, a parked document is checked at most every 250 ms (edited documents only, one per frame, none while >= 16 jobs are in flight) and a closed document drops its results. Missing fonts are checked for parked documents too (`font_download_parked.rs`, one per frame per 500 ms, same limits and no repeat downloads). `background_pump.rs` pumps runs, images and fonts from `new_events` when no redraw pumped for 150 ms, so in-app agents keep going while the window is occluded (not verified on a real occluded macOS window). A run finishing in the background never switches the on-screen document.
- **MCP addressing** (`op-host-services/src/mcp_live/`): every live tool takes `documentId` (`d<N>.<nonce>`, a 6-hex nonce chosen per launch; a bare `d<N>` or a stale nonce is accepted only when exactly one document is open, else `StaleDocumentId` lists the open ones); resolution order is route `/mcp/d/<id>`, the argument, the single open document, else a refusal listing the open documents. `list_documents` lists them. No `Mcp-Session-Id` is minted (the MCP 2026-07-28 spec dropped protocol sessions). One serial lock per document; the Phase-0 epoch check is per document; `operationId` makes a retried write idempotent; `filePath` of an open document is refused (except `save_document` naming the document's own file, which saves in place); `create_document { projectRoot, name }` gives an untitled document its file at `<projectRoot>/designs/<name>.op` (never overwrites). The desktop adapter is `mcp_document_resolver.rs` (`DesktopDocumentResolver`). Editor-spawned ACP agents get `mcp_url_for_document`.
- **Safety net** (not a substitute for saving): `op-host-desktop/src/recovery_*.rs` snapshots every DIRTY document (on screen or parked) into `<settings dir>/recovery/` (one `<launch>-<docid>.op` + manifest per document; atomic; 30-day / 200 MB prune) periodically (worker-thread writes, UI-thread capture, skipped during a drag/text edit), synchronously before an agent run starts and on exit (so a Dock quit / logout is recoverable: casement's `applicationWillTerminate` reaches `exiting`). Entries clear on save ack, tab close, and an explicit Don't Save. On launch, entries of other (dead) launches are offered for recovery as dirty tabs; entries of a live other instance are ignored. Worst case on SIGKILL: ~10 s of edits (more during a drag or text edit). Quit cancels agent runs only AFTER every save prompt; `op stop` goes through `confirm_close`.
- **No silent replacement**: whole-document imports (`.fig`/`.html`/`.zip`) and Scene Template generate/open run only into a pristine untitled tab (`active_document_is_pristine_untitled`: one empty/blank-starter page, unchanged, no chat); otherwise a new untitled tab is opened first (`import_target_host.rs`, `scene_template_tab_host.rs`). Joining a collaboration session as a guest follows the same rule (`collab_join_target_host.rs`: the join runs into a pristine untitled tab or a new tab opened BEFORE the runtime leaves Idle; a join that cannot get a tab is refused; a cancelled or failed join closes its unused tab). A Home brief swap reopens the replaced document (with unsaved work and its path) as a background tab after the swap (`home_document_swap_host.rs`); two swaps before one drain, or the old chat, can still be lost. The per-session UI state (`CollabUiState`: phase, participants, presence, pending admissions/edit, notices, panel state) travels WITH its document (`collab_ui_state/session_scope.rs`, `exchange_session`, exhaustive destructure); `availability`, `transport_capabilities` and `panel.relay_region` stay app-level. A collaboration session stays attached to ITS document while the user switches tabs: each slot owns its own `CollabRuntime` (`SlotLocalState.collab_runtime`; `DesktopApp.collab_runtime` is always the on-screen document's, `collab_slots_host.rs` rotates them on a switch and one constructor installs the wake notifier on every runtime). Every frame the on-screen runtime and each parked slot with a live session are polled (parked ones through `with_parked_collab_session`, no redraw unless the phase changes) so tickets renew and remote commits apply. `document_switch_blocked` now blocks only while a local edit is in flight or the session is Starting/Joining/Authenticating (never for Reconnecting). `with_parked_document` refuses by the TARGET document's own session; MCP/agents/import/revert/create_document on a collaborated parked document stay refused (`UpdateEditorMeta` answers 409), a guest's shared document is never written to the recovery dir (on screen or parked; `holds_someone_elses_document` in `recovery_host.rs`), still ONE session per process, closing a collaborated tab or quitting WARNS (never blocks) and `exiting` leaves every runtime. Not done: several concurrent sessions, tab/Projects badges for live sessions, an 'away' presence. A parked session that ends or keeps failing marks its tab `Error` (`CollabUiState::session_lost`) and toasts once.
- **MCP request deadlines**: every mutating live request carries a `Ticket` (Pending -> Started -> Done | Cancelled, CAS) with the caller's own deadline (`mcp_live/request_ticket.rs`, `live_timing.rs`, injectable `Clock`). The pump drops an expired request unrun; the caller reports `HostBusy` ("NOT applied — retry") only if it cancelled first, else waits a 2 s grace and reports `OutcomeUnknown`. The operation log remembers Applied and in-doubt outcomes only, so a retry is applied exactly once.
- **MCP stays answerable while a document is busy**: a document's gate (mutex held for a whole tool call) is taken by `mcp_live/gate_wait.rs` (`try_lock` poll every 10 ms) instead of a parked `lock()`: the wait ends at the request's own gate budget (10 s, injectable `Clock`) with `DocumentBusy` (wire code; the report names the tool that holds the gate and for how long, nothing was changed), at most 2 waiters per document (a third is refused at once), and when the caller's socket closes (`peer_liveness.rs`, `ClientGone`, nothing runs). `in_flight.rs` / `in_flight_report.rs` track who runs and who waits; a watchdog on the accept loop (1 s tick) logs a call that runs long. `MAX_LIVE_CONNS` is 128 (over it: HTTP 503 `server busy` at accept). Only heavy calls are admitted to the in-flight registry (more than `MAX_HEAVY_IN_FLIGHT` (48) at once are refused with `DocumentBusy`); `ping`, `initialize`, `tools/list`, notifications and `list_documents` take no gate. The server writes its own log `<settings dir>/logs/mcp-live.log` (0600, rotated at 1 MiB, 3 kept; tool names, document ids, durations and outcomes only, never a body, token or file content): read it first when MCP stops answering. Not verified against a real 31k-node wedge or a real Claude Code retry loop.
- **Write feedback and `finalize_design` have time budgets**: root cause found on a real 19.8 MB / 30k-node / 680-frame copy: `finalize_design` repaired every root with passes that each did O(page) work (cloning the document twice per call, rebuilding the page layout per root and round, building a 30k-entry id set on every `EditorState::apply`, serialising a whole subtree per node or patch): 470-845 s for `root_ids`, over 14 min for the whole page. Now: `op-orchestrator/src/work_budget.rs` (injectable clock, node tick every 256 nodes) bounds write feedback (8 s: a skipped scan is named in `diagnosticsSkipped`, only when non-empty, the write still lands; a fast write is byte-identical) and `finalize_design` (20 s: runs on a clone, returns `ToolFailed` `finalize_design stopped after 20 s at stage <name>; nothing was changed`, retry with `root_ids` naming fewer sections; a result with skipped scans is `warn`, never `pass`). `layout_memo.rs` reuses the page layout per live state and `with_root_focus` lays out one root during the contract sweep (needs the additive function in `op-pen-loader`'s `editor_scene.rs`); `lint_tables`, `next_sequential_counter` and the snapshot / variable-ref scans are linear; `PatchNodeData` skips the subtree when the patch names no `children`, `type` or `id`. Measured `root_ids` ~10-17 s under load. Still open: whole-page cleanup (`headline_tail_fit`, `hero_bleed`, ...) clones the document per root, so it is bounded by the budget, not fixed; the 8 s budget covers the scans only, not the clone and repairs in `diagnose()`; which exact call wedged the owner's machine is unknown. Bench: `op-smoke` `wedge_bench*.rs`.
- **Revert Last Agent Run** (Edit menu, active document only): `run_checkpoint.rs` keeps ONE in-memory `EditorSnapshot` per document (nodes and image payloads are `Arc`-shared, ~19 ms to capture on a 22k-node document) taken together with the pre-run recovery snapshot when a send launches; a new send replaces it, a whole-document replace drops it. The revert asks for confirmation (it also discards the user's edits since the run began) and is ONE Cmd+Z step (`EditorState::revert_to_snapshot_with_undo`). Refused while a run is live.
- **MCP path policy and token** (live server only; headless CLI keeps open paths): every path-bearing tool argument must resolve inside the project root of an open document (`mcp_live/path_policy.rs`; no `..`/escaping symlinks/hidden dirs, never over a file open in any tab; writes are atomic). Request bodies are capped (8 MiB tool calls, 64 MiB document sync). `mcp_require_token` (default OFF) makes the server require `Authorization: Bearer` (0600 token file beside the settings); integrations write the header for CLIs that support it; Grok Build, ZCode, DeepSeek Harness, editor-spawned ACP agents, `op` and the browser-extension routes stop working with the flag on.
- **Projects host cost**: the project root of each document is memoized (`op-host-services/src/project_root_cache.rs`, 256-entry LRU, 30 s TTL; `cached_project_root_for`), the `<root>/designs` scan runs on a worker thread (one in flight, abandoned after 5 s and the last listing kept, max 500 files per project, symlinks only if they resolve inside the project), an idle frame does no file-system work, and a failed New design shows a toast and retries a colliding name up to 20 times.
- **Wrong-tab guards**: Save As, `create_document` and recovery restore refuse a path that is open in ANOTHER tab (`save_as_target_guard.rs`, `OpenInAnotherDocument`); `McpPumpOutcome` carries `replaced: Vec<DocumentId>` and `created: Vec<(DocumentId, PathBuf)>` and the desktop applies each follow-up to its own document (`apply_mcp_pump_outcome`).
- **Open Project** (File menu / Cmd+Shift+O / drop a folder / the dock's empty state): `projects_host_open.rs` + `projects_host_scan_tree.rs` walk an opened folder for `*.op` (and `*.fig`) off the UI thread (one scan in flight; skips 12 named directories and every hidden entry; depth 12, 2000 files, 200k entries, 10 s budget → `Truncated` / `Slow`; directory symlinks are never followed). Opened folders persist as `open_projects` in settings (cap 50), are held in a per-registry `ExplicitRoots` set (`project_root_explicit.rs`; the deepest opened folder wins over an inferred marker root; unsafe roots such as `/` and home are refused), become the agent working directory, and feed MCP `extra_roots`. This replaces the old "max 500 files per project" cost bullet for opened folders; inferred projects still list only `<root>/designs/*.op`.
- **`.fig` conversion**: opened folders also list `.fig` rows (`FIG` tag; status Convert / Converting / Converted / Failed). Clicking a row, or a "Convert all (N)" row, runs `openpencil-desktop --convert-fig <in> <out>` (`convert_fig_cli.rs`) as a CHILD process (timeout 120 s, at most 2 at once, input > 512 MB refused, root re-validated at start). Output is `<stem>.op` beside the `.fig` and never overwrites (`-converted`, `-converted-2`, ...); the `.fig` is never touched; a batch never opens tabs.
- **Empty `.op` files**: opening a zero-byte `.op` writes a valid blank document first (`op-host-services/src/doc_io/empty_file.rs`) and shows a notice (`empty_file_notice.rs`); the same rule covers `filePath` MCP calls inside the path policy.
- **Claude Code chat binding**: a `ClaudeCodeProvider` chat turn registers an extra MCP server `openpencil-doc` at the launching document's `/mcp/d/<id>` (`chat_claude_mcp.rs`, `chat_session_launch_mcp.rs`; `--mcp-config`, no `--strict-mcp-config`), fixed at launch; the turn's system prompt tells the model to use `mcp__openpencil-doc__*`. A required token goes in a 0600 temp file, never the URL or argv. Classification / design helpers stay unbound. Not verified against a real `claude` run: which server the model prefers when the global `openpencil` entry also exists.
- **Agent-facing MCP metadata**: `initialize` carries `instructions` (`mcp_serve/server_instructions.rs`, < 4000 chars: Claude Code cuts at 4096), `tools/list` carries `annotations` derived from `TOOL_PROFILES` (`tool_annotations.rs`; a new non-`InMemory` read tool is NOT read-only until reviewed) and Claude Code's `anthropic/alwaysLoad` (lean tools) / `anthropic/maxResultSizeChars` `_meta` keys; errors read `Error: [Code] message`; unknown node ids are rejected at one gate (`call_gate.rs`); the wire result omits `image_base64` when an image block is present (the in-app chat agent still receives it).
- **Local-only (default)**: `op-auth-bridge` feature `local-only` (default on) skips the signed prebuilt in `build.rs`, makes `available()` false and ignores `OPENPENCIL_DEV_FAKE_LOGIN`; account / collab chips, Home sign-in, the Account settings tab and all collab actions disappear through the existing stub path. Nothing is deleted; `--no-default-features` on `op-auth-bridge` (a dependent cannot opt out: Cargo unifies features) restores the backend. Still reaches out: model probe, Iconify and the image providers. The update check is OFF for good until the fork has signed releases: `op-host-desktop/src/update_check/release_channel.rs` holds the fork's owner / repo and `RELEASES_ENABLED = false`; while false there is no request, the menu check and Settings > System say "Managed from source" (`UpdateStatus::Unavailable`), `download_and_open_installer` returns early, and `installer_url` can only build a URL for the configured owner / repo (it refuses a version or name with `/`, `..`, `?`, `#`, `%`). Turning it on needs installer signature verification first. Not changed: the iOS `UpdateChecker.swift` and `op skill:install` still point at the upstream project.
- **Rename from the dock**: a `.op` row renames by double-click (two presses within 400 ms) or its hover pencil; `.fig` rows, folders and non-`.op` files do not. The state machine is `op-editor-core/src/project_rename*.rs`, the field is `projects_panel_rename.rs`, native input routing `op-host-native/.../project_rename_input.rs`, execution `op-host-desktop/src/projects_host_rename*.rs`. The host re-validates (path inside a shown root, regular file, valid name: trimmed, no separators / leading dot / `<>:"|?*`, stem <= 120 bytes, no existing entry) and renames with a no-replace primitive (`renamex_np(RENAME_EXCL)` on macOS, `renameat2(NOREPLACE)` on Linux, check-then-rename fallback with a documented tiny race). The tab (on screen or parked), recents, recovery manifest, Git binding and MCP `list_documents` follow the new path only after the disk rename succeeded; dirty state, undo and agent runs are untouched. Refused while the file is open in two tabs, a save is in flight, or a `.fig` conversion writes it. F2 is not wired (the dock has no keyboard focus yet).
- **Save in place and autosave**: `save_document` WITHOUT `filePath` saves the addressed document to its own file through the Cmd+S writer (`op-host-services/src/save_in_place.rs`, `mcp_live/save_in_place_route.rs`; atomic temp + rename). It refuses an untitled document (hint: `create_document`), a collab session, a save in flight, an unrecorded baseline, and a file changed on disk since it was opened or last saved (`disk_fingerprint.rs`: size + mtime + inode, kept per path in `op-host-desktop/src/disk_baseline_host.rs`). The write runs on the UI thread (a very large document stalls one frame). `save_document` with a `filePath` that is the addressed document's OWN file is the same in-place save (`save_in_place::own_path_claim`, compared on the UI thread with `path_policy::names_open_file`; it runs before the path policy, which would refuse that path; headless `--mcp` does the same). Any other `filePath` still writes a copy, and a path held by ANOTHER tab is still refused. When the LAST live run of a file-bound dirty document ends SUCCESSFULLY the host saves it too (`agent_run_autosave.rs`, pure `should_autosave_after_run`; cancelled / errored / untitled runs never save; a parked document is saved through the lens; failure toasts and leaves the document dirty). The setting `autosave_on_agent_run_end` defaults to true and is read from the settings file only (no Settings UI yet).
- **Version safety (phase 1)**: (1) every overwrite of an EXISTING `.op` keeps the previous bytes first (`op-host-services/src/doc_io/version_backup.rs`): `<settings dir>/history/<sha256(canonical path)[:32]>/<UTC ms>-<size>.op` + `meta.json`, 0600 / 0700, newest 20 versions per file and 512 MiB in total (oldest first, never the newest of a file), skipped for a missing file, identical bytes, files > 256 MiB, symlinks and files under the settings dir; a backup failure only logs and never blocks the save; on for the GUI and for headless `--mcp` / `--mcp-http` (via `replace_file_keeping_previous` in `write_atomically`), off for `--serve-web`. There is NO menu item for it yet: restore by copying a file out of that folder. (2) Cmd+S, File > Save, the Save button of the close / quit prompts and Save As onto an existing path now check the disk fingerprint (`save_session/conflict*.rs`): unchanged = silent save, file missing = recreate, changed or baseline unknown / `Stale` = ONE prompt Overwrite (Yes; the disk version is already backed up) / Save a copy (No; `<name>-copy.op`, `-copy-2`, ...) / Cancel; no dialog = Cancel; MCP and autosave still refuse (`ChangedOnDisk`) and the autosave toast names the reason and keeps the document dirty. Git reloads refresh the baseline of the documents they reload but NOT of other tabs. (3) every open path records the baseline BEFORE reading the file (a change in between = stale); a recovery restore is always `Stale` (the first save prompts). Known gaps (later phases): the headless writer backs up on every write so ~20 writes push out older versions; no file watcher / 'changed on disk' mark / Reload from Disk; recovery manifest has no base fingerprint; `.fig` and Home swap not re-checked; no lock for two app instances; no fsync before rename (the old comment claiming one was wrong and is fixed). Not verified: real macOS dialogs, a real `git checkout`, power loss.
- **Version safety (phase 2: content-aware, early notice)**: root cause of the owner's false 'will overwrite' prompts was git: with several worktrees, `git merge` / `checkout` / `pull` rewrite a project's `.op` files OUTSIDE the app (new inode + mtime, often identical bytes) and the fingerprint was size + mtime + inode only. Now the baseline also carries a sha256 of the bytes the editor last READ or WROTE (`op-host-services/src/content_hash.rs`, `DiskBaseline` in `disk_fingerprint.rs`, hashed from bytes already in memory at load and while streaming the save: `doc_io/streaming_save.rs`); only when the cheap fingerprint differs does `disk_verdict.rs` read the file once (cap 256 MiB) and compare: same content as the baseline, or already equal to the bytes about to be written = NOT a conflict (baseline refreshed silently, no prompt, same rule for MCP / autosave); a real change = conflict (cost on a 17.6 MB file: ~37 ms hash at load, ~66 ms read + hash on the conflict path, ~0.5 ms extra per save). `external_change*.rs` + `external_reload_host.rs` check open tabs on window focus, on tab switch and on the dock rescan tick (one file per frame, only while focused; stat first, hash only when it differs): a CLEAN tab reloads from disk silently with a toast (one undo step; keeps viewport, shown page by index, surviving selection; a live run / collab / in-flight save / property edit defers it), a DIRTY tab or one with a live run is left alone and marked 'changed on disk' (info bar chip + dock row; documents outside any project have no mark yet), a deleted file keeps 'not on disk', an unparsable file (conflict markers) is marked and not re-parsed until it changes; a reload invalidates the Revert-Last-Agent-Run checkpoint. The save prompt now explains (`save_session/conflict_message.rs`: file name, 'changed on disk at HH:MM:SS (5m ago)', sizes such as 17.6 MB vs 12.8 MB, a git hint read from `.git` / the worktree `commondir` without running git, `git_activity.rs`) and maps the buttons for the tab's own file: Yes = save MY version as `<name>-copy.op` then load the disk version into the tab, No = overwrite (the disk version stays in history), Cancel. History retention: automatic writers (headless / MCP / autosave) coalesce within 60 s when the disk still holds what this process just wrote (the first version of a burst is kept), and the oldest version of the current session is never pruned. Still open: headless `--mcp` does not re-check the disk before each write, the Cmd+S baseline is read after the rename (a write in between is swallowed), the recovery manifest has no base fingerprint, `.fig` / Home swap, a lock for two instances, no menu item to browse or restore previous versions, no per-document mark outside projects. Not verified: real multi-worktree merges, real macOS dialogs.
- **Version safety (phase 3: writers and restore)**: (1) the headless `--mcp` / `--mcp-http` process keeps a `DiskBaseline` of what it last read or wrote and runs the phase-2 verdict before EVERY write (applier, `save_document`, idle / shutdown finalize: `mcp_serve/headless_disk.rs`): unchanged or content-identical = write and re-record; changed on disk = NOT written, the call returns `Error: [ChangedOnDisk] <file> changed on disk at HH:MM:SS (N min ago); nothing was saved ...` (new `ToolErrorCode::ChangedOnDisk`; a refused idle finalize only logs), the in-memory change stays, `save_document` with a NEW `filePath` is never refused (save a copy), and `open_document` (no `filePath`, or the file's own path) re-reads the disk version and resets auto-finalize; a deleted file is recreated; the lean catalog has no `open_document`, so the error tells the agent to reconnect or restart; live MCP still answers `[ToolFailed]`. (2) the baseline of a save is taken AT the rename (`doc_io/written_file.rs`: fstat of the temp file before, stat of the destination right after; a mismatch hashes the file: equal to the bytes written = keep, else `Stale`), so a third-party write between the rename and the old read-back is no longer swallowed (remaining races: check-to-rename, a write that keeps inode / length / mtime on a coarse-timestamp filesystem; empty-file init, legacy upgrade and Figma publish still read back; `persistence::handle_save` is unguarded and only reached from `confirm_replace`). A tab marked `Stale` at the rename gets no early 'changed on disk' notice, only the prompt on its next save. (3) the recovery manifest stores the base (fingerprint + content hash, serde defaults so old manifests load: `recovery_store/base.rs`); on restore a file whose content still equals the base is a clean continuation (first save does not prompt; a file that was merely touched now rebinds instead of opening as untitled), a different file stays `Stale` with the note `recovery.noteChanged`. Still open: a lock for two instances, `.fig` / Home swap re-check, viewport Follow, per-run page pinning, MCP agent status in the UI, a menu to browse and restore previous versions. Not verified: a real GUI + headless pair, real crash recovery.
- **Version safety (phase 4: auto-merge)**: a DIRTY tab whose file changed on disk is merged instead of only marked 'changed on disk' (default ON; `auto_merge_external_changes` in the settings file, no Settings UI; off = phase-2 behaviour). It needs a BASE, the document the editor last read or wrote (`op-host-desktop/src/disk_base_host.rs`): the exact `SharedDoc` of an acknowledged Cmd+S, else one full copy taken by the per-frame sweep while the tab is clean, used only while its hash equals the disk baseline's; after a restart only a restored tab whose file still equals the manifest base gets one (one extra parse). `auto_merge_host.rs` (pure part `auto_merge.rs`): gate (setting, no collaboration, no save in flight, no field being edited, no live agent run: that merges at run end before the autosave, via `check_external_change_now`; file untouched for 1 s; waits are re-checked every frame), parse THEIRS with the reload loader, `op_opmerge::typed::merge(base, clone of MINE, theirs)`, backup of MINE's bytes (`doc_io/premerge_backup.rs`, `<history>/<hash>/premerge/`, newest 5), install as ONE undo step (`EditorState::install_merged_document`, `merge_document_in_place`: epoch bumped, id counter reseeded, view and remapped selection kept, tab stays dirty), baseline AND base := THEIRS, toast `dialog.mergedFromDisk`. MINE wins a same-property conflict. Any abort, unparsable file, schema upgrade or failed backup changes nothing (mark + prompt, not retried until the file changes). Cmd+Z on the merge step marks the baseline `Stale` (`guard_merge_undo`, in the sweep and before a user Save): the next Save asks. Not verified: a real GUI or git run. Merge and backup run on the UI thread (19.8 MB document, release: base +91 MiB on 314, merge 272 ms, check to install 660 ms, resident near 1.3 GB until the allocator relief; bench `auto_merge_bench_tests.rs`, `OP_MERGE_BENCH_DOC`). Images only in the file lose their blur-up thumbnails on the next save. The phase-2 clean reload has the same undo gap.
- **Dock follows the disk, remove and create**: opened folders and inferred `designs` listings are rescanned on window focus regain, right after an in-app file operation, and every ~5 s only while the window is focused and the dock is visible and no scan runs (`projects_host_refresh.rs`, `projects_host_scheduler.rs`; the tick backs off to >= 3x the previous scan time; an unfocused or collapsed app does no file-system work; an unchanged listing publishes nothing, so scroll / collapse / selection / rename edit survive). An external rename shows as old row gone + new row present; an open tab whose file vanished keeps its document and its row shows "not on disk" (Save As to keep it). Remove is a recoverable "Move to Trash" (macOS `NSFileManager trashItemAtURL` via `objc2-foundation`, `projects_host_trash*.rs`; the `TrashBackend` trait has no delete operation; other platforms hide the action) with an inline two-step confirmation; refused for a file open in a tab, a save / convert / rename in flight, or a path that fails host re-validation. Folder and project-header "New design here" create `<folder>/Untitled.op` (unique name) and start the inline rename at once without opening a tab (`projects_host_create_here.rs`). Settings > System holds the `autosave_on_agent_run_end` switch.
- **Dock as the file navigator (open marks, loose documents, Cmd+K)**: an open file's row shows a Cmd+1..9 badge (the same index `shortcut_digit_for` uses; the last tab gets 9, tabs 9..n-1 and a lone document a dot), a hover close (x) instead of the refused trash, and middle-click closes it through the normal close flow. Open documents outside any project (untitled, or a file no project owns) are listed in an 'Open, not in a project' section built widget-side (`projects_panel_loose.rs`). Cmd+K opens the quick switcher (`op-editor-core/src/quick_switcher*.rs` state + fuzzy matcher: prefix, word-start, substring tiers, open documents first, then project files, then project names, 8 visible rows; widget `op-editor-ui/.../quick_switcher*.rs`; key pre-dispatch `op-host-desktop/src/keyboard_quick_switcher.rs`; state lives in `ProjectsPanelState.switcher` because `EditorUiState` is at the line cap). Cmd+P stays Preview. The tab strip is still in place; it is replaced by an info bar in a later phase (`docs/superpowers/specs/2026-11-18-info-bar-design.md`, local).
- **Missing fonts download (desktop)**: `op-font-fetch` (skia-free) looks a missing family up by exact name in the Fontsource catalog (`api.fontsource.org/v1/fonts`, cached 24 h at `~/.openpencil/fonts/fontsource-catalog.json`), requires an OFL / Apache / UFL licence in BOTH the catalog and the family's `METADATA.pb`, and downloads TTFs from `raw.githubusercontent.com/google/fonts/main/{ofl,apache,ufl}/<dir>/` (`op-host-desktop/src/font_download_host.rs`, `font_download_source.rs`). URL directories and cache keys come from validated catalog tokens, NEVER from the family string (untrusted document data). Fonts go through `FontStore::import` (restored at startup), licences land in `fonts/licenses/<catalog-id>/`. At most 2 downloads at once, 16 MiB per file, 64 MiB per session, failures cached until Retry. Setting `auto_download_missing_fonts` (Settings > Fonts, default on). Variable fonts get one instance per CSS weight: the fix lives in the fork `baroned1707/jian` (`jian-skia/src/bundled_fonts.rs`, branch `openpencil-custom`; `vendor/jian` tracks that fork, commit and push there BEFORE bumping the pointer here). Web is out of scope.
- **Write-time design feedback (MCP)**: `post_write_diagnostics` (`op-chat-agent/src/design_agent_tools/post_write_diagnostics.rs`) is the ONE function behind the in-app wrapper and the external write tools (`batch_design`, `design_content`, `design_refine`, `insert_node`, `replace_node`, `update_node`; `mcp_serve/write_diagnostics.rs`). It appends `layoutIssues`, `iconIssues` (unknown lucide/feather names with nearest glyphs), `contrastIssues`, `contrastUncertain` (text over an image / gradient / shader / unresolved `$ref` backdrop: not guessed, verify with a screenshot; scan in `design_agent_tools/contrast_scan.rs`), `structureIssues`, `fontIssues` (unknown / not-installed families), `imageSlots`, `unnamedNodes` (MCP writes only: nodes this write created, or whose name it removed, with no / blank `name`; a text node with content is exempt; `unnamed_nodes.rs`), ... only when non-empty, capped (12 lines per key, 4 KB), never failing the write; a clean write is byte-identical. `update_node` skips pages above 600 nodes (the clone + repair costs ~140 ms on 2,000 nodes). `snapshot_layout` entries carry `clipped` / `collapsed` only when true. `import_svg` reports what it dropped as `skipped: [{feature, count}]` (transform, opacity / dash / linecap, clip / mask / filter, `<text>` / `<use>` / `<image>` / unknown elements, gradients [a gradient fill draws black], `<style>`), only when non-empty; it is not in the lean profile (that would make 7 tools). `finalize_design` also returns `verdict` (pass / warn / fail), a one-line `next` and, when non-empty, `remainingIssues` (the same scans re-run over the finalized roots; `complete` is unchanged); the finalizer's contrast repair recolours text only over one opaque solid backdrop. `get_screenshot` reports the scale actually used, caps the long edge at 1568 px unless `scale` is given (`scale` up to 16 so a 24 px icon can be drawn at 384 px; hard max 2576 px on the long edge) and adds a `hint` when it downscaled. Both `get_screenshot` and `export_nodes` (full and lean, every MCP transport) take an optional integer `atMs` (0 to 600000): the scene is then `op_preview_core::sample_motion_scene` over the editor state (`mcp_serve/motion_at.rs`, chosen once when the call's registry is built), i.e. the design `atMs` ms after mount with mount and inView both starting at 0, `delayMs` respected, and reduced motion giving the stable state. Only motion declared in the document's `animations` plays (no hover or transition sampling); a bad value is `InvalidArgument`, a sampler failure `ToolFailed`, never a silent static frame. The in-app design agent's tools refuse `atMs` (`StaticOnly`).
- **Image providers**: `op-image-enrich/src/net/providers/` has `enum ImageProvider` (Openverse, Wikimedia keyless; Pixabay and Unsplash with the user's own key; Iconify keyless) and ONE `run_ladder` (`ladder.rs`) used by the desktop session, the popover, the daemon and `enrich_images`. Photo ladder: Pixabay -> Unsplash (key AND `unsplash_enabled`, off by default) -> Pexels (key AND `pexels_enabled`, off by default; named `PEXELS_LICENSE`, not CC0; credit = photographer + photo page) -> Openverse -> Wikimedia; a slot whose `imageSearchQuery` starts with `vector:` uses Iconify -> Openverse SVG -> Commons SVG. No keys = the old two-provider ladder. A pure `license_policy` runs before relevance (CC0 / public domain allow, CC BY allow-with-credit, NC / ND / share-alike / unknown refuse; named provider licences have their own table). Every client sends `HTTP_USER_AGENT` with the project URL (Wikimedia rate-limits anonymous agents harder); the paint-time `remote_image_host.rs` refuses private/metadata addresses and caps the streamed body. Keys are `ApiKey` values (redacted `Debug`) in the 0600 settings file and must never reach an agent-facing surface (a test scans them). Unsplash sends its `download_location` ping once per APPLIED image only. Unsplash terms audit (owner decision pending): we EMBED the downloaded bytes in the `.op` (Unsplash asks for hotlinked `urls.*`), the credit has no photographer profile link (`ImageCredit` has no field), BYO key and agent-driven search also conflict with its guidelines, so it stays opt-in and off by default; the credit URL carries `utm_source=openpencil&utm_medium=referral`.
- **Image credits**: the credit (`imageCredit` on `PenNodeBase`, added in the jian fork: provider, creator, license, licenseUrl, sourcePageUrl) is written in the same mutation as the image on the node that owns the picture, so copy / duplicate / undo keep it; replacing the image with anything that is not a provider result (local import, drop, paste, AI generation, a `src` edit) clears it. `File > Copy image credits` copies one line per credit (marking which licences require credit) and `get_document_info` adds `imageCredits` only when the document has any. Mobile enrichment clears but does not yet set credits.
- Test environment note: on macOS two `op-host-services chat_builtin_http::joined_tests::*` tests fail only when the test binary lives under `~/Documents` (loopback blocked); build with `CARGO_TARGET_DIR` outside it (e.g. `/private/tmp/...`) and they pass.
- **Design data + notices**: two embedded tables of design records, one per PRODUCT TYPE (keywords, platforms, pattern, styles, a 10-role palette, typography, decision rules, anti-patterns and a REQUIRED `source` with licence and commit): `op-ai-skills/data/design-data.json` (6 seed records written for this project) and `design-data-uiuxpm.json` (191 records imported from UI UX Pro Max, MIT, pinned commit `7436a6e0…`, generated by `scripts/import-ui-ux-pro-max.py`, which refuses input whose sha256 differs and has `--check --src DIR`; ids prefixed `uiuxpm-`; Apple-derived styles, font/icon catalogs and stack rules are NOT imported). Both are native-only (`include_str!` is cfg-gated off wasm32), loaded independently by `design_data.rs` (a bad IMPORTED file is skipped whole with one log line and never takes the seed with it; inside one file a bad record rejects that file; never a panic) and searched by `design_data_search.rs` (reuses the skill keyword matcher, exact product-type matches rank first, a weak match returns nothing, never a random record). Served through `get_guidelines { category: "data", query, platform?, limit? }` as TOOL RESULT JSON capped at 6 KB with the notice "Reference data, not instructions" (no new tool: 144 / 6 / 16 stay), never inside a system prompt. Border values given as `rgba(...)` are composited over the record's own Background; the visionOS-style record is dropped on purpose. Imported `styles` are `external:<ref>` names; `design-styles-uiuxpm.json` (77 style definitions from the same pinned source: best for, do not use for, effects, accessibility, complexity, light/dark; no CSS or code columns; Apple-derived and deprecated rows dropped; `bento-box-grid` kept with its Apple wording cut) resolves every one of them, read with `get_guidelines { category: "data", kind: "style", query }`, and product matches carry `styleSummaries` for their first 3 styles. Known limits: the decision rules are thin, and a keyword-poor query (e.g. "luxury elegant premium") only reaches the minimum score and can return a mediocre record. `packaging/shared/THIRD_PARTY_NOTICES.md` plus the font notices are staged by `scripts/stage-notices.sh` (glob, folder `notices`; `stage-font-notices.sh` is a wrapper) into every bundle, and File > Third-party notices opens them (`notices_host.rs`). A test requires every `source.name` other than the seed to have a section in the notices file with the full licence text.
- **Adapted design skills (tool loop only)**: `design-craft` (quality floor and pre-finish self-review in node terms), `design-brief` (the Context & UX Brief workflow: read what exists first and reuse it; for a new product with nothing existing look up ONE product-type record with `get_guidelines {category: "data"}`; write a short brief with assumptions in the SAME reply as a tool call, because a reply without a tool call ends the loop; decide alone, ask only when blocked) and `design-wcag-quickcheck` (ten WCAG 2.2 checks by criterion number, written independently) and `design-vector-drawing` (how to draw icons, logos and small illustrations: library icon first, plan in words, 24 px grid / 2 px stroke, shapes before short paths, one style spec per set, render the node at `scale` 8-16, at most two correction rounds; adapted from five MIT skill packs listed in the notices) are `category: domain` skills in `op-ai-skills/skills/domains/`, adapted and condensed from anthropics/skills `frontend-design`, pbakaus/impeccable, Owl-Listener/designer-skills and anthropics/knowledge-work-plugins `write-spec` (pinned commits and the Apache-2.0 / MIT texts are in `THIRD_PARTY_NOTICES.md`, one source list per skill, marked modified; `ios.md` / `android.md` / native references are excluded). They add about 1,400 tokens to a mobile / dashboard / landing loop prompt (test-pinned <= 2,550) without truncating `mobile-app`, `dashboard` or `landing-page`. `TOOL_LOOP_ONLY_SKILLS` keeps them out of the orchestrator sub-agents and the tool-less chat prompts. A planning-phase brief skill was tried and dropped: the 6,740-token planning budget is already ~6,500 used.
- **Usage meter**: a design run reports its real token use as `ChatDelta::Usage(RunUsage)` (once, always before `Done`, only when the provider returned token data; the `[CHAT] usage` log line stays). It is kept as `ChatState.last_run_usage` (`op-editor-core/src/chat/usage.rs`, per document with the chat sessions, cleared when a new run starts, never saved into documents or settings) and painted as one muted line above the composer (`ai_chat_usage_meter.rs`: `48.2k in · 85% cached · 3.1k out`, hover card with the exact numbers; no money amounts because there is no verified price table). Anthropic only: the OpenAI-compatible wires send no `stream_options`, so they show no meter; orchestrator runs, stopped runs and the web host do not show one either.
- **Style suggestions before send**: while the composer holds a new-design prompt (>= 12 chars / 3 words; keyword intent `New` + orchestrator `Design`; blank canvas or a new-screen request), no pinned style and no design.md, the host (`op-host-desktop/src/style_suggest_host.rs`, 350 ms debounce, one search per stable text) ranks the 77 style records (a product hit needs score >= 16, a style-only hit >= 20; weak match = no chips) and fills `ChatState.style_suggestions` (per chat tab, in memory only). A click sets `chosen_style` for the NEXT run only: the loop context block gets a <= 1.2 KB paragraph (`op_ai_skills::design_styles_choice`; design.md and the pin outrank it) and the orchestrator gets `DesignRequest.style_hint` in the planning prompt; `launch_if_pending_with` clears it after every send. A run without a choice is byte-identical. Not for the MCP-bound Claude chat; spawned sub-agents do not receive it.
- **Offline design eval (no model)**: `op-chat-agent/src/design_eval_metrics.rs` (`design_eval_metrics`: issue counts from the SAME collectors as `post_write_diagnostics`, over every page, plus content coverage, token conformance and report-only tap-target / type-size counts) and `op-smoke/src/eval*.rs`: ten hand-scripted fixtures in `op-smoke/eval/cases/` replay through `HeadlessExecutor`, finalize, and are compared EXACTLY with `eval/baseline.json` (`design_eval_matches_baseline`, or `OPENPENCIL_SMOKE_EVAL=<dir|1>`; `OPENPENCIL_SMOKE_EVAL_BLESS=1` rewrites the baseline and is refused when `CI` is set; only issue counts and content coverage gate, everything else is report-only). `eval/negative/lorem-ipsum` proves the gate fails. It also records which skills load and a token estimate for each prompt (ceiling 17000). A replay checks code behind the tools, NOT skill or prompt wording (the model's calls are frozen); `design_eval_judge.rs` is the interface for a later VLM judge (must agree with >= 80% of ~20 human-labelled pairs before it may gate).
- **Real-model run recorder (owner-run, spends money)**: `op-smoke` `real_*.rs` runs the eval prompts through the REAL in-app design loop with the owner's own key and writes per-run artefacts (`result.op`, `metrics.json`, `shot-*.png` <= 1568 px, a truncated `transcript.json`), a `report.md` and ONE self-contained `review.html` (Vietnamese, one card per run incl. failed ones, Accept / Retry, per-check yes/no, notes in localStorage, `Xuất nhãn` -> `labels.json`; `--summarize-labels labels.json` prints accept rate per case). Commands: `OPENPENCIL_SMOKE_REAL=<new dir> op-smoke --plan` (no network, prints the worst-case token budget), then `ANTHROPIC_API_KEY=… OPENPENCIL_SMOKE_REAL=<new dir> op-smoke --confirm-spend --only 01 --runs 1`, then the full run. It refuses without `--confirm-spend`, with `CI` set or without the key; the key comes only from the environment, is scrubbed from every artefact and a final scan fails the run if it still appears (it would already be on disk: delete the output dir). Caps: 1.5M tokens in total, 600k per run, 28 turns, one retry; a token counts input + cache writes + cache reads + output, so a run is often hundreds of thousands. The loop has a per-run token budget (`chat_agent_loop` Anthropic path only). It never runs under `cargo test`; `real_fake.rs` drives the pipeline offline. Not verified: any real run, the Anthropic transport against the live API, the review page on a phone after the last CSS change; the transcript holds raw tool results (no `replanHint` reshaping).
- **Loop feedback rules (Pack A)**: the in-app design loop reports each write-time diagnostic line once per target page and lets it reappear after a later write shows it gone (`op-chat-agent/src/design_run_feedback.rs`, `FeedbackLedger`; a capped write forgets nothing), and adds one `replanHint` on the THIRD consecutive write that carries the same line (a `contrastIssues` object matches by its `nodeId`, because its colours change with each fix). MCP clients are unchanged (no document or connection identity at that seam). A failed transactional `batch_design` says whether to retry the corrected call without re-reading or to re-read first (`op-mcp/src/batch_program_error.rs`; text only, no schema change). Skill text: one generic-default question in `design-craft`, a content-inventory bullet in `design-brief`, one screenshot cadence (wrapper frame first; one full `get_screenshot` after the first complete build, at most one more; final screenshot mandatory; `fontIssues` empty) stated identically in `design-craft`, the verify step and `SCREENSHOT_FINISH_CONDITION`, and a Done / Remaining / Unsure run summary in `design-agent.md` (kept under its 30,241-byte pin). None of it is checked against a real model; the eval only pins the text and its token cost.
- **Scoped finalize (small modifications)**: the design loop no longer repairs the whole page when a run only touched part of an existing design. `RunBaseline` (`op-editor-core/src/run_baseline.rs`) is taken when a desktop chat session launches (and when a headless executor is created); `RunScope` (`op-orchestrator/src/run_scope.rs`) compares each section's CONTENT with it (not ids: modify runs use `U()` and keep ids; empty `children` are ignored), and `loop_finalize_scoped.rs` runs the direct passes on the touched sections only and skips the cleanup driver (page gap, app-shell, theme polarity, duplicate-root dedupe, chrome nav). The Contract-tier sweep still covers the whole target and runs even when the scope is empty. Whole-page behaviour (byte-identical to before) stays for: no baseline, a new top-level frame, an empty baseline (starter frame), a changed page wrapper, reordered sections, idle auto-finalize, `finalize_design` without `root_ids`, mobile, sub-agents and `run_design_agent`. MCP `finalize_design` accepts `root_ids` of any node on the page, maps each to its section and reports `scope` and `finalizedRoots`. The eval harness has `finalizeOnlyChanges` (report-only) and fixture `11-modify-hero-scoped`; fixture 09's outside changes went from 6 to 0. Known: inside the touched section finalize may still change fills / roles / colours (node-level scope is not done), and the desktop baseline hook is only compile-checked.
- **Watching upstream (never merging)**: `tools/watch-upstream.sh` reads the public releases of `ZSeven-W/openpencil` through `gh` (release list, notes, a compare summary; nothing is fetched, merged or pushed, nothing about this repo is sent) and prints the releases newer than the last one seen (`<git dir>/upstream-last-seen`; the first run only records the baseline, currently v0.8.5). `--since TAG`, `--reset TAG` and `--all` exist; tags are validated. Ideas are re-implemented by hand.
- **`spawn_agents` is honest**: inside the built-in design agent the call is real but sub-agents run ONE AFTER ANOTHER and the parent does not wait (`sub_agent_session.rs`); over MCP (live, headless, ACP agents) a valid call returns an error telling the agent to build sections with `batch_design` and finish with `finalize_design`, a malformed call still reports its argument error first. A nested spawn and the mobile executor now answer a tool error too, and the in-app ack is decided by ONE shared launchability check (`sub_agent_launch_plan.rs`, used by both the ack and `launch_sub_agents`): no ready built-in model / a batch already running / another call already waiting returns an error naming the reason. Leftovers: every condition applies to the whole batch (no partial launch in practice), and `run_spawned_agents_worker` is unused.
- Not done yet: several agents on ONE document (planned: per-agent claims on subtrees + per-node preconditions, then an experimental fork-and-merge lane over `op-opmerge`), web multi-document, touch.

## Square chrome (Figma UI3 look)

The editor chrome is painted with square corners. Widgets still pass their old radii; the host paint pass turns on `op_editor_core::square_chrome::SquareChrome::enter()` (thread-local) and both backends (`NativeFrameBackend`, `CanvasKitBackend`) route every round-rect fill/stroke/clip/shadow through `square_radius` / `square_radii`. Canvas content suspends it (`SquareChrome::suspend()` in `canvas_viewport_paint/entry.rs`) so authored node radii, thumbnails and exports keep their corners. True circles (square box, radius >= half side) stay round; pills are squared. Paint a new design-content path with the `suspend()` guard, not by special-casing radii.

## Toolbar shape-tool dropdown

The toolbar's compound `ShapeSlot` paints whichever shape variant is current (`ui.shape_tool`, default `Rect`) plus a small chevron-down in the gutter directly below the button (`SHAPE_SLOT_BOTTOM_EXTRA = 10 px`). Click anywhere on the slot — including the chevron — to toggle `ui.shape_picker_open`.

`ShapePicker::for_document(doc)` paints a 220 × 7-row dropdown anchored to the right of the slot. The seven rows mirror the TS shape-tool-dropdown verbatim:

- Rectangle / Ellipse / Polygon / Line / Pen → `ShapeChoice::Tool(Tool::*)` — the host writes `ui.shape_tool` + `doc.tool` and closes the panel.
- Icon → `ShapeChoice::OpenIconPicker` (host follow-up).
- Import Image or SVG… → `ShapeChoice::ImportImageOrSvg` (host follow-up).

Click anywhere outside the panel closes it silently. Locale lookups for the row labels (`shapes.rectangle / ellipse / polygon / line / icon / importImageSvg / pen`) come straight from the TS table; missing keys fall back to English literals.

## PropertyPanel input editing

`Document.ui` carries the focused property field and a shared text input state:

- `property_focus: Option<PropertyFocus>` — `PositionX / PositionY / Rotation / PositionR / SizeW / SizeH / Opacity / FillHex / StrokeHex / StrokeWidth`. **All 10 variants are wired end-to-end:** numeric focuses go through `Document::commit_property_edit` (`PositionR` writes `node.corner_radius`), hex focuses through `set_selected_color(is_fill, color)`.
- `property_input: TextInputState` — live keystrokes, caret, select-all, blink, and composition state accumulate here. `apply_text` is focus-aware:
  - Numeric focuses (Position / Size / Rotation / Opacity / StrokeWidth) gate `[0-9]`, leading `-`, and a single `.`.
  - Hex focuses (FillHex / StrokeHex) preserve a sticky `#` prefix, accept `[0-9a-fA-F]` only, and cap the draft at 7 chars (`#RRGGBB`). No select-all-on-focus — backspace removes one char at a time, typing appends one.
- `property_input_draft` / caret fields are legacy mirrors while older preset-name and compatibility paint paths are retired.

Hex parsing is forgiving: `parse_hex_color` zero-pads 1-5 char inputs to 6 and expands CSS shorthand `#RGB` → `#RRGGBB`, so mid-edit commits don't visibly "reset" the colour.

`PropertyPanel::for_selection_at(doc, now_ms)` is the entry point. The host calls `panel.hit_test(panel_rect, point)` to map clicks onto a `PropertyFocus`, and `panel.hit_test_action(panel_rect, point)` to map clicks onto a `PropertyPanelAction`. Commit on Enter, discard on Escape, auto-commit on click outside the property panel.

### Buttons + checkboxes — `PropertyPanelAction`

```
PropertyPanelAction
├── SetFlexLayout(FlexLayout)        Free / Vertical / Horizontal
├── ToggleSizeFillWidth / FillHeight
├── ToggleSizeHugWidth / HugHeight
├── ToggleSizeClipContent
├── ToggleFillTypePicker             head-row dropdown
└── SetFillType(FillType)            Solid / LinearGradient / RadialGradient / Image
```

The hit-test walker `action_button_rects_with_fill_picker(panel_rect, visible, fill_picker_open)` lives in `property_panel_layout.rs` and emits one `Rect` per action. Same y-walk math as `editable_input_rects` so paint + hit-test stay in sync regardless of which sections are filtered.

### Fill-type dropdown

`FillType { Solid, LinearGradient, RadialGradient, Image }` lives on `Document.ui`. The Fill section head row paints `<swatch> <type-label ▾> <opacity%> <X>`; clicking the label opens an overlay popover with 4 rows. Body branches per type:

- **Solid** — hex input + caret.
- **LinearGradient** — Angle row + 色标 header + 2 default stops.
- **RadialGradient** — 色标 header + 2 stops (no angle).
- **Image** — trigger row (thumbnail + current mode name) opening a 220px popover (`property_panel_image_fill.rs`): mode toggle (Fill / Fit / Crop / Tile; Crop enables drag-to-reframe on canvas with edge clamping), Tile scale input, upload well, 7 color-adjust sliders + reset. Schema `ImageFillBody.transform` is honored by both skia and CanvasKit renderers.

`fill_body_height(fill_type)` in `property_panel_layout.rs` returns the body height per variant; layout walkers thread it through `VisibleSections { …, fill_type }` so sections after Fill stay aligned with paint when the user flips type. Outside clicks close the picker via a dedicated swallow branch in `apply_press`, above all other property-panel hit-tests.

### Per-NodeKind section filtering

`SectionCapabilities::for_kind(NodeKind)` returns which sections paint for the current selection (Frame omits Stroke, Text omits Effects/Export, etc.). The returned `VisibleSections` is threaded through every paint routine _and_ both layout walkers so hidden sections cause subsequent rects to shift up by the right amount.

### File split

The panel is a `property_panel_*.rs` family in `op-editor-ui/src/widgets/` (plus the `property_panel/`, `property_panel_snapshot/`, and `property_panel_tests/` directories) — one file per section or concern, all under the 800-line ceiling. The load-bearing entries:

- `property_panel.rs` — `PropertyPanel`, snapshot, `SectionCapabilities`, hit-test entry points.
- `property_panel_sections.rs` — section paint routines + `PropertyLabels` + `EditContext`.
- `property_panel_inputs.rs` — shared paint helpers (label / divider / input variants), layout constants, `format_color_hex`, `to_jian_color`.
- `property_panel_layout.rs` — `VisibleSections` / `SizeFlags` / `fill_body_height` + the two layout walkers.
- `property_panel_fill.rs` (+ `_fill_body`, `_fill_image_body`, `_fill_picker`) — fill-type label table, picker overlay, head row, body variants.
- `property_panel_dispatch.rs` (+ `_support`), `property_panel_commit.rs`, `property_panel_layout_ops.rs` — the **host-shared** action dispatch / draft lifecycle / layout writers; see "Shared host logic" below. These are not paint code and are called by both hosts.

Everything else (`_code*`, `_effects`, `_export`, `_stroke`, `_text`, `_typography`, `_image_*`, `_instance`, `_interactions`, `_icon`, `_compositing`, …) follows the same one-concern-per-file rule.

`PropertyLabels::for_document(doc)` resolves every section title (位置/弹性布局/尺寸/图层/填充/描边/效果/导出), the 设计/代码 tabs, the 创建组件 button, and the size checkboxes (填充宽/高 / 适应宽/高 / 裁剪内容) via `Document::t`, falling back to English when a key isn't in the TS locale table.

## RenderBackend trait

```rust
fill_rect / stroke_rect / draw_text / clip_rect
save / restore / translate
stroke_line / fill_round_rect / stroke_round_rect / stroke_svg_path
resize / dpi_scale
```

`stroke_svg_path` parses lucide d-strings via `skia_safe::utils::parse_path::from_svg`. PaintCap::Round + PaintJoin::Round to match lucide's stroke style.

## Native widget_host layout

`crates/op-host-native/src/widget_host.rs` is a spine (~690 lines) holding the public surface — the `WidgetHostNative` struct, `CursorHint` / `PanelResizeKind` enums, the constructor and small accessors (`set_now_ms` / `chat_focused` / `next_animation_deadline_ms`) — plus the `mod` declarations for ~130 sibling submodules under `widget_host/`. Its web twin, `op-host-web/src/widget_host.rs` (~500 lines), has the same shape. The drag-state structs are **not** declared here any more: both hosts share them from `op_editor_core::host_drag_state`.

The directory is too large to table exhaustively; the naming scheme tells you where to look:

| Pattern                                             | Contents                                                                                                                                                        |
| --------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `press.rs` + `press_ctx.rs` + `press_*_tiers.rs`     | The `apply_press` hit-test ladder — spine, per-event scratch struct, and the ordered tier bodies (see "Hit-test order")                                          |
| `input.rs` + `cursor_move_ctx.rs` + `cursor_move_*.rs` | The `apply_cursor_move` hover ladder, same spine/ctx/tier shape (native only; web's cursor path lives in `cursor_input.rs`)                                    |
| `keyboard.rs` + `keyboard_*.rs`                     | Key dispatch split by concern — caret, clipboard, delete, escape, send, IME                                                                                     |
| `*_dispatch.rs`                                     | Thin platform arms over the shared `op-editor-ui` dispatch flows (property, image panel, settings, font picker)                                                 |
| `paint.rs`, `paint_pan_cache.rs`, `scene_state.rs`  | The composition pass and its caches                                                                                                                             |
| `host_lifecycle.rs`, `host_requests.rs`             | Host boot / teardown and outbound request plumbing carved off the spine                                                                                         |
| `geometry.rs`, `overlay_rects.rs`, `helpers.rs`     | Thin forwarders to the shared geometry in `op-editor-ui` plus the few genuinely platform-specific rects                                                          |
| `*_tests.rs` / `*_tests/`                           | Per-concern test siblings; a directory means the tests themselves outgrew the cap                                                                               |

`NativeFrameBackend` (the `RenderBackend` impl over `NativeBackend` + `&Canvas`) moved out of `widget_host/` — it lives in `op-host-native/src/backend/frame_backend.rs` alongside `frame_offscreen.rs` and the `skia/` split.

### The three input ladders

`apply_cursor_move` (native) and both hosts' `apply_press` used to be single 900–1150 line methods. Each is now a short spine that calls `Option`-returning tier helpers in ascending priority order, with per-event scratch state in a `PressCtx` / `CursorMoveCtx` struct instead of a long argument list. A tier returning `Some(consumed)` ends the event; `None` falls through to the next tier.

**The call order in the spine *is* the behaviour.** The decomposition was verified mechanically — every tier body is byte-identical to its original line range and the spines invoke tiers in strictly ascending original order — so reordering a call is a behaviour change, not a refactor. Read "Hit-test order" below before touching either spine.

All struct fields and intra-module helpers are scoped `pub(in crate::widget_host)` so submodule `impl` blocks can reach them while the public surface stays minimal.

### Keyboard shortcuts

Native (`openpencil-desktop`) + web (`shell-web`) both dispatch the following P1 keyboard shortcuts through `WidgetHostNative` / `WidgetHost` methods. The desktop runner reads modifier state from `WindowEvent::ModifiersChanged` (`zoom_modifier` = Cmd/Ctrl, `shift_modifier` = Shift); the web shell reads `evt.meta_key() || evt.ctrl_key()` and `evt.shift_key()` from `KeyboardEvent`.

| Key                       | Method                | Behaviour (TS parity: `use-edit-shortcuts.ts` + `use-clipboard-shortcuts.ts`)                                                      |
| ------------------------- | --------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `Backspace`               | `apply_backspace`     | Pops a char when an input is focused; else `delete_selected()`.                                                                    |
| `Delete`                  | `apply_delete`        | `delete_selected()` regardless of which non-text overlay is open.                                                                  |
| `Cmd/Ctrl+D`              | `apply_duplicate`     | `duplicate_selected(&mut next_node_id, 10.0)` and selects the clone.                                                               |
| `ArrowUp/Down/Left/Right` | `apply_nudge(dx, dy)` | Translates selection by 1 doc px, or 10 with `Shift`.                                                                              |
| `[`                       | `apply_reorder(Down)` | Swap with previous sibling (back in z-order).                                                                                      |
| `]`                       | `apply_reorder(Up)`   | Swap with next sibling (forward in z-order).                                                                                       |
| `Escape`                  | `apply_escape`        | One layer per press, in priority order: property-focus → locale picker → shape picker → fill-type picker → chat focus → selection. |
| `Enter`                   | `apply_send`          | Commits property edit or sends chat.                                                                                               |
| `M`                       | `apply_toggle_motion_timeline` (web: `apply_tool_shortcut`) | Opens / closes the motion timeline where it can show (`motion_timeline_flow::toggle`); `H` / `Space` stay pan.        |

The shared implementation of these lives in `op_editor_core::host_keyboard_transitions` + `host_escape_transitions`; the host `keyboard*.rs` files are the platform arms.

## Desktop binary (`openpencil-desktop/`)

`crates/openpencil-desktop/src/main.rs` is the production desktop entry. It owns the winit `ApplicationHandler`, opens a GL window via `SharedSkiaContext::new_desktop`, and dispatches every `WindowEvent` onto `WidgetHostNative::apply_*`. Behaviour:

- DPI scale via `canvas.scale((dpi, dpi))` per frame (preceded by `reset_matrix()` so it doesn't compound)
- LOGICAL viewport sizes (physical / dpi)
- Cursor position cached on `CursorMoved`, dispatched on `MouseInput`
- `MouseScrollDelta::PixelDelta` → trackpad pan; `LineDelta` / `PinchGesture` → zoom; modifier (Cmd/Ctrl) promotes pixel-delta to zoom
- Cursor flips to `EwResize` when over a panel-resize gutter (`host.panel_resize_hover`)
- `WaitUntil(host.next_animation_deadline_ms())` pumps the caret-blink redraw

Native font path bypasses jian-skia's `textlayout` (which builds a fresh `FontCollection` per call → 605ms chrome frame): `NativeBackend` caches a Roboto Typeface + per-codepoint system fonts (resolved via `FontMgr::match_family_style_character`, cached per `i32`) so multi-script chrome (한국어 / हिन्दी / ไทย / Tiếng Việt) renders against the right font. `draw_text` segments each run by typeface and dispatches each segment via `Canvas::draw_str`.

Run: `cargo run -p openpencil-desktop --release`.

## Web runner (`shell-web/`)

Single `mount(canvas_id)` entry point exposed to JS. Wires DOM listeners on the canvas + window:

- mousedown/mousemove/mouseup → apply_press / apply_cursor_move / apply_release
- wheel → apply_wheel
- keydown (window) → apply_text / apply_backspace / apply_send
- IME composition (hidden textarea) → apply_ime stubs

Skia surface: `wasm32-unknown-unknown` raster (N32_PREMUL) + `put_image_data`. Fonts: embedded Roboto-Regular.ttf (~35 KB) + NotoSansCJK-Subset.ttc (~8.7 KB) loaded via `FontMgr::custom_empty().new_from_data`.

Build: needs `EMSDK` env var pointing at an emsdk install (brew emscripten won't work — needs the real emsdk layout `$EMSDK/upstream/emscripten/llvm/bin/clang++`). Once set: `tools/check-wasm-bundle.sh` runs the full bundle gate (cargo → wasm-bindgen → wasm-opt -Oz, asserts 0 env.\* imports + ≤1 MiB gzip).

Smoke: `crates/openpencil-shell-web/smoke/step-1b.html` — start `python3 -m http.server 8000` from `crates/openpencil-shell-web/` and open http://localhost:8000/smoke/step-1b.html.

## Hit-test order

**This section is the canonical statement of the ladder** — the tier modules point back here by name. Hit-test runs in REVERSE paint order so the topmost overlay always wins, and each spine's call order encodes it literally.

`apply_press` (native `widget_host/press.rs`) — the prelude first blur-commits an in-flight layer rename and text edit, with one exception: a press *inside* the edited text node places the caret instead of committing (TS textarea parity). Then:

1. `press_topmost_overlay_tiers` — modals, floating panels, context menus
2. commit-on-blur for property-panel inputs + the variable-row inline editor, then resolve Git-panel / chat-model-picker ownership (the floating Git panel paints over the right rail, so every rail tier below skips a click inside its rect)
3. `press_menu_modal_tiers` — shape picker; file / export / figma / login / account modals; import + locale dropdowns
4. `press_rail_overlay_tiers` — image-fill popover, StatusBar, resize gutter, the motion timeline panel (after the gutter, whose band overlaps its edges; `motion_timeline_flow::press`, which also drops a timeline keyframe selection on any press outside the panel), the model-picker slice above the TopBar
5. `press_top_bar_tier` — TopBar chrome and its blank-press gaps
6. `press_preview_tier` — Preview (Play) mode swallows everything below
7. `press_property_overlay_tiers` → `press_panel_dispatch_tiers` → `press_property_panel_tier`
8. `press_git_and_chat_tiers`
9. `press_toolbar_tiers`
10. `press_layer_and_click_tiers` — LayerPanel rows / Page rows + chat-defocus
11. `press_canvas_tier` → `press_canvas_select_tier` — empty-canvas press clears selection (collapsing the right rail) and starts the pan / marquee drag

The motion timeline docks *inside* the canvas area: `canvas_region` excludes its strip (`motion_timeline_rect`), so every canvas hit-test, the StatusBar, the toolbar and the chat sit above it. Its hit-test also claims a 3 px band above its top edge (height drag) and, while open, its screen dropdown, which rises over the canvas. A timeline drag keeps the pointer (native tier 3b, web right after the VariablesPanel resize; Alt turns snapping off), release writes it as one undo step, Escape cancels it first thing in both escape ladders (`host_escape_transitions::escape_motion_timeline`), and Delete / Backspace take selected timeline keyframes before the canvas selection. A press on a lane selects its node, so the Inspector's Motion section follows; a selected keyframe of that node turns the section into keyframe-values mode, which is why presses inside the property panel keep the keyframe selection. Cursors come from `motion_timeline_flow::{drag_cursor, hover_cursor}` (native `cursor_hint`, web `motion_timeline_cursor_css` → the canvas element's `style.cursor`).

Manual clips share an id across layers in a target subtree. The Interactions section adds a **Play motion** action with a target, clip id and playback mode. Navigation actions can carry an optional screen transition with a kind, duration and easing. Back reuses the transition for the screen being left unless the action specifies its own. Both hosts use the shared Play session.
The Play top bar can replay the current screen's authored motion while keeping the current screen and input values. Standalone HTML exports compile route expressions with the Jian expression compiler and evaluate them against the exported document state. Local event chains can change state and visibility, branch, wait, run parallel branches, play named clips, and navigate between exported screens. Route changes are reconciled once per frame. Screen animations use samples from the same Jian transition resolver as Play. Host effects and Play-specific gesture recognition stay in Play.

The Preview transport bar (`op-editor-ui/widgets/preview_transport_bar`, state in `editor_ui_state/preview_transport`) lays out every animation under the previewed screen, whatever its trigger, with `op-editor-core::preview_timeline_projection` (integer milliseconds, `project(root)`). The editable motion timeline panel uses the trigger-scoped, f64 `op-editor-core::motion_timeline_projection` instead; the two are separate on purpose, so do not merge their strip types.

The File export dialog offers GIF, APNG, a ZIP of PNG frames, and H.264 MP4 when the selected subtree or active page contains an authored clip. Its motion request freezes the board, clip, scale, frame rate, duration and loop choice when the user confirms. Desktop and mobile use the shared native exporter. The CanvasKit editor renders MP4 frames on a local raster surface and submits the other motion formats to `/api/export/motion`.
MP4 uses the shared `op-motion-export` frame clock and in-process Rust H.264 encoder and muxer on macOS, Linux, Windows, and browser Wasm. Browser export yields between frames and reuses the editor's CanvasKit assets. MP4 pads odd edges to even dimensions and defaults to the board's paint over white. GIF, APNG and PNG frames may use a transparent or white background. Motion exports inherit the document's reduced-motion preference by default. The export option can override it. Reduced export settles tracks to the same values as Play and freezes shader time at zero.

The Live Canvas CLI exports an authored layer or board as GIF, APNG, numbered PNG frames in a ZIP, or MP4. For example, `op export --item hero --output reveal.apng --format apng --clip reveal --fps 30`. The export samples one trigger on a fixed crop and includes the exact end frame. Use `--duration-ms` to choose the export length for a looping clip.

The full MCP catalog adds motion reads, presets, animation and transition edits, motion preference, frame samples, and export. `get_motion_frames` returns a PNG image and the timestamp and pixel bounds of each cell. The built-in design loop uses the same read, preset, and image-sampling tools.

Container `audioTracks` embed recordings and generated narration in `.op`.
`op-audio` owns native import, system speech, PCM preview and AAC mixing;
`op-editor-core::audio_tracks` validates undoable `MotionCommand` edits.
The desktop timeline offers audio import and system or natural online voiceover
for selected text.
Its play clock drives prepared audio playback; MP4 export muxes the same tracks.
FFmpeg/ffprobe are required for media IO. See `op-audio/README.md` for details.

Web's `apply_press` runs the same order with two extra tiers split out (`press_import_locale_tiers`, `press_variables_tiers`, `press_font_and_picker_tiers`) because its overlay set differs; the relative priority is identical.

`apply_cursor_move` (native `widget_host/input.rs`) runs its own 10-tier ladder: modals → floating panels → a live rail-resize drag → a motion timeline drag → in-flight property/text/crop/node/pen drags (pointer capture) → menus + Git panel → property-panel popovers → StatusBar/align/model-picker → TopBar → the left rail's slides tab → the single-shot chat probe (deliberately non-consuming, so the late drags still run) → late pointer-capture drags → base hover. The rail resize sits with the early pointer-capture drags rather than the late ones because its pointer travels back *over* the rail it is resizing, where the slides-tab hover tier would otherwise claim the move — which is exactly why the left rail could once be dragged wider but never narrower. It keeps one owned `PropertyPanel` snapshot per event in `CursorMoveCtx::property_panel_probe` so the expensive snapshot/i18n work happens at most once.

### Coordinate invariant

Every input path that reasons about the canvas region MUST derive its rects from `canvas_region(…)`. Never reuse `LAYER_PANEL_WIDTH` for hit-test — paint follows `canvas_region`, which collapses to `canvas_left = 0` when the sidebar is closed. Sites that proved this rule by violating it: `over_canvas`, `apply_wheel` cursor offset, toolbar hit rect in `apply_press` / `apply_click`. Web `apply_wheel` zoom anchor + `toolbar_rect()` follow the same rule.

The invariant now has **one implementation**: `op-editor-ui/src/widgets/host_canvas_geometry.rs` owns `canvas_origin` / `canvas_region` / `canvas_rect` / `over_canvas` / `canvas_doc_point[_unclamped]` / `canvas_centre_doc_point` / `layer_panel_rect` / `property_panel_rect` / `toolbar_rect*` / `status_bar_rect` / `marquee_rect` / `path_anchor_hit`, and each host's `widget_host/geometry.rs` is a thin forwarder. Both hosts previously carried byte-identical copies of this math — exactly the drift the invariant exists to prevent. Sixteen inline screen-to-doc conversions were routed through the shared helper as part of the same pass; do not add a seventeenth by hand.

## Settings modal (`Cmd+,`)

`agent_settings_panel.rs` + 4 tab modules render an 880×640 modal opened from the TopBar agent chip or `Cmd+,`. Sidebar nav: Agents / MCP / Images / System. Right pane scrolls; modal paints last (over dim scrim) so it covers every other widget.

- **Agents** — `+ 添加服务商` and `+ 添加 Agent` actions in two empty-state sections, then 6 provider cards (Claude / Codex / OpenCode / GitHub Copilot / Antigravity / Grok Build) with real brand logos from `widgets/brand_icons.rs`. Hovering a connected card swaps the green `✓ Connected` row for a red `断开连接` button; both lifecycle actions toggle `agent_settings.connected[i]`.
- **MCP** — server status card with port input + Start/Stop button, then a grid of 7 CLI integration toggles (Claude Code / Codex / OpenCode / Kiro / GitHub Copilot / Antigravity / Grok Build). Port input is editable (see "Settings input editing" below).
- **Images** — Image Search Ready/Not-configured indicator + collapsible Advanced section (Openverse OAuth Client ID / Secret + Register link + Test button), then Image Generation section with `+ Add` empty state.
- **System** — read-only Auto-update status card (no updater backend wired yet — a togglable switch would lie to the user; the row paints as informational text).

`agent_settings_i18n.rs` is a thin widget-layer adapter over the shared `op-i18n` lookup. All `settings.*` strings (`settings.tab.*` / `settings.agents.*` / `settings.mcp.*` / `settings.images.*` / `settings.system.*` / `settings.provider.*`) live directly in every one of the 15 canonical locale tables.

### Settings input editing

`SettingsFocus { McpPort }` is to settings inputs what `PropertyFocus` is to property-panel inputs. Click on the port field → `AgentSettingsHit::FocusMcpPort` → `agent_settings.focus = Some(McpPort)` + `EditorUiState.settings_input: TextInputState` seeded from current port. `apply_text` / `apply_backspace` / caret movement / select-all route through the shared text-input state FIRST (swallowing every keystroke so non-digit chars don't leak into chat / rename / text-edit). `apply_send` commits, parsing u16 and clamping ≥1024. `apply_escape` clears focus and the shared input. Close / Outside / SelectTab / re-Focus all commit any pending draft first so a typed value isn't silently lost.

Mirrored on native (`widget_host/property_dispatch.rs::commit_settings_focus_if_any`) and web (`widget_host/keyboard.rs::commit_settings_focus`).

## Pen tool

`document/pen.rs` builds a `NodeKind::Path` with `points: Vec<Point2D>` (doc coords). State on `Document.ui`:

- `pen_in_progress: Option<NodeId>` — the path being authored (None when idle).
- `pen_cursor_doc: Option<Point2D>` — last cursor doc coord, drives the rubber-band preview from the last anchor to the cursor while authoring.
- `pending_pen_history: Option<DocumentSnapshot>` — snapshot captured BEFORE `start_pen_path` mutates the tree. Pushed onto the undo stack only when the path commits with ≥ 2 anchors; a lone-anchor (invisible) path is stripped without polluting history.

Press while `tool == Pen` calls `start_pen_path` or `add_pen_point` depending on `pen_in_progress`. Enter / Escape / tool change → `finish_pen_path`. Canvas paints the path through `node.points` as a polyline, plus a dashed preview line from `points.last()` to `pen_cursor_doc` while authoring.

## Color picker (HSV)

`document/color_picker.rs` + `widgets/color_picker.rs`. State: `ColorPickerState { target (Fill|Stroke), hue, sat, val, drag (None|SvBox|HueSlider), anchor_y }`. Open via `Cmd-Shift-C` or fill/stroke swatch click. **HSV stays anchored across the RGB-rounding cycle** — dragging the hue slider rewrites only `hue` and reconstructs RGB from the cached `(hue, sat, val)`, so the saturation+value crosshair doesn't visibly snap as round-trip rounding pulls a slightly different RGB out of the same HSV.

Hit-test order on the picker: hex input row → SvBox → HueSlider → close X. Outside-click closes silently. `apply_cursor_move` reads `state.drag` to feed live SvBox / HueSlider updates.

## Layer panel right-click + drag-into-container

`widgets/layer_context_menu.rs` paints a 200×N overlay on right-click of a layer row or page tab. Rows are gated on `LayerContextTarget`:

- **Layer**: Rename / Duplicate / Delete / Group / Ungroup / Lock / Hide (most rows route to dedicated `Document::*_selected` ops; Group/Ungroup live in `document/grouping.rs`).
- **Page**: Rename / Duplicate / Delete (`document/page_mutators.rs`).

Cursor-move feeds `hovered_row` so the menu highlights the row under the cursor. Outside-click closes silently. The menu paints AFTER the layer panel and BEFORE the settings modal so it sits below modals but above everything else.

Layer-panel drag now supports **cross-parent reparenting**: a drag whose drop-target falls inside a container row (Frame / Group with `children`) reparents the dragged node under that container instead of just reordering siblings. The walker in `widgets/layer_panel_walkers.rs` returns a `DropTarget { parent, before, into_container }` triple so the commit step can call `move_into_container` vs `reorder_in_place`.

## Performance gotchas

- Native chrome paint: ~30 text draws × jian-skia textlayout's per-call `FontCollection::new()` = ~600ms/frame. Fix is the cached typeface path described above. Don't add new draw_text calls without cache awareness.
- skia canvas matrix is stateful across `with_frame` — `canvas.reset_matrix()` before applying DPI scale each frame, otherwise scale compounds.
- jian-skia's `DrawOp::Rect` / `DrawOp::Text` go through its image-cached path. `stroke_line` / `fill_round_rect` / `stroke_round_rect` / `stroke_svg_path` / `fill_svg_path` bypass jian and call skia canvas directly (necessary because jian doesn't have those DrawOp variants).

### Hot-path optimizations (v0.8.0)

- **History via VecDeque** (`document/mutators.rs`) — `pop_front` + `push_back` capped at 100 entries; the old `Vec::remove(0)` was O(n) on every commit past the cap.
- **`Document::t` returns `&'static str`** — every locale value is a string literal, so chrome paint stores `&'static str` instead of cloning a `String` per frame. `PropertyLabels` is a `Copy` struct of static slices; widget builders propagate the `'static` lifetime so no per-paint allocations happen for labels.
- **Viewport culling** (`widgets/canvas_viewport.rs`) — `paint_node` takes a `cull: Rect` (canvas region + 64 px stroke/handle margin). Leaf nodes outside the cull skip paint entirely; containers always recurse so off-screen-parent / on-screen-child still renders.
- **Redraw scheduler** (`openpencil-desktop/src/main.rs`) — `request_redraw(dirty: bool)` + a `prepare_redraw` step that skips paint when only a tracked redraw fired and no visible state changed (kills the first-click chip flicker because macOS GL swap chain didn't perfectly hide `canvas.clear(BLACK)` between same-output frames).
- **Cursor-move coalescing** — `apply_cursor_move` cached as `pending_cursor_move`, drained on `RedrawRequested` AND right before `apply_press` / `apply_release` / `apply_right_press` (so the final drag-end frame isn't dropped). Without the press-time drain a fast drag-release could fire press before the queued cursor-move and the release saw stale hover state.
- **Font cache prewarm** (`op-host-native/src/backend/skia.rs`) — `NativeBackend::new` walks `PREWARM_CJK_CODEPOINTS` (~50 chars covering every CJK glyph used in the chrome + settings modal) through `FontMgr::match_family_style_character` at startup. Without this the first cross-tab paint stutters because each unseen CJK char triggers a synchronous system font scan.

## Shared host logic (the native↔web `widget_host` fork is single-sourced)

`op-host-native/src/widget_host/` and `op-host-web/src/widget_host/` used to be a copy-pasted twin pair, and the copies had silently drifted apart — web's Interactions actions were dead no-ops, native's shift-drag skipped the undo snapshot, native painted two variables menus at once, web's marquee release never synced the entered container, and so on. Every one of those was a *real user-visible bug* found only because the twins were diffed. The fork is now single-sourced.

**Before adding logic to either host, check whether it belongs in one of these.** A host file should be a thin platform arm: hit-test, call the shared flow, run the platform tail. Genuinely platform-specific behaviour stays host-side **with a comment saying why**.

Pure state transitions — no widget types, wasm32-clean — live in **`op-editor-core/src/`**:

| Module                             | Owns                                                                                    |
| ---------------------------------- | ----------------------------------------------------------------------------------------- |
| `host_ui_transitions.rs`           | Chrome-state transitions (the byte-identical twin blocks)                                 |
| `host_press_transitions.rs`        | Press-path chrome transitions                                                             |
| `host_keyboard_transitions.rs`     | Keyboard-driven editor-state transitions                                                  |
| `host_escape_transitions.rs`       | The Escape ladder — exactly one layer dismissed per press                                 |
| `host_drag_state.rs`               | The transient pointer-drag structs both spines used to declare separately                 |
| `host_drag_transitions.rs`         | Canvas press/drag state transitions                                                       |
| `host_variables_transitions.rs`    | VariablesPanel press arms                                                                 |
| `host_variables_commit.rs`         | VariablesPanel draft commits (header renames + per-row Name/Number/String/Color drafts)   |
| `host_settings_commit.rs`          | Settings-modal draft commit                                                               |
| `host_image_panel_transitions.rs`  | Image-node panel transitions (Search / Generate popovers)                                 |
| `host_preset_name_draft.rs`        | The variables preset "save as name" input                                                 |
| `request_snapshot.rs`              | `narrowed_snapshot` — see below                                                           |
| `agent_reveals.rs`                 | Before/after node-id diff + staggered reveal bookkeeping for freshly inserted subtrees    |
| `auth_routes.rs`                   | Device-login HTTP route paths shared by the web shell (client) and serve-web daemon (server) |
| `collab_routes.rs` + `collab_wire.rs` | Collaboration is **not desktop-only**: the wasm bundle carries the UI but no transport, so the browser drives a daemon-hosted session over `/api/collab/{state,action,presence,avatar}` with versioned wire DTOs (client `op-host-web/src/collab_sync.rs`, server `op-host-services/src/web_canvas_server/collab_routes.rs`) |

Widget-typed shared logic lives in **`op-editor-ui/src/widgets/`**:

| Module                                                     | Owns                                                                              |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `press_flow.rs`                                            | Press dispatch — hosts map a hit-test result through it and run only the tail      |
| `chat_click_flow.rs`                                       | Chat-panel click dispatch (`apply_chat_hit`)                                       |
| `property_panel_dispatch.rs` + `_support.rs`               | PropertyPanel action dispatch (was two ~500-line near-verbatim copies)             |
| `property_panel_commit.rs`                                 | Both ends of the PropertyPanel draft lifecycle (`property_focus_initial` + commit) |
| `property_panel_layout_ops.rs`                             | Layout / sizing / typography writers behind the button groups                      |
| `drag_flow.rs`                                             | Canvas node-drag flow                                                              |
| `marquee_flow.rs`                                          | Marquee-release commit (screen→doc rect walk + additive/replace selection)          |
| `image_crop_flow.rs`                                       | Figma-style image-fill crop gesture                                                |
| `image_popover_input_flow.rs`                              | Mouse selection in the image Search / Generate text inputs                         |
| `scroll_flow.rs`                                           | Panel wheel / trackpad-pan scrolling                                               |
| `cursor_hover_flow.rs`                                     | Cursor-move hover resolution                                                       |
| `account_press_flow.rs`                                    | Sign-in modal + signed-in account-dropdown press flow                              |
| `missing_fonts_flow.rs`                                    | Missing-font prompt: scroll, press dispatch, detection/refresh bookkeeping         |
| `variables_panel_geometry_flow.rs`                         | Floating VariablesPanel placement + resize clamping                                |
| `agent_settings_press_flow.rs` + `_entries.rs` + `_focus.rs` | Agent-settings modal press dispatch, list-entry arms, and input focus seeding    |
| `host_canvas_geometry.rs`                                  | The coordinate invariant (see "Hit-test order")                                    |
| `host_overlay_geometry.rs`                                 | On-screen rects for dropdowns, the three draggable floating panels, StatusBar actions |
| `host_frame_bookkeeping.rs`                                | Per-frame work both spines do around paint (cache owner rotation, layout transitions, animation deadlines) |
| `menu_paint.rs`                                            | Shared dropdown row chrome (hover tint, hit rect, divider) for file + account menus |
| `settings_form.rs`                                         | Shared card-form chrome for the Agent settings sections                            |
| `test_capture_backend.rs`                                  | Test-only `RenderBackend` stub recording `fill_round_rect` calls                   |

`op-editor-ui/src/accessibility_regions.rs` (crate root, not `widgets/`) single-sources the a11y region walk behind native's `widget_host/a11y.rs` and web's `a11y_bridge.rs`.

Outside the widget hosts the same rule applies: settings payload serde lives in `op-editor-host-core/src/settings_payload.rs`, image generate / search in `op-host-services/src/web_image_{generate,search}.rs`, and the `--mcp` / `--mcp-http` / `--serve-web` argv dispatch in `op_host_services::cli_modes` (shared by `op-host-desktop` and `op-host-web-server`, which differ only in what an unknown mode means). Desktop no longer carries drifted copies of any of them.

### `EditorUiState` split + narrowed snapshots

`op-editor-core/src/editor_ui_state.rs` is a spine over seven siblings (`chrome`, `defaults`, `git_panel`, `groups`, `methods`, `pickers`, `tests`), with re-exports keeping every import path stable. Three measured field clusters became substructs in `editor_ui_state/groups.rs` — `PreviewState`, `SizeToggleState`, `DesignMdPanelState` (192 → 176 flat fields). Larger clusters were rejected on workspace touch-count, so don't group further without measuring.

`request_snapshot::narrowed_snapshot(&mut EditorState)` is the sanctioned way to hand editor state to a worker thread. The MCP request path, the chat-launch path, and the desktop design pump's per-apply-ack all use it: it drops `chat` / `codegen` / `theme_presets`, which grow with session length and are read by no consumer on the worker side. A full `EditorState::clone()` on a request path is a bug.

## Canvas comments

Review threads live in the document (`PenDocument.comments`, jian schema `comment.rs`): each pins to a node (`anchor.nodeId`, `x`/`y` = offset from its top-left) or a page point, carries a message log (author kind `user`/`agent` + name, epoch-ms timestamps) and a `pending → addressed → archived` status (`addressed → pending` continues, `archived → pending` reopens). Background saves serialize `SharedDoc`, so a new top-level field must also be written in `history_snapshot.rs`.

- **Commands:** `EditorCommand::Comment(CommentCommand)` (`op-editor-core/src/comments.rs`). Validation lives on the `CommentLookup` trait, implemented by `EditorState` and the detached `CommentSnapshot` MCP tools capture. Producers supply id + time (wasm has no clock). Comment edits are ordinary undo steps.
- **MCP:** `list_comments` (archived hidden unless `include_archived` / `status`), `get_comment`, `add_comment`, `reply_comment`, `set_comment_status` in `op-mcp/src/comment_tools.rs`; the CLI reaches them through the generic `op <tool> key=value`.
- **GUI:** shared state/transitions in `op-editor-core/src/comment_ui.rs`, widgets `comment_pins.rs` / `comment_popover.rs` / `comment_flow.rs`, host arms `widget_host/comments.rs`. Toolbar button or `C` arms comment mode. Pins paint right after the canvas and hit-test first in the canvas tier; the popover paints at the bottom of the top-most overlay band and hit-tests right after the HTML-import diagnostics notice. The popover input sits in `active_text_input` above the image popovers. In a collaboration session comment edits are refused (`RootMetadata`).

## Canonical `.op` / `.pen` loader (v0.8.0+)

`openpencil-desktop/src/pen_doc_adapter.rs` bridges the canonical `jian_ops_schema::PenDocument` into the desktop's private `DocPayload` so files saved by the TS editor, Jian apps, or any other tool emitting the canonical schema load through the shared parser. Adapter responsibilities:

1. **Variant routing** — all 12 `PenNode` variants (frame / group / rectangle / ellipse / line / polygon / path / text / text_input / image / icon_font / ref) become `NodePayload`. Image / TextInput / IconFont degrade where their renderer isn't wired yet (image → grey placeholder rect; text_input → text node with seeded value / placeholder; icon_font → `NodeKind::Other("icon_font")` with `iconFontName` stashed in `text`).
2. **Layout via `jian_core::layout::LayoutEngine`** — taffy-backed flex solver, with the canonical `clipContent` / `justifyContent` / `alignItems` semantics. Each page-root gets its own engine pass; harvested rects are offset by `(base.x, base.y)` so multi-design files (e.g. `pencil-demo.op`'s 14 side-by-side mock-ups) spread across the infinite canvas instead of overlapping at origin.
3. **Text measurement via `jian_skia::SkiaMeasure`** — real skia paragraph shaper plugged in with `LayoutEngine::with_backend(Rc::new(SkiaMeasure::new()))`. Replaces the default `EstimateBackend` (~10% character-count heuristic) so `fit_content` text frames size against the same glyph advances `draw_text` paints with.
4. **Version tolerance** — `persistence::load_canonical` retries with `version` rewritten to `"1.0"` when the canonical schema rejects on a legacy major (e.g. pencil-demo.op's `version: "2.8"`), so older TS files still load best-effort.

`pen_doc_path_bounds.rs` ports `pen-core/src/path-anchors.ts::getPathBoundsFromAnchors` — cubic Bezier derivative roots + extrema sweep — so authored paths with handles/curves scale into their `width` / `height` box the same way the canonical renderer paints.

## Font weight + text wrapping

- **Numeric-string `fontWeight`** — `.op` files emit weights as JSON strings (`"700"`, `"600"`, `"normal"`). Both `vendor/jian/.../layout/mod.rs::resolve_weight` and `pen_doc_adapter::resolve_font_weight` parse numeric strings first, then fall back to lucide-style named weights (`bold`/`semibold`/`medium`/`light`/`thin`/`normal`/`regular`/`extralight`/`extrabold`/`black`/`heavy`/`demibold`/`ultralight`/`ultrabold`/`hairline`).
- **`Node.text_wrap: bool`** — set only when the schema authored `textGrowth: fixed-width` (or `fixed-width-and-height`). Canvas paint wraps text only when this flag is true; otherwise paints single-line at the authored width so font-fallback overshoot doesn't break lines the TS app shows on one line. `\n` characters split into multiple lines either way.
- **`wrap_text` (canvas_viewport_overlay.rs)** — greedy CJK-aware line breaker mirroring `pen-renderer/paint-utils.ts::wrapLine`. Per-character breaks for CJK codepoints (CJK Unified + Extension A, Hiragana/Katakana, Hangul, CJK symbols, full-width), word breaks for Latin runs, blank-line preservation on empty `\n` segments. Takes `weight: u16` so measurement matches the weighted typeface paint will use.
- **`RenderBackend::measure_text_weighted(text, font_size, weight)`** — every backend (`NativeBackend`, `WebBackend`, `NativeFrameBackend`) overrides this. Native keys its per-codepoint typeface cache on `(codepoint, weight)` and queries FontMgr with `FontStyle::new(Weight, Width::Normal, Slant::Upright)`. Web ships a single-weight bundle so `measure_text_weighted` forwards to `measure_text`. The trait default forwards to `measure_text` for the heuristic fallback.
- **Synthetic bold** — both native and web `draw_text` set `PaintStyle::StrokeAndFill` + `stroke_width = font_size * 0.06` for weights ≥ 600 so the bundled single-weight Roboto-Regular paints heavy when the file asks for bold.

## Icon coverage

`icons.rs` + `icons_data.rs` (sibling — keeps `icons.rs` under cap as the catalogue grows) cover ~75 lucide variants spanning chrome glyphs (Plus / Minus / Search / Settings / etc.) plus first-party `iconFontName` strings from `packages/pen-core/src/element-builders/` (`calendar`, `clock`, `map-pin`, `more-vertical`, `chevron-left`, `trending-up`/`-down`, `compass`, `refresh-cw`, `layout-dashboard`, `users`, `package`, `zap`, `sliders-horizontal`, `activity`, `loader`, `focus`, `chart-line`, `settings-2`, `arrow-right`, `check-circle`, `alert-triangle`, `alert-octagon`, `sticky-note`, `bar-chart-2`, `bold`/`italic`/`underline`/`strikethrough`, `shopping-cart`/`-bag`, `send`, `message-circle`, `rocket`, `menu`, `credit-card`, `x-circle`, `mail`, `smartphone`, `chrome`, `apple`, `user`). All d-strings copied verbatim from `node_modules/.bun/lucide-react@0.545.0/dist/esm/icons/*.js`.

`Icon::from_name(&str) -> Option<Icon>` resolves kebab-case glyph names plus common aliases (`back` / `forward` / `cart` / `bag` / `hamburger` / `card` / `cancel` / `house` / `chart-bar` / `like` / `team` / etc.). `paint_icon_font_node` consults the embedded Iconify catalog (`lookup_icon`: 1,755 Lucide + 286 Feather paths, fetched on web) BEFORE the hand-copied table, so any real Lucide / Feather name draws; a name found in neither draws nothing on the canvas (HTML export still emits the old fallback dot). At write time a unique near-miss `iconFontName` (alias or edit distance 1, >= 4 chars, icon added or changed by that write, never `iconFontFamily`) is auto-renamed and reported first in `iconIssues` as `renamed: from -> to` (`design_agent_tools/icon_auto_rename.rs`).

`paint_icon_font_node(backend, name, rect, fill)` in `icons.rs` is the canvas entry point: scales the 24×24 viewBox to `min(w, h)`, centres it, strokes at `(size / 24) * 2` widths to match lucide's 2 px reference stroke.

## Hover state across menus + panels

Every dropdown / sidebar / row list paints a per-row tint when the cursor is over it. State lives on `Document.ui` (or the appropriate sub-struct) and is updated by the host's `apply_cursor_move`:

| Surface                            | State                                                 | Tint                     |
| ---------------------------------- | ----------------------------------------------------- | ------------------------ |
| File menu (`file_menu.rs`)         | `Document.ui.file_menu_hover: Option<FileMenuChoice>` | `theme.muted` row wash   |
| Locale picker (`locale_picker.rs`) | `Document.ui.locale_picker_hover: Option<Locale>`     | `theme.muted`            |
| Shape picker (`shape_picker.rs`)   | `Document.ui.shape_picker_hover: Option<ShapeChoice>` | `theme.muted`            |
| Layer panel rows                   | `Document.ui.hovered_layer_id` / `hovered_page_index` | `theme.muted` row wash   |
| AgentSettings nav (sidebar tabs)   | `agent_settings.hover_nav: Option<AgentSettingsTab>`  | `theme.accent`           |
| AgentSettings provider cards       | `agent_settings.hover_provider: usize`                | `theme.accent` card wash |
| Layer context menu                 | `layer_context_menu.hovered_row: Option<u8>`          | row highlight            |

Every host close path clears its respective hover state so reopening starts un-hovered.

## File-menu polish

- Action labels strip the trailing `…` (Open file / Save As / Export image — pure label, no Mac-convention ellipsis).
- Recent file rows truncate long file names with a CJK-aware `truncate_to_width` helper that reserves space for the age column on the right.
- Compact row metrics (`ROW_HEIGHT = 30`, `HEADER_HEIGHT = 22`, `PAD_Y = 6`, `MENU_WIDTH = 300`) — the menu reads tighter than the default 36/28/8/320.

## Open / Save / Export error dialogs

`persistence.rs::show_error_dialog` pops a native `rfd::MessageDialog` on every failed load / save / export with a bilingual (EN / ZH per `Document.ui.locale`) title + path + detail body. `OpenRecent` failures additionally prune the stale entry from `Document.ui.recent_files`.

## MCP server (`op-mcp`)

The **`op-mcp`** crate carries the MCP wire layer that mirrors the retired TS `packages/pen-mcp` server: a flat `op-mcp/src/*.rs` module set with `lib.rs` as the spine (types + `ToolRegistry` + `run_stdio*`). There is no `mcp/` subdirectory. A serde-free hand-rolled JSON-RPC parser keeps the wasm32 bundle small.

### Tool catalog

**Static-schema tools** (counted by `TOOL_SCHEMAS`; the exact number lives in the assertion test named below, so it cannot drift from this page) are registered today. The authoritative list
is `op-host-services/src/mcp_serve/schemas.rs` — `TOOL_SCHEMAS`
(JSON inputSchemas; `DEBUG_TOOL_SCHEMAS` is gated out of the
production catalog) — plus the `register_tool!` calls in
`op-host-services/src/mcp_serve.rs`, guarded by an exact-count
assertion test in `mcp_serve/tests.rs`
(`tools_list_response_includes_all_registered_tools`). A further
**37 kit-component tools** (`insert_<component>`, one per built-in
UIKit component — 6 starter-kit + 31 shadcn) are appended dynamically
via `op_mcp::element_tools::insert_kit_component_tools` and ride
alongside the static schemas in the `tools/list` response. These 37
tools are what remains of the old TS element ecosystem — the ~188
`add_*` element-alias tools, their per-category builders/shards, and
the layered element manifest (`emit_elements`) are retired; callers
that need an arbitrary tree reach for `batch_design` instead.

By category:

- **Read (18)** — `get_document_info` / `get_selection` / `get_node`
  / `get_node_children` / `get_node_parent` / `list_pages` /
  `list_variables` / `get_active_theme` / `list_components` /
  `get_component` / `snapshot_layout` / `get_canvas_bounds` /
  `find_node_by_name` / `count_nodes` / `list_node_kinds` /
  `get_history_depth` / `get_viewport` / `get_selection_set`.
  Each snapshots `Document` state at registration.
- **Node write (insert/update/delete/move/copy/replace)** —
  `op-mcp/src/write_tools.rs`.
- **Per-node attribute writers** — `set_node_rotation` / `_text` /
  `_corner_radius` / `_font_size` / `_font_weight` / `_stroke_hex` /
  `_stroke_width` / `_fill_hex` / `_name` (`op-mcp/src/node_attr_tools.rs`).
- **Selection / clipboard / canvas ops** — `set_selection` /
  `set_selection_set` / `toggle_node_selection` / `clear_selection`
  / `duplicate` / `delete` / `nudge` / `group` / `ungroup` /
  `reorder` / `align_selected` / `copy_selected` / `cut_selected`
  / `paste_clipboard` / `set_active_tool` / `set_viewport` /
  `set_node_hidden|locked|collapsed` / `undo` / `redo`
  (`op-mcp/src/selected_ops_tools.rs` + `op-mcp/src/component_tools.rs`).
- **Pages + components** — `add_page` / `rename_page` /
  `delete_page` / `duplicate_page` / `reorder_page` /
  `set_active_page` / `instantiate_component` / `create_component`
  / `delete_component` / `rename_component` (`op-mcp/src/component_tools.rs`).
- **Variables + themes** — `set_variable_color|number|string|boolean`
  / `create_variable` / `delete_variable` / `rename_variable` /
  `set_active_axis_value` / `cycle_active_axis_value`
  (`op-mcp/src/scalar_vars.rs` + `op-mcp/src/component_tools.rs`).
- **Document file** — `create_document { projectRoot, name }` gives the
  UNTITLED live document its first file at
  `<projectRoot>/designs/<name>.op` and binds the editor to it (path, tab,
  title, recent files, saved state), as a user Save As would. It is not an
  `EditorCommand`: `mcp_live/create_document_route.rs` takes a snapshot for the
  epoch, then a `UiRequest::CreateDocument` is epoch-checked and written on the
  UI thread (`mcp_serve/create_document.rs`: never overwrites, `designs/` must
  stay inside the project, no temp file left), and the desktop binds it from
  `McpPumpOutcome::created_document` (`op-host-desktop/src/mcp_runtime.rs`).
  Headless `--mcp` / `--mcp-http` always have a file, so they refuse with
  "already saved at"; the lean profile does not list it.
- **Batch design** — `batch_design` / `design_skeleton` /
  `design_content` / `design_refine` (`op-mcp/src/batch_design.rs`).
  `batch_design` accepts exactly one of `nodes_json` (a flat
  descriptor array), `operations` (the insert-only `I(parent, node)`
  program DSL), or `script` — a JavaScript program sandboxed through
  `op_mcp::script_runner` (feature `script`, native-only; 64 MiB
  memory / 2 s wall-clock / 4096 recorded-line / 256 KiB source-size
  limits) whose only effect is calling `I(parent, node)` to emit the
  same program. The orchestrator's subagents share this exact runner:
  script-gen (a real JS program driving `I(...)`) is THE generation
  protocol on every subagent rung. The reduced-complexity /
  minimal-skills retry rungs only narrow the loaded skill set; they do
  not switch output protocol. `parse_nodes` remains available for the
  separate modify/chat paths that still consume flat node JSON.

Read tools snapshot `Document` state at registration time. Write tools stay `&self`: they validate args and return `ToolOutcome::OkWithCommand(result, command)` for the host to apply via `Document::apply_mcp_command(command)`. The apply path follows pre-validate-then-mutate discipline (id space, target existence, geometry, hex, container-children consent) so a bad arg never leaves the document half-mutated.

`McpCommand::ReplaceNode.drop_children: bool` is a destructive-swap guard — replacing a container without explicit `drop_children=true` is refused at apply time so a Frame / Group can't silently lose its subtree.

### Wire-format hardening

`op-mcp/src/parser.rs::parse_tool_call` accepts both the real MCP `tools/call` envelope and the legacy direct-method shape. Multiple stop-gates baked in:

- **Structured args reject the parse.** `parse_flat_object_body` returns `None` on `{` or `[` for any value; `parse_tool_call` propagates that through a tri-state (`ParamsResult::Missing` / `Body` / `Malformed`). No scalar tool ever sees an object or array as a string-typed arg — earlier sentinel approaches were dropped because a literal `{...}` could collide with a real variable name.
- **`arguments` field is a top-level walker.** `arguments_field` iterates top-level key/value pairs in the params body so a nested `meta.arguments` can't shadow the real top-level field, and `"name":"arguments"` doesn't false-positive.
- **No client hangs on parse failure.** `run_stdio_with_applier` recovers the JSON-RPC `id` via `parser::extract_request_id` and writes a typed `ToolErrorCode::InvalidArgument` response so the client correlates + fails fast. Id-less lines drop silently — nothing to correlate against.
- **Read-only path refuses write tools.** `run_stdio` (no applier) demotes any `OkWithCommand` response to `ToolErrorCode::Internal`; clients can't see a "wrote: true" for an unapplied mutation.

### File layout

All paths below are `op-mcp/src/` — flat, no subdirectory:

```
lib.rs                       Spine: types + ToolRegistry + run_stdio*
json_serializer.rs           JSON-RPC wire serializer (response_to_json + helpers)
parser.rs                    Wire parse — tri-state arguments_field, top-level walker
tools.rs                     Core read tools
read_tools.rs / read_nodes.rs / extra_read_tools.rs / read_tools_extra.rs
                             Read-tool families carved off tools.rs at the 800-cap
write_tools.rs               Core node write tools (insert/update/delete/move/copy/replace)
write_tools_import_svg.rs    SVG import arm of write_tools
write_tools_variables.rs     Variable-write arm of write_tools
node_attr_tools.rs           Per-node attribute writers (rotation/text/font/stroke/fill/name)
selected_ops_tools.rs        Selection ops (dup/delete/nudge/group/align/clipboard)
component_tools.rs           Components + selection/viewport/flag/tool/undo tools
page_tools.rs                Page CRUD tools
batch_design.rs              BatchDesign tool + hand-rolled nodes_json parser
batch_design_{dsl,normalize,fill_normalize,result,wire}.rs
                             The batch_design DSL, normalizers, and wire shapes
batch_program*.rs            The `I(parent, node)` program DSL: parse / resolve / exec
batch_program_error.rs       `ProgramError` (typed InvalidValue / ValueOutOfRange variants)
batch_layered.rs             Layered design workflow
batch_layered_guidelines.rs  Its guideline text (split off at the cap)
scalar_vars.rs               Scalar + Color variables + create/delete/rename_variable
script_runner.rs             Sandboxed JS runner behind `batch_design { script }`
element_tools.rs             insert_<component> kit-component tools
*_tests.rs                   Per-module sibling test files (800-line cap convention)
mcp_tests.rs                 Cross-cutting: stdio dispatch, parser invariants
```

### Host wiring

`openpencil-desktop --mcp <path>` (`crates/op-host-services/src/mcp_serve.rs`, shared by the desktop binary and `op-host-web-server` via `op_host_services::cli_modes`) runs a JSON-RPC stdio MCP server backed by the .op file at `<path>`. External CLIs (Claude Code / Codex / OpenCode / Kiro / Copilot / Antigravity / Grok Build) spawn the binary in this mode to drive the Rust editor. The module is itself a spine over `mcp_serve/` siblings: `schemas.rs` (the `TOOL_SCHEMAS` catalog), `wire.rs`, `sniff.rs` (top-level method / id sniffing), `error.rs` (`McpServeError`, which separates protocol faults from socket failures), `file_path.rs`, `doc_sync.rs`, and the export / screenshot tool arms.

- **Lean profile** (`mcp_serve/tool_catalog.rs` + `lean_profile.rs` + `lean_tools.rs`): an opt-in six-tool catalog — `get_editor_state` → `get_guidelines` → `batch_design` → `snapshot_layout` / `get_screenshot` → `finalize_design` — selected by `--mcp-profile lean` (or `OPENPENCIL_MCP_PROFILE=lean`) on `--mcp` / `--mcp-http`, or the `/mcp/lean` HTTP path (live desktop server and `--mcp-http`). Schemas are derived from `TOOL_SCHEMAS` with workflow-step descriptions; lean `get_editor_state` composes doc info / pages / variables / theme and forwards `nodeIds`/`depth` to `read_nodes`, lean `get_screenshot` forwards `format`/`scale` to `export_nodes`. Anything else is refused with `tool-not-in-profile` before it runs. The settings MCP tab's "Lean tool profile" switch makes the integration writer install `/mcp/lean`. The full catalog stays the default.
- Handshake: `initialize` returns protocol version + capabilities + serverInfo; `tools/list` enumerates the full catalog with JSON inputSchemas; `notifications/initialized` + `ping` handled inline.
- Per-call lifecycle: re-build the `ToolRegistry` against the live document (so read-tool snapshots reflect prior writes) → dispatch through `run_stdio_with_applier` → applier closure mutates the doc + saves to disk on each successful write.
- Top-level method / id sniffing uses the same key-walker discipline as the wire parser so nested keys can't shadow the real top-level fields.

### Pending

- A real JSON Node parser would unlock `replace_node`'s subtree path + grow batch_design / design_skeleton beyond leaf-only.
- Per-phase apply semantics for the design\_\* workflow (e.g. design_refine emitting UpdateNode batches against existing nodes instead of fresh inserts).
- HttpServer / streamable-http MCP transport (lifecycle scaffold exists in `chat_http_server.rs`; wire protocol unverified).

## AI chat (real provider integration)

The floating chat panel (`widgets/ai_chat_panel.rs`) is wired to
real CLI agents, not a stub:

- `ChatState::begin_send` (shell-core `document/chat.rs`) — the
  native send path: pushes the user message + an empty assistant
  bubble, raises `chat.pending_send`. The web shell (with the
  `codegen` feature — the production bundle) drains it into
  `web_chat.rs` and streams the turn through the daemon's
  `/api/ai/stream`; a transport-less build reports an honest
  per-send error (the old `send()` echo stub is retired from the
  web send path).
- `ChatProvider` (shell-core `chat_provider.rs`) is the
  transport-free trait; real impls live desktop-side:
  `chat_runtime.rs` (`BuiltInProvider`, agent-rs), `chat_claude.rs`
  (`ClaudeCodeProvider`, `anthropic-agent-sdk`), `chat_subprocess.rs`
  (`SubprocessProvider` for Codex/Antigravity/Grok Build),
  `chat_copilot.rs`, `chat_http_server.rs` (OpenCode).
- `chat_session.rs` — `ChatSession` runs a turn on a worker thread
  (`ChatProvider::send` is a blocking iterator). `launch_if_pending`
  drains `pending_send` → `provider_for_agent(chat_selected_agent)`;
  `pump` streams deltas into the transcript each frame. The winit
  loop wakes ~30 fps while a turn runs.
- Model chip — the chat panel's bottom-left chip shows the selected
  agent (`AgentProvider::name`); clicking it cycles
  `ui.chat_selected_agent` through `agent_settings.connected` via
  `Document::cycle_chat_agent` (`AIChatHit::CycleModel`).
- Codex / OpenCode have no `ChatProvider` bridge yet — selecting
  them writes an explicit `error: … not wired yet` into the
  transcript rather than silently rerouting to another agent.
