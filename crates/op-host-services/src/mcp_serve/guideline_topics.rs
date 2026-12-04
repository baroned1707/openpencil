//! The `get_guidelines` topic list an MCP client sees.
//!
//! The `get_guidelines` schema in `TOOL_SCHEMAS` is shared with the in-app
//! design agent, so its `topic` enum lists only the topics that agent can read.
//! An MCP client can read more (`research`, which needs web tools the in-app
//! agent lacks), so every schema this host sends to an MCP client goes through
//! [`mcp_schema`], which swaps in the MCP topic list from the one canonical
//! table (`op_ai_skills::guideline_topics_for`).

use std::borrow::Cow;

use op_ai_skills::{guideline_topics_for, PromptSurface};

use super::tool_profile::schema_name;

/// `"enum":["web-app",...]` exactly as it appears in a catalog entry.
fn enum_text(surface: PromptSurface) -> String {
    let names: Vec<String> = guideline_topics_for(surface)
        .iter()
        .map(|topic| format!("\"{topic}\""))
        .collect();
    format!(r#""enum":[{}]"#, names.join(","))
}

/// The catalog entry as an MCP client should see it: for `get_guidelines` the
/// `topic` enum lists every MCP topic, every other entry is returned as is.
/// Computed from the entry it is given, so there is no shared state to go
/// stale if a second `get_guidelines`-shaped schema ever appears.
pub(super) fn mcp_schema(schema: &'static str) -> Cow<'static, str> {
    if schema_name(schema).as_deref() != Some("get_guidelines") {
        return Cow::Borrowed(schema);
    }
    let patched = schema.replacen(
        &enum_text(PromptSurface::InApp),
        &enum_text(PromptSurface::Mcp),
        1,
    );
    debug_assert_ne!(
        patched, schema,
        "the get_guidelines topic enum no longer matches the in-app topic list"
    );
    Cow::Owned(patched)
}

/// [`mcp_schema`] for a catalog that must hold `'static` strings: a patched
/// entry is leaked once (the catalogs that call this are each built once).
pub(super) fn mcp_schema_static(schema: &'static str) -> &'static str {
    match mcp_schema(schema) {
        Cow::Borrowed(unchanged) => unchanged,
        Cow::Owned(patched) => Box::leak(patched.into_boxed_str()),
    }
}

#[cfg(test)]
#[path = "guideline_topics_tests.rs"]
mod tests;
