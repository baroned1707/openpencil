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
