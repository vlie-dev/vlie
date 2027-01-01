// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin as run_check;

use vlie_diagnostics::{Diagnostic, DiagnosticKind};

#[test]
fn duplicate_open_detected() {
    let diags = check_kotlin("open open class Foo");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KDuplicateModifier);
}

#[test]
fn no_duplicate_modifiers_ok() {
    let diags = check_kotlin("open class Foo");
    assert!(diags.is_empty());
}

#[test]
fn abstract_final_conflict() {
    let diags = check_kotlin("abstract final class Foo");
    assert_eq!(diags.len(), 2);
    assert!(
        diags
            .iter()
            .all(|d| d.kind == DiagnosticKind::KConflictingModifiers)
    );
}

#[test]
fn abstract_open_not_conflicting() {
    // `abstract open` is redundant but valid Kotlin — compiler emits REDUNDANT_MODIFIER, not error
    let diags = check_kotlin("open abstract class Foo {}");
    assert!(diags.is_empty());
}

#[test]
fn abstract_override_not_conflicting() {
    // `abstract override` is valid and required when re-abstracting a concrete inherited method
    let diags = check_kotlin("abstract class A { abstract override fun f(): String }");
    assert!(diags.is_empty());
}

#[test]
fn public_private_conflict() {
    let diags = check_kotlin("class Foo { public private val x: Int = 1 }");
    assert_eq!(diags.len(), 2);
    assert!(
        diags
            .iter()
            .all(|d| d.kind == DiagnosticKind::KConflictingModifiers)
    );
}

#[test]
fn no_conflict_ok() {
    let diags = check_kotlin("open class Foo");
    assert!(diags.is_empty());
}

#[test]
fn const_on_function_not_applicable() {
    let diags = check_kotlin("const fun f() {}");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KModifierNotApplicable);
}

fn check_kotlin(source: &str) -> Vec<Diagnostic> {
    run_check(source, "KModifierList")
}
