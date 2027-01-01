// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_lower_kotlin::class_init::class_init_parts;
use vlie_syntax_kind::SyntaxKind;
use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin};

/// The trimmed text of each part of the first class or object literal in
/// `src`.
fn parts(src: &str) -> Vec<String> {
    let parse = parse_kotlin(src, ParseMode::Full);
    let class = parse
        .tree()
        .syntax()
        .descendants()
        .find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_LITERAL
            )
        })
        .expect("a class");
    class_init_parts(&class)
        .iter()
        .map(|part| part.text().to_string().trim().to_owned())
        .collect()
}

/// REQ-6891: the parts run in the order they are listed.
#[test]
fn every_part_is_listed_in_the_order_it_runs() {
    assert_eq!(
        parts(
            "class C(a: Int, b: Int = 0) : Base(a), I by b, J {\n  val a: Int = 1\n  init { }\n  val b: Int\n  init { a }\n}"
        ),
        [
            "b: Int = 0",
            "Base(a)",
            "I by b",
            "val a: Int = 1",
            "init { }",
            "val b: Int",
            "init { a }"
        ]
    );
}

#[test]
fn a_delegated_property_gets_its_value() {
    assert_eq!(
        parts("class C {\n  val a: Int by lazy { 1 }\n}"),
        ["val a: Int by lazy { 1 }"]
    );
}

/// `val x get() = 1` has no backing field, and an abstract or `lateinit`
/// property gets no value either.
#[test]
fn a_property_without_a_value_is_not_a_part() {
    assert!(
        parts("abstract class C {\n  val x: Int get() = 1\n  abstract val y: Int\n  lateinit var z: String\n}")
            .is_empty()
    );
}

#[test]
fn methods_and_secondary_constructors_are_not_parts() {
    assert_eq!(
        parts("class C {\n  fun m() {}\n  val a: Int = 1\n  constructor()\n}"),
        ["val a: Int = 1"]
    );
}

/// The creating expression evaluates an object literal's superclass
/// arguments, not its initialization.
#[test]
fn an_object_literals_superclass_arguments_are_not_a_part() {
    assert_eq!(
        parts("val o = object : Base(1), I by d { val a = 1 }"),
        ["I by d", "val a = 1"]
    );
}
