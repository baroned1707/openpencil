//! Merge the document-level fields: everything on a `PenDocument` except the
//! node tree and the pages.

use jian_ops_schema::PenDocument;

use super::report::MergeReport;
use super::three_way::{merge_optional_map, pick_value};

/// Merge the non-tree fields of three documents whose `children` and `pages`
/// were already detached. `themes` and `variables` merge per key; every other
/// field is a three-way pick, MINE on a clash. The result has empty
/// `children` and no `pages`; the caller fills them.
///
/// Both sides are destructured without `..` so a field added to the schema
/// fails to compile here instead of being silently dropped.
pub(crate) fn merge_doc_fields(
    base: PenDocument,
    mine: PenDocument,
    theirs: PenDocument,
    report: &mut MergeReport,
) -> PenDocument {
    let PenDocument {
        version: base_version,
        name: base_name,
        format_version: base_format_version,
        responsive: base_responsive,
        id: base_id,
        app: base_app,
        routes: base_routes,
        state: base_state,
        lifecycle: base_lifecycle,
        logic_modules: base_logic_modules,
        design_md: base_design_md,
        conversion: base_conversion,
        motion: base_motion,
        comments: base_comments,
        themes: base_themes,
        variables: base_variables,
        pages: _,
        children: _,
    } = base;
    let PenDocument {
        version,
        name,
        format_version,
        responsive,
        id,
        app,
        routes,
        state,
        lifecycle,
        logic_modules,
        design_md,
        conversion,
        motion,
        comments,
        themes: mine_themes,
        variables: mine_variables,
        pages: _,
        children: _,
    } = mine;
    let PenDocument {
        version: theirs_version,
        name: theirs_name,
        format_version: theirs_format_version,
        responsive: theirs_responsive,
        id: theirs_id,
        app: theirs_app,
        routes: theirs_routes,
        state: theirs_state,
        lifecycle: theirs_lifecycle,
        logic_modules: theirs_logic_modules,
        design_md: theirs_design_md,
        conversion: theirs_conversion,
        motion: theirs_motion,
        comments: theirs_comments,
        themes: theirs_themes,
        variables: theirs_variables,
        pages: _,
        children: _,
    } = theirs;

    let themes = merge_optional_map(base_themes, mine_themes, theirs_themes, report);
    let variables = merge_optional_map(base_variables, mine_variables, theirs_variables, report);

    PenDocument {
        // THEIRS' buffer wins an agreement: the thumbnail seed of a loaded
        // document is keyed by this string's allocation.
        version: pick_value(Some(&base_version), version, theirs_version, report),
        name: pick_value(Some(&base_name), name, theirs_name, report),
        themes,
        variables,
        pages: None,
        children: Vec::new(),
        format_version: pick_value(
            Some(&base_format_version),
            format_version,
            theirs_format_version,
            report,
        ),
        responsive: pick_value(
            Some(&base_responsive),
            responsive,
            theirs_responsive,
            report,
        ),
        id: pick_value(Some(&base_id), id, theirs_id, report),
        app: pick_value(Some(&base_app), app, theirs_app, report),
        routes: pick_value(Some(&base_routes), routes, theirs_routes, report),
        state: pick_value(Some(&base_state), state, theirs_state, report),
        lifecycle: pick_value(Some(&base_lifecycle), lifecycle, theirs_lifecycle, report),
        logic_modules: pick_value(
            Some(&base_logic_modules),
            logic_modules,
            theirs_logic_modules,
            report,
        ),
        design_md: pick_value(Some(&base_design_md), design_md, theirs_design_md, report),
        conversion: pick_value(
            Some(&base_conversion),
            conversion,
            theirs_conversion,
            report,
        ),
        motion: pick_value(Some(&base_motion), motion, theirs_motion, report),
        comments: pick_value(Some(&base_comments), comments, theirs_comments, report),
    }
}
