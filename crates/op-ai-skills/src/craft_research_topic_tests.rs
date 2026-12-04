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
