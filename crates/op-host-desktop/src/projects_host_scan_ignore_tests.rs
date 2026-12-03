//! The `.gitignore` subset: which lines become rules and which are refused.

use super::*;

#[test]
fn plain_names_match_at_any_depth_and_paths_only_at_the_root() {
    let rules = RootIgnore::parse("jadx-out/\n/spike/out\ngenerated\n");
    assert!(rules.skips("jadx-out", "a/b/jadx-out"));
    assert!(rules.skips("generated", "generated"));
    assert!(rules.skips("out", "spike/out"));
    assert!(!rules.skips("out", "other/spike/out"));
    assert!(!rules.skips("src", "src"));
}

#[test]
fn a_path_with_a_slash_in_the_middle_is_anchored() {
    let rules = RootIgnore::parse("apps/web/cache\n");
    assert!(rules.skips("cache", "apps/web/cache"));
    assert!(!rules.skips("cache", "cache"));
    assert!(!rules.skips("cache", "x/apps/web/cache"));
}

#[test]
fn globs_comments_and_blank_lines_are_not_rules() {
    let rules = RootIgnore::parse("# comment\n\n*.log\nbuild-*/\n**/tmp\n[ab]/\nname\\ with\n");
    assert!(rules.is_empty());
}

#[test]
fn a_negation_under_a_name_rule_drops_that_rule() {
    let rules = RootIgnore::parse("keep-out/\n!keep-out/designs\n");
    assert!(rules.is_empty());
    assert!(!rules.skips("keep-out", "keep-out"));
}

#[test]
fn rules_no_negation_can_reach_are_kept() {
    let rules = RootIgnore::parse(
        "!.env.example\nios/\n/spike/jadx-out/\n!/apps/mobile/modules/*/ios/\n/spike/apk/\n\
         !/assets/brand/ios/\n/apps/mobile/e2e/runs/\n",
    );
    assert!(rules.skips("jadx-out", "spike/jadx-out"));
    assert!(rules.skips("apk", "spike/apk"));
    assert!(rules.skips("runs", "apps/mobile/e2e/runs"));
    // `ios/` is re-included under two places, so it is not applied anywhere.
    assert!(!rules.skips("ios", "ios"));
    assert!(!rules.skips("ios", "apps/mobile/modules/camera/ios"));
    assert!(!rules.skips("modules", "apps/mobile/modules"));
}

#[test]
fn an_anchored_rule_a_negation_reaches_is_dropped() {
    let rules = RootIgnore::parse("/spike/out/\n!/spike/out/keep/\n");
    assert!(!rules.skips("out", "spike/out"));
    assert!(rules.is_empty());
}

#[test]
fn a_rule_below_or_above_a_negated_path_is_dropped_but_a_sibling_is_kept() {
    let rules = RootIgnore::parse("/a/b/c/\n/a/\n/a/other/\n!/a/b/\n");
    assert!(!rules.skips("c", "a/b/c"));
    assert!(!rules.skips("a", "a"));
    assert!(rules.skips("other", "a/other"));
}

#[test]
fn paths_are_compared_by_segment_not_by_text() {
    let rules = RootIgnore::parse("/spike/out/\n!/spike/outside/keep/\n");
    assert!(rules.skips("out", "spike/out"));
}

#[test]
fn a_negation_with_a_wildcard_first_segment_drops_every_rule() {
    for negation in [
        "!*/keep/",
        "!**/x",
        "!*.keep",
        "!/*/keep/",
        "!",
        "!/",
        "!../x",
    ] {
        let rules = RootIgnore::parse(&format!("/spike/apk/\ngenerated/\n{negation}\n"));
        assert!(rules.is_empty(), "{negation} should drop everything");
    }
}

#[test]
fn a_plain_name_negation_only_touches_rules_naming_that_name() {
    let rules = RootIgnore::parse("generated/\n/spike/apk/\n/lib/generated/\n!generated\n");
    assert!(!rules.skips("generated", "generated"));
    assert!(!rules.skips("generated", "lib/generated"));
    assert!(rules.skips("apk", "spike/apk"));
}

#[test]
fn a_wildcard_negation_can_re_include_a_name_rule_below_its_prefix() {
    // `!/a/*/` re-includes `a/q/x`, which the name rule `x/` ignores.
    let rules = RootIgnore::parse("x/\n/spike/apk/\n!/a/*/\n");
    assert!(!rules.skips("x", "a/q/x"));
    assert!(!rules.skips("x", "x"));
    assert!(rules.skips("apk", "spike/apk"));
    // A later literal segment is compared too, and a wildcard segment that cannot match the name is not.
    let rules = RootIgnore::parse("ios/\nlib/\n!/apps/m*/ios/\n");
    assert!(!rules.skips("ios", "ios"));
    assert!(rules.skips("lib", "lib"));
    let rules = RootIgnore::parse("lib/\nios/\n!/apps/ab*/x\n");
    assert!(rules.skips("lib", "lib"));
    assert!(rules.skips("ios", "ios"));
}

#[test]
fn dot_and_parent_segments_are_refused() {
    let rules = RootIgnore::parse("../outside/\n./\n/\na//b\n");
    assert!(rules.is_empty());
}

#[test]
fn a_missing_or_oversized_file_gives_no_rules() {
    let dir = std::env::temp_dir().join(format!("openpencil-ignore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(RootIgnore::load(&dir).is_empty());
    std::fs::write(dir.join(".gitignore"), "x/\n".repeat(100_000)).unwrap();
    assert!(RootIgnore::load(&dir).is_empty());
    std::fs::write(dir.join(".gitignore"), "x/\n").unwrap();
    assert!(RootIgnore::load(&dir).skips("x", "x"));
    let _ = std::fs::remove_dir_all(&dir);
}
