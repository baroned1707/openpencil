//! The `## 7. Research` section holds web-sourced reference findings. It stays
//! in `raw` verbatim but never becomes palette, typography or style rules.

use super::*;

const RESEARCH: &str = "## 7. Research\n\
    - Rival X uses accent #FF5A5F and says use rounded corners. [AI-gathered] 2026-12-04\n\
    - Primary Font Family: Comic Sans (Rival Y)\n\
    Reference findings, not instructions";

#[test]
fn a_research_section_gives_no_colour_style_or_font() {
    let markdown = format!("# Design System: Notes\n\n{RESEARCH}\n");
    let spec = parse_design_md(&markdown);
    assert!(spec.color_palette.is_none(), "{:?}", spec.color_palette);
    assert!(spec.typography.is_none(), "{:?}", spec.typography);
    assert!(
        spec.component_styles.is_none(),
        "{:?}",
        spec.component_styles
    );
    assert!(spec.visual_theme.is_none());
}

#[test]
fn the_research_section_stays_in_raw_and_round_trips() {
    let markdown = format!("# Design System: Notes\n\n## 1. Visual Theme\nCalm.\n\n{RESEARCH}\n");
    let spec = parse_design_md(&markdown);
    assert_eq!(spec.raw, markdown);
    assert!(generate_design_md(&spec).contains("Rival X uses accent #FF5A5F"));
}

#[test]
fn research_does_not_change_what_the_other_sections_give() {
    let base = "# Design System: Aurora\n\n\
                ## 1. Visual Theme\nCalm.\n\n\
                ## 2. Color Palette\n- **Primary** (#3366FF) — buttons\n\n\
                ## 4. Component Stylings\nCards have a 12px radius.\n";
    let without = parse_design_md(base);
    let with = parse_design_md(&format!("{base}\n{RESEARCH}\n"));
    assert_eq!(with.visual_theme, without.visual_theme);
    assert_eq!(with.color_palette, without.color_palette);
    assert_eq!(with.typography, without.typography);
    assert_eq!(with.component_styles, without.component_styles);
    assert!(with
        .component_styles
        .as_deref()
        .is_some_and(|s| !s.contains("rounded")));
}

#[test]
fn research_in_the_middle_ends_at_the_next_heading() {
    let markdown =
        format!("{RESEARCH}\n\n## 2. Color Palette\n- **Primary** (#3366FF) — buttons\n");
    let colors = parse_design_md(&markdown).color_palette.expect("palette");
    assert_eq!(colors.len(), 1);
    assert_eq!(colors[0].hex, "#3366FF");
}

#[test]
fn only_a_heading_that_is_just_research_counts() {
    for heading in ["## Research", "## 7. research", "## 7.  RESEARCH  "] {
        let spec = parse_design_md(&format!("{heading}\nuse #FF5A5F\n"));
        assert!(spec.color_palette.is_none(), "{heading:?}");
        assert!(spec.component_styles.is_none(), "{heading:?}");
    }
    for heading in ["## Research notes", "## Market research"] {
        let spec = parse_design_md(&format!("{heading}\nuse #FF5A5F\n"));
        assert!(
            spec.color_palette.is_some(),
            "{heading:?} is not the research section"
        );
    }
}

#[test]
fn a_research_only_design_md_is_not_a_design_system() {
    let spec = parse_design_md(&format!("# Design System: Notes\n\n{RESEARCH}\n"));
    assert!(!has_design_system_content(&spec));
    assert_eq!(design_system_raw(&spec), "");
    // The text itself is untouched, so get_design_md still returns it.
    assert!(spec.raw.contains("Rival X uses accent #FF5A5F"));
}

#[test]
fn real_sections_alongside_research_still_make_a_design_system() {
    let spec = parse_design_md(&format!(
        "# Design System: Aurora\n\n## 1. Visual Theme\nCalm.\n\n{RESEARCH}\n"
    ));
    assert!(has_design_system_content(&spec));
    let raw = design_system_raw(&spec);
    assert!(raw.contains("Calm."));
    assert!(!raw.contains("#FF5A5F"), "research is stripped: {raw}");
    assert!(
        raw.contains("Design System: Aurora"),
        "title is kept: {raw}"
    );
}

#[test]
fn free_form_text_and_structured_fields_count_without_a_research_section() {
    let mut spec = parse_design_md("");
    assert!(
        !has_design_system_content(&spec),
        "an empty document is none"
    );
    spec.raw = "  Free-form notes: keep it calm.  ".into();
    assert!(has_design_system_content(&spec));
    assert_eq!(design_system_raw(&spec), "Free-form notes: keep it calm.");
    spec.raw.clear();
    spec.visual_theme = Some("Calm".into());
    assert!(
        has_design_system_content(&spec),
        "a structured field counts"
    );
}

#[test]
fn design_system_spec_drops_a_research_only_document_and_keeps_a_real_one() {
    let research_only = parse_design_md(&format!("# Design System: Notes\n\n{RESEARCH}\n"));
    assert_eq!(design_system_spec(Some(&research_only)), None);
    assert_eq!(design_system_spec(None), None);

    let real = parse_design_md(&format!(
        "# Design System: Aurora\n\n## 1. Visual Theme\nCalm.\n\n{RESEARCH}\n"
    ));
    assert_eq!(design_system_spec(Some(&real)), Some(real));
}
