//! React inline-style spelling of the shared geometry declarations.
//!
//! `codegen_html_flow` decides the position, size and flex declarations of
//! an element as `name:value` pairs; the HTML target joins them with `;`.
//! This module writes the same pairs as the entries of a JSX style object,
//! so the React target flows auto-layout containers exactly like HTML does.

/// `position:absolute;left:4px` -> `position: 'absolute', left: 4`.
///
/// Names become camelCase. A bare pixel length becomes a number (React
/// adds `px` to numbers for these properties); every other value stays a
/// string, so `flex:1 1 0%` and `padding:4px 12px` read the same in the
/// browser.
pub(super) fn style_entries(declarations: &[String]) -> String {
    declarations
        .iter()
        .map(|declaration| entry(declaration))
        .collect::<Vec<_>>()
        .join(", ")
}

fn entry(declaration: &str) -> String {
    let (name, value) = declaration
        .split_once(':')
        .expect("a declaration is name:value");
    format!("{}: {}", camel_case(name), value_literal(value))
}

fn camel_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper_next = false;
    for c in name.chars() {
        if c == '-' {
            upper_next = true;
        } else if upper_next {
            out.push(c.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn value_literal(value: &str) -> String {
    let number = value.strip_suffix("px").unwrap_or(value);
    if number.parse::<f64>().is_ok() {
        return number.to_string();
    }
    format!("'{value}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(declarations: &[&str]) -> String {
        style_entries(
            &declarations
                .iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn pixel_lengths_and_bare_numbers_become_numbers() {
        assert_eq!(
            entries(&[
                "left:12px",
                "top:-5px",
                "width:0px",
                "min-width:0",
                "flex-shrink:0"
            ]),
            "left: 12, top: -5, width: 0, minWidth: 0, flexShrink: 0"
        );
        assert_eq!(entries(&["left:1.5px"]), "left: 1.5");
    }

    #[test]
    fn keywords_and_compound_values_stay_strings_with_camel_case_names() {
        assert_eq!(
            entries(&[
                "position:absolute",
                "box-sizing:border-box",
                "flex-direction:column",
                "flex:1 1 0%",
                "padding:4px 12px",
                "align-self:stretch",
            ]),
            "position: 'absolute', boxSizing: 'border-box', flexDirection: 'column', \
             flex: '1 1 0%', padding: '4px 12px', alignSelf: 'stretch'"
        );
    }
}
