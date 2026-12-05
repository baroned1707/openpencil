//! Tests for the `craft` and `research` guideline topics: the `design-research`
//! skill is reachable only through its topic, and the craft rules reach MCP
//! agents without changing what the in-app loop composes.

use crate::{get_skill_by_name, resolve_skills, Phase, ResolveOptions};

#[test]
fn design_research_is_registered_but_never_auto_loaded() {
    let skill = get_skill_by_name("design-research").expect("design-research is registered");
    assert!(skill.content.contains("Observed"), "workflow text present");
    for phase in [
        Phase::Planning,
        Phase::Generation,
        Phase::Validation,
        Phase::Maintenance,
    ] {
        for prompt in [
            "design a recipe app",
            "create a landing page for a camera notebook",
            "competitive research for a note app",
            "build a new product from scratch",
        ] {
            let context = resolve_skills(phase, prompt, &ResolveOptions::default());
            assert!(
                context
                    .skills
                    .iter()
                    .all(|skill| skill.meta.name != "design-research"),
                "design-research auto-loaded for {phase:?} / {prompt:?}"
            );
        }
    }
}

#[test]
fn craft_and_research_topics_resolve() {
    use crate::{all_guideline_topics, guideline_for_surface, PromptSurface};
    assert!(all_guideline_topics().contains(&"craft"));
    assert!(all_guideline_topics().contains(&"research"));
    let craft = guideline_for_surface("craft", PromptSurface::Mcp).expect("craft topic");
    assert!(
        craft.contains("ACCESSIBILITY QUICK CHECK"),
        "craft carries the wcag quick check"
    );
    assert!(
        guideline_for_surface("a11y", PromptSurface::Mcp).is_some(),
        "alias resolves"
    );
    assert!(guideline_for_surface("research", PromptSurface::Mcp).is_some());
}

#[test]
fn research_is_hidden_from_the_in_app_surface() {
    use crate::{guideline_for_surface, guideline_topics_for, PromptSurface};
    assert!(guideline_for_surface("research", PromptSurface::InApp).is_none());
    assert!(!guideline_topics_for(PromptSurface::InApp).contains(&"research"));
    assert!(guideline_topics_for(PromptSurface::InApp).contains(&"craft"));
    assert_eq!(
        guideline_topics_for(PromptSurface::Mcp),
        crate::all_guideline_topics()
    );
}

#[test]
fn mcp_topics_carry_the_craft_rules_but_the_in_app_composition_is_unchanged() {
    use crate::{guideline_components, guideline_for_surface, PromptSurface};
    let craft = get_skill_by_name("design-craft")
        .expect("design-craft")
        .content
        .trim()
        .to_string();
    for &topic in crate::MCP_CRAFT_TOPICS {
        let mcp = guideline_for_surface(topic, PromptSurface::Mcp).expect(topic);
        assert!(mcp.contains(&craft), "{topic}: MCP text lacks design-craft");
        let in_app = guideline_for_surface(topic, PromptSurface::InApp).expect(topic);
        assert!(
            !in_app.contains(&craft),
            "{topic}: in-app text must not change"
        );
        assert!(
            guideline_components(topic).iter().all(|c| c != &craft),
            "{topic}: in-app components must not include design-craft \
             (covered_guideline_topic is all-or-nothing)"
        );
    }
    // Topics outside the four stay untouched.
    let form = guideline_for_surface("form", PromptSurface::Mcp).expect("form");
    assert!(!form.contains(&craft));
}

#[test]
fn the_research_skill_names_its_page_tools_and_stays_inside_its_budget() {
    let text = get_skill_by_name("design-research")
        .expect("design-research")
        .content
        .clone();
    for needle in [
        // The page workflow, tool by tool.
        "`list_pages`",
        "`add_page` with `name` `Research` and no `children`",
        "`set_active_page` with `index` N",
        "`batch_design` using `pageId=<Research page id>`",
        "`snapshot_layout` and `pageId`",
        "`get_screenshot` has no `pageId`",
        "default empty 1200x800 `Frame`",
        // The rerun rule.
        "never call `add_page` a second time",
        // Honest about export.
        "Nothing excludes the Research page from export",
        "make that your last step",
        // design.md round trip.
        "`stored` is `false`",
        "never add a second",
        // The lean catalog cannot do any of it.
        "The lean catalog has only",
        "do NOT build a Research frame on the design page",
        "Describe, do not reproduce",
        "image node with an empty `src`",
        // A 320-430 px top-level frame is reshaped into a phone screen.
        "440 px wide or more",
        "adds a Status Bar and sets its height to 812",
    ] {
        assert!(text.contains(needle), "skill text lacks {needle}");
    }
    // No tool can capture a third-party page and a model cannot emit an image
    // as a tool argument: the board is text frames only and the skill must
    // not ask for a screenshot, an image or image data.
    for stale in [
        "data URL",
        "300 KB",
        "a screenshot",
        "ToolSearch",
        "never write image data yourself",
        "Add an image node only if",
    ] {
        assert!(!text.contains(stale), "skill text still says {stale:?}");
    }
    let tokens = crate::budget::estimate_tokens(&text);
    assert!(tokens <= 2_500, "design-research is {tokens} tokens");
}
