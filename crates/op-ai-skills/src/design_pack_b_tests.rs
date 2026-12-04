//! Wording pins for the second batch of small prompt rules: slide delivery
//! assumptions, numeric stagger defaults and the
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
fn staggered_reveals_use_our_own_preset_values_and_the_lint_cap() {
    let text = skill_text("interactivity");
    let flat = text.replace('\n', " ");
    for required in [
        "`translateY` 12–16 px to 0",
        "`durationMs` 300–400",
        "about 60 ms between siblings",
        "`delayMs` at most 600",
        "`delayMs` 0 / 60 / 120 / 180 / 240 / 300",
        "Animate only the first ~6 siblings and show the rest at once",
    ] {
        assert!(flat.contains(required), "stagger rule lacks {required:?}");
    }
    // The mount fade-up keeps its own range.
    assert!(text.contains("200–500 ms `mount` fade-up"));
    // The old ranges are gone.
    for old in ["12–24", "450–650", "50–90"] {
        assert!(!text.contains(old), "old range {old} is still there");
    }
}

#[test]
fn make_responsive_is_reachable_only_through_its_topic_and_runs_safely() {
    use crate::{
        guideline_for_surface, resolve_skills, Phase, PromptSurface, ResolveOptions, SkillCategory,
    };
    let skill = get_skill_by_name("make-responsive").expect("make-responsive registered");
    assert_eq!(skill.meta.category, SkillCategory::Knowledge);
    // Never auto-loaded in any phase, however clear the request.
    for phase in [
        Phase::Planning,
        Phase::Generation,
        Phase::Validation,
        Phase::Maintenance,
    ] {
        for prompt in [
            "make this responsive",
            "fix the responsive bug: the layout breaks on mobile",
            "design a responsive landing page",
        ] {
            let context = resolve_skills(phase, prompt, &ResolveOptions::default());
            assert!(
                context
                    .skills
                    .iter()
                    .all(|loaded| loaded.meta.name != "make-responsive"),
                "make-responsive auto-loaded for {phase:?} / {prompt:?}"
            );
        }
    }
    // The topic serves it on both surfaces.
    for surface in [PromptSurface::InApp, PromptSurface::Mcp] {
        let text = guideline_for_surface("responsive", surface).expect("responsive topic");
        assert!(text.contains("Fixing a layout that breaks at some width"));
    }
    for required in [
        "Duplicate the frame",
        "restore it before you finish",
        "`snapshot_layout`",
        "`clipped` or `collapsed`",
        "`scrollWidth` exceeds its `clientWidth`",
        "only when you can open the page",
        "`breakpoint` of `minWidth` / `maxWidth`",
        "the widths you did not check",
    ] {
        let flat = skill.content.replace('\n', " ");
        assert!(
            flat.contains(required) || skill.content.contains(required),
            "lacks {required:?}"
        );
    }
    // In-app text never names a tool the loop lacks.
    assert!(!skill.content.contains("finalize_design"));
}
