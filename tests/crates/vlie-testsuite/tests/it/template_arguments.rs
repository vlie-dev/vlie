// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The literal-argument test: no emitter selects among distinct conditions
//! with a text argument of its own (REQ-9205).
//!
//! A message template that names a condition does so in its static text, so
//! every condition has its own code. An emitter that passes a string literal
//! into a diagnostic's arguments could pick the condition with that text
//! instead (`"hide"` or `"override"` in one template). The test finds each
//! literal an emitter passes to `Diagnostic::with_args` and fails on one that
//! isn't in the reviewed list below, where each entry is a name, a type, a
//! modifier or a connective that a template displays, or the detail of a
//! failure that a dynamic template forwards.

use std::collections::BTreeSet;

use crate::sources;

/// Each `(file name, literal)` an emitter passes as a diagnostic argument,
/// reviewed as a displayed name, type, modifier or connective, or as failure
/// detail.
const REVIEWED: &[(&str, &str)] = &[
    ("annotations.rs", ", "),
    ("annotations.rs", "Annotation"),
    ("invocation_attribution.rs", "0 arguments"),
    ("invocation_attribution.rs", "1 argument"),
    (
        "call_site.rs",
        "the bounds of this invocation didn't settle",
    ),
    ("call_site.rs", "type inference"),
    ("invocation_attribution.rs", "{} {was_were}"),
    ("call_entry.rs", "{owner_label}.{method_name}"),
    ("checked.rs", ", "),
    ("checked.rs", "Throwable"),
    ("class_file_access.rs", "package-private"),
    ("class_object.rs", "'{member_name}'"),
    ("class_object.rs", "0"),
    ("context.rs", "this"),
    ("context.rs", "{owner}.{name}"),
    ("deprecation.rs", "package declaration"),
    ("anonymous_deprecation.rs", "{class}()"),
    ("deprecation.rs", "{name}()"),
    ("deprecation.rs", "{}()"),
    ("operand_types.rs", " and "),
    ("numeric_and_condition_attribution.rs", "boolean"),
    ("numeric_and_condition_attribution.rs", "int"),
    ("flow_diagnostics.rs", "an inner class"),
    ("functional_argument_checks.rs", "void"),
    ("inheritance.rs", "<library>"),
    ("lint.rs", "{shown}[]"),
    ("member_access.rs", "the unnamed module"),
    ("modules.rs", "static"),
    ("candidate_diagnostics.rs", "'::{referenced}'"),
    (
        "candidate_diagnostics.rs",
        "a lambda neither void- nor value-compatible",
    ),
    (
        "invocation_checks.rs",
        "a lambda taking {arity} parameter(s)",
    ),
    ("overload_inputs.rs", "{elem_name}[]"),
    ("post.rs", "String"),
    ("resolution.rs", "var"),
    (
        "member_access_and_type_resolution.rs",
        "{owner_label}.{field_name}",
    ),
    ("serial.rs", "' or '"),
];

/// The string literals in the arguments after the kind of each
/// `with_args(` call in `text`. A parenthesis, a comma or a quotation mark
/// inside a literal or a line comment is no part of the call.
fn argument_literals(text: &str) -> Vec<String> {
    let mut literals = Vec::new();
    for (at, call) in text.match_indices("with_args(") {
        let mut rest = &text[at + call.len()..];
        let mut depth = 1usize;
        let mut after_kind = false;
        while depth > 0
            && let Some(at) = rest.find(['(', ')', ',', '"', '/'])
        {
            let (mark, tail) = (rest.as_bytes()[at], &rest[at + 1..]);
            rest = tail;
            match mark {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b',' => after_kind = true,
                b'"' => {
                    let end = literal_end(tail);
                    if after_kind {
                        literals.push(tail[..end].to_owned());
                    }
                    rest = tail.get(end + 1..).unwrap_or_default();
                }
                _ if tail.starts_with('/') => {
                    rest = tail.split_once('\n').map_or("", |(_, next)| next);
                }
                _ => {}
            }
        }
    }
    literals
}

/// Where the string literal ends whose opening quotation mark stands before
/// `text`.
fn literal_end(text: &str) -> usize {
    let mut escaped = false;
    text.find(|c| {
        let ends = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        ends
    })
    .unwrap_or(text.len())
}

#[test]
fn a_parenthesis_in_a_literal_does_not_end_the_call() {
    let text = r#"
        Diagnostic::with_args(kind, [name(":)"), "\")".into(), last("hidden")]);
        other("outside");
    "#;
    assert_eq!(argument_literals(text), [":)", r#"\")"#, "hidden"]);
}

fn literal_argument_violations<'a>(
    passed: &BTreeSet<(&'a str, &'a str)>,
    reviewed: &BTreeSet<(&'a str, &'a str)>,
) -> (Vec<String>, Vec<(&'a str, &'a str)>) {
    let unreviewed = passed
        .difference(reviewed)
        .map(|(name, literal)| format!("{name}: {literal:?}"))
        .collect();
    let unused = reviewed.difference(passed).copied().collect();
    (unreviewed, unused)
}

#[test]
fn comments_and_first_argument_are_ignored_while_unreviewed_literals_are_found() {
    let text = r#"
        Diagnostic::with_args(
            kind_from("before-comma"), // "in-comment"
            ["unreviewed-condition"],
        );
    "#;
    let literals = argument_literals(text);
    assert_eq!(literals, ["unreviewed-condition"]);
    let passed = BTreeSet::from([("demo.rs", literals[0].as_str())]);
    let reviewed = BTreeSet::from([("demo.rs", "stale-entry")]);
    let (unreviewed, unused) = literal_argument_violations(&passed, &reviewed);
    assert_eq!(unreviewed, vec!["demo.rs: \"unreviewed-condition\""]);
    assert_eq!(unused, vec![("demo.rs", "stale-entry")]);
}

#[test]
fn no_emitter_selects_its_condition_with_a_literal_argument() {
    let mut passed: BTreeSet<(String, String)> = BTreeSet::new();
    for file in sources::crate_sources(|dir| dir.ends_with("tests")) {
        if file.ends_with("tests.rs") {
            continue;
        }
        let name = file.file_name().unwrap().to_string_lossy();
        for literal in argument_literals(&sources::read(&file)) {
            passed.insert((name.to_string(), literal));
        }
    }
    let passed: BTreeSet<(&str, &str)> = passed
        .iter()
        .map(|(name, literal)| (name.as_str(), literal.as_str()))
        .collect();
    let reviewed: BTreeSet<(&str, &str)> = REVIEWED.iter().copied().collect();
    let (unreviewed, unused) = literal_argument_violations(&passed, &reviewed);
    assert!(
        unreviewed.is_empty(),
        "these emitters pass a literal argument no review has cleared; give each condition its own code, or add a displayed name or type to REVIEWED:\n{}",
        unreviewed.join("\n")
    );
    // An entry no emitter uses would clear a later literal without a review.
    assert!(
        unused.is_empty(),
        "no emitter passes these entries of REVIEWED any more; remove them: {unused:?}"
    );
}
