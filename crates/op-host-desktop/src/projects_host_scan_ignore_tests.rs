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
fn any_negation_disables_the_whole_file() {
    let rules = RootIgnore::parse("keep-out/\n!keep-out/designs\n");
    assert!(rules.is_empty());
    assert!(!rules.skips("keep-out", "keep-out"));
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
