//! Wording pins for the second batch of small prompt rules: the mobile build
//! order, slide delivery assumptions, numeric stagger defaults and the
//! responsive-debugging skill. Presence only: nothing here checks that a model
//! follows a rule.

use crate::get_skill_by_name;

fn skill_text(name: &str) -> String {
    get_skill_by_name(name)
        .unwrap_or_else(|| panic!("{name} must be registered"))
        .content
        .clone()
}

#[test]
fn the_mobile_blueprint_builds_the_chrome_before_the_sections() {
    let text = skill_text("mobile-app");
    let blueprint = &text[text.find("## BLUEPRINT").expect("blueprint block")..];
    let order = blueprint
        .find("Build order")
        .expect("the blueprint states a build order");
    let order = &blueprint[order..];
    // The status bar already exists, so it is never emitted.
    assert!(order.contains("status bar is already there"));
    // The bottom bar goes into the first batch, before any section content...
    assert!(order.contains("in the FIRST batch, before any section content"));
    // ...and still ends as the last child, which section 3 requires.
    assert!(order.contains("last child"));
    // The build-order rule is silent planning, like the rest of the block.
    assert!(blueprint.find("Do NOT output this blueprint as text") > blueprint.find("Build order"));
}

#[test]
fn slides_state_their_delivery_assumptions_without_undercutting_the_floors() {
    let text = skill_text("slides");
    let line = text
        .lines()
        .find(|line| line.starts_with("- Delivery assumptions:"))
        .expect("delivery assumptions line");
    for required in [
        "projected in a room",
        "16:9 at 1920×1080",
        "no text under 24 px",
        "read alone",
    ] {
        assert!(line.contains(required), "delivery line lacks {required:?}");
    }
    // The stated floor is the one the typography section already enforces.
    assert!(text.contains("Body ≥24px"));
}

#[test]
fn deck_words_load_the_slide_guidance_and_a_sales_pitch_does_not() {
    use crate::{resolve_skills, Phase, ResolveOptions};
    let loads = |prompt: &str| {
        resolve_skills(Phase::Generation, prompt, &ResolveOptions::default())
            .skills
            .iter()
            .any(|skill| skill.meta.name == "slides")
    };
    for prompt in [
        "make a deck for our seed round",
        "Make a 5-slide pitch deck for a startup",
        "build a keynote about our roadmap",
    ] {
        assert!(loads(prompt), "{prompt:?} should load slides");
    }
    // A bare "pitch" stays out of the keywords: a landing page for a sales
    // pitch tool is not a deck.
    assert!(!loads("design a landing page for a sales pitch tool"));
}

#[test]
fn staggered_reveals_carry_numeric_defaults_with_a_total_cap() {
    let text = skill_text("interactivity");
    for required in [
        "`translateY` 12–24 px",
        "`durationMs` 450–650",
        "50–90 ms between siblings",
        "last sibling's `delayMs` at about 600",
    ] {
        assert!(text.contains(required), "stagger rule lacks {required:?}");
    }
    // The mount fade-up keeps its own, shorter range.
    assert!(text.contains("200–500 ms `mount` fade-up"));
}

#[test]
fn make_responsive_is_a_topic_only_planning_skill_with_the_measuring_steps() {
    use crate::{resolve_skills, Phase, ResolveOptions, SkillCategory};
    let skill = get_skill_by_name("make-responsive").expect("make-responsive registered");
    assert_eq!(skill.meta.category, SkillCategory::Knowledge);
    assert_eq!(skill.meta.phase, vec![Phase::Planning]);
    for required in [
        "first width where it breaks",
        "scrollWidth",
        "clientWidth",
        "Find the rule that wins",
        "Fix the constraint before adding a breakpoint",
        "the widths checked",
        "`snapshot_layout`",
    ] {
        assert!(skill.content.contains(required), "lacks {required:?}");
    }
    // In-app text never names a tool the loop lacks.
    assert!(!skill.content.contains("finalize_design"));
    // It never reaches the design loop (generation phase), whatever the prompt.
    let in_loop = |prompt: &str| {
        resolve_skills(Phase::Generation, prompt, &ResolveOptions::default())
            .skills
            .iter()
            .any(|skill| skill.meta.name == "make-responsive")
    };
    assert!(!in_loop("make this responsive"));
    // In planning only a clear responsive-fix request names it.
    let in_planning = |prompt: &str| {
        resolve_skills(Phase::Planning, prompt, &ResolveOptions::default())
            .skills
            .iter()
            .any(|skill| skill.meta.name == "make-responsive")
    };
    for prompt in [
        "make this responsive",
        "the layout breaks on mobile, fix the responsive bug",
    ] {
        assert!(in_planning(prompt), "{prompt:?} should load it");
    }
    for prompt in [
        "design a responsive landing page for a coffee roaster",
        "build a dashboard that works on mobile and desktop",
    ] {
        assert!(!in_planning(prompt), "{prompt:?} must not load it");
    }
}
