//! The `variableIssues` scan: fill / stroke colour references that do not
//! resolve to a valid colour for the current theme.

use std::collections::{BTreeMap, BTreeSet};

use jian_ops_schema::node::PenNode;
use jian_ops_schema::variable::VariableDefinition;

use crate::design_agent_diagnostics::label;

/// At most this many lines are reported per call.
const LIMIT: usize = 8;

/// Report the unresolved `$ref` colours of `node`'s own fill and stroke.
///
/// `node_value` is the node serialised (with or without its descendants: only
/// its `fill` and `stroke` keys are read), so the caller serialises a whole
/// tree once instead of once per node.
pub(crate) fn scan_variable_refs(
    node: &PenNode,
    node_value: &serde_json::Value,
    variables: Option<&BTreeMap<String, VariableDefinition>>,
    theme: &BTreeMap<String, String>,
    out: &mut Vec<String>,
) {
    if out.len() >= LIMIT {
        return;
    }
    let mut refs = BTreeSet::new();
    for key in ["fill", "stroke"] {
        if let Some(value) = node_value.get(key) {
            collect_ref_strings(value, &mut refs);
        }
    }
    for reference in refs {
        if !reference.starts_with('$') {
            continue;
        }
        let valid_color =
            op_editor_core::variables_resolve::resolve_color_ref(&reference, variables, theme)
                .is_some_and(|color| op_editor_core::parse_hex_rgb(&color).is_some());
        if valid_color {
            continue;
        }
        out.push(format!(
            "{}: variable reference {} does not resolve to a valid color for the current theme. Keep the node unchanged, then replace the reference with an existing semantic color token or an explicit value after checking the intended contrast.",
            label(node), reference
        ));
        if out.len() >= LIMIT {
            break;
        }
    }
}

fn collect_ref_strings(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(value) if value.starts_with('$') => {
            out.insert(value.clone());
        }
        serde_json::Value::Array(values) => {
            for value in values {
                collect_ref_strings(value, out);
            }
        }
        serde_json::Value::Object(values) => {
            for value in values.values() {
                collect_ref_strings(value, out);
            }
        }
        _ => {}
    }
}
