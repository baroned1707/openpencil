//! OpenPencil AI skill engine — a Rust port of the TS `pen-ai-skills`
//! package's phase-driven prompt-skill resolution engine.
//!
//! The pipeline mirrors `pen-ai-skills/src/engine`:
//!  1. **phase filter** — keep skills tagged with the requested
//!     [`Phase`] (planning / generation / validation / maintenance);
//!  2. **intent match** — keyword / flag triggers narrow that set
//!     ([`resolver`]);
//!  3. **memory injection** — design context + generation history
//!     fill `{{placeholder}}`s ([`memory`]);
//!  4. **budget trim** — per-skill caps + category priority keep the
//!     prompt within the phase's token budget ([`budget`]).
//!
//! The skill + style-guide markdown corpus is kept verbatim from the
//! TS package and embedded at compile time via `include_dir!`, so the
//! engine ships self-contained with no runtime file IO and stays
//! usable on wasm32 targets.

use include_dir::{include_dir, Dir};

pub mod budget;
#[cfg(test)]
mod card_corpus_tests;
pub mod color;
pub mod compose;
#[cfg(test)]
mod craft_research_topic_tests;
#[cfg(test)]
mod deck_corpus_tests;
pub mod design_data;
pub mod design_data_search;
pub mod design_styles;
pub mod design_styles_choice;
pub mod design_styles_search;
#[cfg(test)]
mod design_intelligence_tests;
#[cfg(test)]
mod design_pack_a_tests;
#[cfg(test)]
mod design_pack_b_tests;
#[cfg(test)]
mod design_vector_drawing_tests;
pub mod design_systems;
pub mod frontmatter;
pub mod loader;
#[cfg(test)]
mod logo_corpus_tests;
pub mod memory;
pub mod resolve;
pub mod resolve_style;
pub mod resolver;
#[cfg(test)]
mod schema_topic_tests;
#[cfg(test)]
mod scroll_orchestration_corpus_tests;
#[cfg(test)]
mod shader_fill_corpus_tests;
pub mod style_guide;
#[cfg(test)]
mod table_interaction_corpus_tests;
pub mod types;

pub use compose::compose_system_prompt;
pub use design_data_search::{design_data_json, search_design_data, DesignHit};
pub use design_styles::{style_by_ref, StyleRecord};
pub use design_styles_search::{search_styles, style_data_json, StyleHit};
pub use loader::{get_skill_by_name, get_skill_registry, get_skills_by_phase, SkillEntry};
pub use resolve::resolve_skills;
pub use types::{
    AgentContext, DropReason, DroppedSkill, Phase, ResolveOptions, ResolvedSkill, SkillCategory,
    SkillLoadEntry, SkillLoadReport, SkillMeta, SkillTrigger, DEFAULT_BUDGETS,
};

/// Authoritative tail for any design-agent prompt that appends task-specific
/// skills after the base protocol. Initial asset choice may follow domain
/// guidance; screenshot-driven self-check must not turn into image curation.
pub const IMAGE_SELF_CHECK_SCOPE: &str = r#"## Image self-check scope (authoritative)

During automatic screenshot-driven self-check, assess image presentation and rendering integrity only: intended photographic slots render exactly one visible image with valid bounds, crop/fit, clipping, radius, and overlay order; deliberately authored icon or illustration tiles render as intended. A raster slot is intended only when the user request or domain explicitly calls for raster media; a model-invented image slot in a text-only social card is a structural intent violation, not image curation. Do not judge or replace an authorized rendered image based on subject relevance, aesthetics, perceived quality, resolution, tone, stock-photo choice, search-query quality, generation quality, or whether another asset might look better. This restriction does not apply to initial image-query/image-prompt authoring or to an explicit user request to replace, retarget, or restyle an image."#;

/// Place the authoritative image-review scope after any task-specific prompt
/// sections, moving an existing copy instead of duplicating it.
pub fn append_image_self_check_scope(prompt: &mut String) {
    let block = format!("\n\n---\n\n{IMAGE_SELF_CHECK_SCOPE}");
    while let Some(index) = prompt.find(&block) {
        prompt.replace_range(index..index + block.len(), "");
    }
    prompt.push_str(&block);
}

/// Single source of truth for `guideline_for`'s dispatch AND for every
/// caller (e.g. `op-mcp`'s `get_guidelines` unknown-topic error) that wants
/// to name the full supported-topic set without hardcoding a second,
/// driftable copy. Each row is `(primary_name, aliases, skill_names)`: the
/// primary name plus its aliases all resolve to the same composed guideline,
/// built by concatenating `skill_names` in order (see [`compose_skills`]).
///
/// Adding a topic is a ONE-LINE change here — `guideline_for` and
/// [`all_guideline_topics`] both read this table, so neither can go stale
/// relative to the other.
const GUIDELINE_TOPICS: &[(&str, &[&str], &[&str])] = &[
    (
        "web-app",
        &["webapp"],
        &["product-principles", "web-app", "design-principles"],
    ),
    ("mobile", &["mobile-app"], &["mobile-app"]),
    ("code-to-design", &[], &["code-to-design"]),
    (
        "landing-page",
        &["landing"],
        &["landing-page", "design-principles"],
    ),
    (
        "dashboard",
        &["table"],
        &["dashboard", "product-principles"],
    ),
    (
        "slides",
        &["deck", "presentation"],
        &["slides", "deck-patterns"],
    ),
    ("form", &["form-ui"], &["form-ui"]),
    ("design-system", &[], &["design-system-composition"]),
    ("interactivity", &[], &["interactivity"]),
    // The page-scroll contract for external agents driving the MCP tools:
    // K3 and Grok over MCP built a 900 px clipped viewport root when the
    // prompt did not spell the contract out (2026-09-03 matrix), because
    // no guideline topic carried it.
    (
        "scroll",
        &["scroll-orchestration", "parallax", "page-scroll"],
        &["scroll-orchestration"],
    ),
    // Card boards had no MCP-side contract either (0825 A/B: the gap was
    // the contract, not the model).
    ("card", &["cards", "card-item"], &["cards"]),
    ("icons", &["icon", "icon-font", "lucide"], &["icon-catalog"]),
    // Design → code conventions of the deterministic `react-tailwind`
    // export, for agents that hand-write or review code from a design.
    (
        "code",
        &["codegen", "tailwind", "react-tailwind"],
        &["codegen-react-tailwind"],
    ),
    // Craft floor and accessibility quick check for agents that never load
    // the tool-loop prompt skills (external MCP clients).
    (
        "craft",
        &["a11y"],
        &["design-craft", "design-wcag-quickcheck"],
    ),
    // Debugging a layout that breaks at some width: a topic read on request,
    // never part of the design loop prompt.
    ("responsive", &[], &["make-responsive"]),
    // Research-board workflow; MCP surface only (see `MCP_ONLY_TOPICS`).
    ("research", &[], &["design-research"]),
    // The `.op` node JSON an external agent writes through `batch_design`;
    // MCP surface only (see `MCP_ONLY_TOPICS`).
    ("schema", &[], &["node-schema"]),
];

/// Topics whose MCP-surface text also carries the `design-craft` rules. The
/// in-app composition stays as listed in `GUIDELINE_TOPICS`: the in-app loop
/// treats a topic as "already in your instructions" only when EVERY component
/// is in its prompt (`DesignRunExecutor::covered_guideline_topic`), so adding
/// `design-craft` to a shared row would make modify runs receive the topic
/// text again.
pub(crate) const MCP_CRAFT_TOPICS: &[&str] = &["web-app", "landing-page", "mobile", "dashboard"];

/// Topics served on the MCP surface only. `research` needs web tools the
/// in-app agent does not have; `schema` describes the node JSON an external
/// agent writes blind, while the in-app loop already carries the generation
/// `schema` skill in its own prompt.
const MCP_ONLY_TOPICS: &[&str] = &["research", "schema"];

/// Compose the named skills (in order) into one coherent guideline doc,
/// skipping any that are absent. `None` if nothing resolved.
fn compose_skills(names: &[&str]) -> Option<String> {
    let parts: Vec<&str> = names
        .iter()
        .filter_map(|&n| get_skill_by_name(n).map(|s| s.content.trim()))
        .filter(|c| !c.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

/// Return the product-design guideline text for `topic`, composed from the
/// embedded skill corpus. Mirrors Pencil's `get_guidelines(guide, …)`: each
/// topic resolves to its focused task guide plus the principle skills that
/// complete it. All content is local (embedded via `include_dir!`) — there is
/// no remote fetch.
///
/// Supported topics (aliases in parens) — see [`GUIDELINE_TOPICS`] for the
/// canonical table; [`all_guideline_topics`] returns the flattened name list
/// (for a topic list shown to a model use [`guideline_topics_for`]):
/// - `"web-app"` (`webapp`) — product principles + web-app depth laws + design craft
/// - `"mobile"` (`mobile-app`) — the mobile-app three-section architecture
/// - `"code-to-design"` — agent workflow for converting frontend codebases
/// - `"landing-page"` (`landing`) — landing-page domain + design craft
/// - `"dashboard"` (`table`) — dashboard structure + product principles
/// - `"slides"` (`deck`, `presentation`) — slide layout contracts
/// - `"form"` (`form-ui`) — form-ui domain
/// - `"design-system"` — design-system composition
/// - `"interactivity"` — multi-screen navigation contract (`screen` markers
///   + `events.onTap` actions) for tappable App Mode preview
/// - `"scroll"` (`scroll-orchestration`, `parallax`, `page-scroll`) — the
///   page-scroll contract: the page root is the `$scroll` source, `pin: true`
///   pins, paint-only `translateX/Y` moves
/// - `"card"` (`cards`, `card-item`) — card-board contract
/// - `"icons"` (`icon`, `icon-font`, `lucide`) — icon_font/lucide icon catalog
/// - `"code"` (`codegen`, `tailwind`, `react-tailwind`) — React + Tailwind +
///   shadcn/ui export conventions
/// - `"craft"` (`a11y`) — the design-craft quality floor + WCAG quick check
/// - `"responsive"` — find the first width where a layout breaks, measure the
///   overflow, fix the constraint before adding a breakpoint
/// - `"research"` — Research-board workflow for a new product (MCP surface
///   only; [`guideline_for_surface`] returns `None` for it in-app)
/// - `"schema"` — the `.op` node types, fields, enum values and the
///   "silently repaired" spellings for `batch_design` (MCP surface only)
///
/// Returns `None` for any unrecognised topic so callers can produce a typed
/// "unknown topic" error without special-casing the string themselves.
///
/// This is the IN-APP text (the design loop and its sub-agents): the loop is
/// not given `finalize_design` — the host finalizes when the loop ends — so
/// the text never tells the model to call it. External MCP agents do have the
/// tool; their entry point is [`guideline_for_surface`] with
/// [`PromptSurface::Mcp`].
pub fn guideline_for(topic: &str) -> Option<String> {
    guideline_for_surface(topic, PromptSurface::InApp)
}

/// Who reads a prompt or guideline text, because the two surfaces own
/// different tools: the in-app design loop has no `finalize_design` (the host
/// runs it when the loop ends), an external MCP agent does and must call it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptSurface {
    /// The in-app design loop and its sub-agents.
    InApp,
    /// An external agent driving the MCP tools.
    Mcp,
}

/// The sentence that closes the design protocol / a guideline, per surface.
const FINALIZE_NOTE_IN_APP: &str =
    "The host finalizes the design when your loop ends; you do not call a finalize tool.";
const FINALIZE_NOTE_MCP: &str = "When you are done, call `finalize_design` once — it runs the same repair passes the built-in pipeline applies.";

fn finalize_note(surface: PromptSurface) -> &'static str {
    match surface {
        PromptSurface::InApp => FINALIZE_NOTE_IN_APP,
        PromptSurface::Mcp => FINALIZE_NOTE_MCP,
    }
}

/// [`guideline_for`] for an explicit surface. The MCP surface appends the
/// `finalize_design` instruction; the in-app surface returns the bare text.
pub fn guideline_for_surface(topic: &str, surface: PromptSurface) -> Option<String> {
    let (name, _, skill_names) = GUIDELINE_TOPICS
        .iter()
        .find(|(name, aliases, _)| *name == topic || aliases.contains(&topic))?;
    if surface == PromptSurface::InApp && MCP_ONLY_TOPICS.contains(name) {
        return None;
    }
    compose_skills(skill_names).map(|mut guideline| {
        if surface == PromptSurface::Mcp {
            if MCP_CRAFT_TOPICS.contains(name) {
                if let Some(craft) = get_skill_by_name("design-craft") {
                    let craft = craft.content.trim();
                    if !craft.is_empty() && !guideline.contains(craft) {
                        guideline.push_str("\n\n");
                        guideline.push_str(craft);
                    }
                }
            }
            guideline.push_str("\n\n");
            guideline.push_str(FINALIZE_NOTE_MCP);
        }
        guideline
    })
}

/// The skill texts a guideline topic is composed from (aliases resolve), in
/// composition order. Empty for an unknown topic. Lets a caller that holds
/// the final system prompt check whether the topic is already in it.
pub fn guideline_components(topic: &str) -> Vec<String> {
    let Some((_, _, skill_names)) = GUIDELINE_TOPICS
        .iter()
        .find(|(name, aliases, _)| *name == topic || aliases.contains(&topic))
    else {
        return Vec::new();
    };
    skill_names
        .iter()
        .filter_map(|&n| get_skill_by_name(n).map(|s| s.content.trim().to_string()))
        .filter(|c| !c.is_empty())
        .collect()
}

/// The primary name of every topic in the table, in table order, INCLUDING the
/// MCP-only ones such as `research` — so it is not the list to show an in-app
/// model (`guideline_for` returns `None` for those): use
/// [`guideline_topics_for`] with the surface instead. Aliases are omitted; each
/// is a synonym for the primary name already listed.
pub fn all_guideline_topics() -> Vec<&'static str> {
    GUIDELINE_TOPICS.iter().map(|(name, _, _)| *name).collect()
}

/// The topics of [`all_guideline_topics`] as one surface can use it: the in-app surface leaves
/// out the topics served on the MCP surface only. Use this for any topic list
/// shown to a model (a schema enum, an error hint), so the in-app agent is
/// never told about a topic it cannot read.
pub fn guideline_topics_for(surface: PromptSurface) -> Vec<&'static str> {
    GUIDELINE_TOPICS
        .iter()
        .map(|(name, _, _)| *name)
        .filter(|name| surface == PromptSurface::Mcp || !MCP_ONLY_TOPICS.contains(name))
        .collect()
}

const JIAN_COMPONENTS_PLACEHOLDER: &str = "{{jianComponents}}";
const TOOL_SELECT_PLACEHOLDER: &str = "{{toolSelect}}";
const VERIFY_STEP_PLACEHOLDER: &str = "{{verifyStep}}";
const FINISH_CONDITION_PLACEHOLDER: &str = "{{finishCondition}}";
const FINALIZE_NOTE_PLACEHOLDER: &str = "{{finalizeNote}}";

/// How the executing host verifies visual output — the one part of the
/// design-agent protocol that is host-capability-dependent. The empty-canvas
/// postmortem: the prompt made the screenshot check "mandatory, not
/// optional" and made it the END condition, while the mobile host cannot
/// render screenshots at all — a trailing capability note was not enough for
/// a weak model on a starved budget, so the protocol text itself must be
/// host-aware.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignVerifyProtocol {
    /// Desktop / daemon: `get_screenshot` renders, the screenshot check is
    /// mandatory, and finishing is gated on it (the historical text).
    Screenshot,
    /// Hosts without a render arm (the mobile FFI): verification runs on
    /// `snapshot_layout` + per-batch `layoutIssues`, and finishing is gated
    /// on those instead. `get_screenshot` is not mentioned as available.
    LayoutSnapshot,
}

const SCREENSHOT_TOOL_SELECT: &str = "select:get_editor_state,get_guidelines,get_style_guide_tags,get_style_guide,get_variables,batch_get,snapshot_layout,batch_design,get_screenshot,find_empty_space,spawn_agents";
const LAYOUT_TOOL_SELECT: &str = "select:get_editor_state,get_guidelines,get_style_guide_tags,get_style_guide,get_variables,batch_get,snapshot_layout,batch_design,find_empty_space";

const LAYOUT_VERIFY_STEP: &str = "### Step 8 — Verify with `snapshot_layout`\n\n\
This host cannot render screenshots — `get_screenshot` does not exist here and its absence is \
never a reason to stop or skip building. Verify with `snapshot_layout` and each `batch_design` \
result's `layoutIssues` list instead: those are the REAL resolved layout's measured facts \
(collapsed containers, overflowing rows, clipped text). Iterate until no layout issue remains \
and every section shell is filled. Do not declare the design done while a known defect stands.";

const LAYOUT_FINISH_CONDITION: &str = "End the turn when `snapshot_layout` confirms every \
section is present and filled and the last `batch_design` results carry no unresolved \
`layoutIssues`.";

const SCREENSHOT_FINISH_CONDITION: &str = "End the turn when the one full `get_screenshot` after \
the first complete build (plus at most one more after targeted fixes) verifies the design is \
complete and visually polished.";

/// The design-agent template with the shared `jian-components` contract
/// mounted and the host-dependent placeholders still in place.
fn design_agent_template() -> &'static str {
    static TEMPLATE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let template = phase_corpus_dir()
            .and_then(|dir| dir.get_file("phases/agent/design-agent.md"))
            .and_then(|f| f.contents_utf8())
            .expect(
                "skills/phases/agent/design-agent.md must be embedded in the op-ai-skills corpus \
                 (a slim-corpus build must never reach the design-agent template)",
            );
        for placeholder in [
            JIAN_COMPONENTS_PLACEHOLDER,
            TOOL_SELECT_PLACEHOLDER,
            VERIFY_STEP_PLACEHOLDER,
            FINISH_CONDITION_PLACEHOLDER,
            FINALIZE_NOTE_PLACEHOLDER,
        ] {
            assert!(
                template.contains(placeholder),
                "design-agent.md must carry the {placeholder} mount point"
            );
        }
        let widgets = get_skill_by_name("jian-components")
            .expect("jian-components must be registered for the design-agent prompt");
        template.replace(JIAN_COMPONENTS_PLACEHOLDER, widgets.content.trim())
    })
}

/// The screenshot-verification Step 8 text (historical wording, embedded in
/// its own corpus file so the two variants stay reviewable side by side).
const SCREENSHOT_VERIFY_STEP: &str = include_str!("design_agent_verify_screenshot.md");

/// Return the design-agent tool-loop system prompt for a given host
/// verification protocol.
pub fn design_agent_system_prompt_for(verify: DesignVerifyProtocol) -> String {
    design_agent_system_prompt_for_surface(verify, PromptSurface::InApp)
}

/// [`design_agent_system_prompt_for`] for an explicit [`PromptSurface`]: the
/// in-app loop is told the host finalizes; an external MCP agent
/// (`get_design_agent_prompt`) is told to call `finalize_design`.
pub fn design_agent_system_prompt_for_surface(
    verify: DesignVerifyProtocol,
    surface: PromptSurface,
) -> String {
    let (tool_select, verify_step, finish) = match verify {
        DesignVerifyProtocol::Screenshot => (
            SCREENSHOT_TOOL_SELECT,
            SCREENSHOT_VERIFY_STEP.trim(),
            SCREENSHOT_FINISH_CONDITION,
        ),
        DesignVerifyProtocol::LayoutSnapshot => (
            LAYOUT_TOOL_SELECT,
            LAYOUT_VERIFY_STEP,
            LAYOUT_FINISH_CONDITION,
        ),
    };
    design_agent_template()
        .replace(TOOL_SELECT_PLACEHOLDER, tool_select)
        .replace(VERIFY_STEP_PLACEHOLDER, verify_step)
        .replace(FINISH_CONDITION_PLACEHOLDER, finish)
        .replace(FINALIZE_NOTE_PLACEHOLDER, finalize_note(surface))
}

/// Return the system prompt for the design agentic tool-loop (desktop
/// screenshot protocol — the historical text, byte-stable for existing
/// callers).
///
/// The protocol template is embedded from
/// `skills/phases/agent/design-agent.md`. Its native-widget placeholder is
/// expanded from the same `jian-components` generation skill used by the
/// single-shot pipeline, so builtin turns and spawned design sub-agents cannot
/// drift onto a second interactive-control contract.
///
/// Panics at startup if the embedded file is missing or not valid UTF-8
/// (a build-time invariant: the file is checked in alongside this crate).
pub fn design_agent_system_prompt() -> &'static str {
    static PROMPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PROMPT.get_or_init(|| design_agent_system_prompt_for(DesignVerifyProtocol::Screenshot))
}

/// Design-intelligence skills written for the tool-using design loop (and the
/// MCP prompt built from it): they tell the agent to call `get_guidelines`, to
/// write a brief next to a tool call and to check with `snapshot_layout` /
/// `get_screenshot`. Consumers that have no tools or parse a script / JSON
/// reply (orchestrator sub-agents, the plain chat prompt, the builtin
/// preamble) drop these by name.
pub const TOOL_LOOP_ONLY_SKILLS: [&str; 4] = [
    "design-craft",
    "design-brief",
    "design-wcag-quickcheck",
    "design-vector-drawing",
];

/// Return the design-agent tool-loop system prompt with the prompt-matched
/// product-depth skills appended.
///
/// The bare [`design_agent_system_prompt`] carries the tool-loop PROTOCOL
/// (read → guidelines → batch_design → screenshot) but none of the domain
/// depth the orchestrator injects per subtask — a loop-generated dashboard
/// never saw `dashboard.md`'s density floors, a mobile screen never saw the
/// three-section architecture. This variant resolves the generation-phase
/// skill set for `user_message` and appends ONLY the content skills:
///
/// - every intent-matched `domain` skill (dashboard / web-app / mobile-app /
///   landing-page / slides / form-ui / cjk-typography / anti-slop / …), and
/// - the two always-on principle bases (`product-principles`,
///   `design-principles`).
///
/// Output-protocol skills (schema / layout / text-rules / codegen-* / …)
/// are deliberately NOT appended: the loop's protocol is the tool loop
/// itself. The one shared protocol dependency, `jian-components`, is already
/// mounted inside [`design_agent_system_prompt`] because native widget syntax
/// must be identical across both generation paths. The model can still pull
/// topic guides on demand via `get_guidelines`. Budget trimming is the
/// resolver's (per-skill budgets + phase cap), so a keyword-rich prompt cannot
/// balloon the system prompt.
pub fn design_agent_system_prompt_with_skills(user_message: &str) -> String {
    design_agent_system_prompt_with_skills_for(user_message, DesignVerifyProtocol::Screenshot)
}

/// Host-aware variant of [`design_agent_system_prompt_with_skills`]: same
/// depth-skill assembly over the protocol for the given verification
/// protocol (mobile passes [`DesignVerifyProtocol::LayoutSnapshot`]).
pub fn design_agent_system_prompt_with_skills_for(
    user_message: &str,
    verify: DesignVerifyProtocol,
) -> String {
    design_agent_system_prompt_with_skills_for_surface(user_message, verify, PromptSurface::InApp)
}

/// [`design_agent_system_prompt_with_skills_for`] for an explicit
/// [`PromptSurface`]; only the protocol's finalize sentence differs.
pub fn design_agent_system_prompt_with_skills_for_surface(
    user_message: &str,
    verify: DesignVerifyProtocol,
    surface: PromptSurface,
) -> String {
    let base = design_agent_system_prompt_for_surface(verify, surface);
    let ctx = resolve::resolve_skills(
        types::Phase::Generation,
        user_message,
        &types::ResolveOptions::default(),
    );
    let depth: Vec<&str> = ctx
        .skills
        .iter()
        .filter(|s| {
            s.meta.category == types::SkillCategory::Domain
                || matches!(
                    s.meta.name.as_str(),
                    "product-principles" | "design-principles"
                )
        })
        .map(|s| s.content.trim())
        .filter(|c| !c.is_empty())
        .collect();
    let mut prompt = base;
    if !depth.is_empty() {
        prompt.push_str("\n\n---\n\n## Product-Design Depth (applies to this task)\n\n");
        prompt.push_str(&depth.join("\n\n"));
    }
    append_image_self_check_scope(&mut prompt);
    prompt
}

/// The embedded `skills/` corpus — domain / knowledge / phase skill
/// markdown plus the `style-guides/` subtree. Parsed into the skill
/// registry on first access (see [`loader`]).
// The slim gate is feature AND target: cargo feature unification opens
// the feature for every crate in a workspace build that includes
// op-host-web, and without the target gate that build would strip the
// corpus out from under the desktop and daemon. Only an actual wasm32
// compilation slims.
#[cfg(not(all(feature = "slim-corpus", target_arch = "wasm32")))]
pub static SKILLS: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/skills");

/// slim-corpus: only the style-guides subtree is embedded. Everything
/// that walks [`SKILLS`] must go through [`style_guides_dir`] /
/// [`phase_corpus_dir`] so both embeds answer the same questions.
#[cfg(all(feature = "slim-corpus", target_arch = "wasm32"))]
pub static STYLE_GUIDES_ONLY: Dir<'static> =
    include_dir!("$CARGO_MANIFEST_DIR/skills/style-guides");

/// The style-guides subtree, wherever this build embedded it.
pub fn style_guides_dir() -> Option<&'static Dir<'static>> {
    #[cfg(not(all(feature = "slim-corpus", target_arch = "wasm32")))]
    {
        SKILLS.get_dir("style-guides")
    }
    #[cfg(all(feature = "slim-corpus", target_arch = "wasm32"))]
    {
        Some(&STYLE_GUIDES_ONLY)
    }
}

/// The phase/domain/knowledge corpus root, absent on a slim build — the
/// browser never composes prompts, so callers must treat `None` as "not
/// this build's job", never as an error.
pub fn phase_corpus_dir() -> Option<&'static Dir<'static>> {
    #[cfg(not(all(feature = "slim-corpus", target_arch = "wasm32")))]
    {
        Some(&SKILLS)
    }
    #[cfg(all(feature = "slim-corpus", target_arch = "wasm32"))]
    {
        None
    }
}

/// The embedded P2 style catalog. This is deliberately separate from
/// [`SKILLS`] so catalog entries cannot be parsed as phase skills.
pub static STYLE_CATALOG: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/style_catalog");

/// Recursively count `.md` files in an embedded directory.
#[cfg(test)]
pub(crate) fn count_md(dir: &Dir) -> usize {
    let mut n = dir
        .files()
        .filter(|f| f.path().extension().map(|e| e == "md").unwrap_or(false))
        .count();
    for sub in dir.dirs() {
        n += count_md(sub);
    }
    n
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod lib_tests;
