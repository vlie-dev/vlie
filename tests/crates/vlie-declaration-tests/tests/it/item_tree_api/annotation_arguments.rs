// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an item tree keeps of the value each Kotlin annotation argument
//! writes.

use vlie_core::{FileId, Language};
use vlie_item_tree::{AnnotationArgument, Item, extract_item_tree};
use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin};

/// Each fact the item tree keeps of `argument`, as `<fact> <value>`.
fn facts(argument: &AnnotationArgument) -> String {
    let mut facts = Vec::new();
    if let Some(name) = &argument.name {
        facts.push(format!("name {name}"));
    }
    if let Some(path) = &argument.class_literal {
        let path: Vec<_> = path.iter().map(|name| name.as_str()).collect();
        facts.push(format!("class {}", path.join(".")));
    }
    if let Some(path) = &argument.enum_constant {
        let names: Vec<_> = path.iter().map(|name| name.as_str()).collect();
        assert_eq!(argument.enum_entry_name(), path.last());
        facts.push(format!("entry {}", names.join(".")));
    }
    if let Some(boolean) = argument.boolean {
        facts.push(format!("boolean {boolean}"));
    }
    if let Some(number) = &argument.number {
        facts.push(format!("number {number}"));
    }
    if let Some(text) = &argument.string_value {
        facts.push(format!("string {text}"));
    }
    if let Some(elements) = &argument.elements {
        let elements: Vec<_> = elements.iter().map(self::facts).collect();
        facts.push(format!("[{}]", elements.join("; ")));
    }
    if let Some(annotation) = &argument.annotation {
        facts.push(format!("annotation {}", annotation.name));
    }
    facts.join(", ")
}

/// Assert the facts of the arguments of `@A(<arguments>)`.
#[track_caller]
fn assert_arguments(arguments: &str, expected: &[&str]) {
    let source = format!("@A({arguments})\nclass C");
    for mode in [ParseMode::Diet, ParseMode::Full] {
        let parsed = parse_kotlin(&source, mode);
        let root = parsed.tree().syntax().clone();
        let tree = extract_item_tree(FileId::new(0), &root, Language::Kotlin);
        let [Item::Class(class)] = &tree.items[..] else {
            panic!("one class in {source:?}");
        };
        let found: Vec<_> = (class.annotations[0].arguments.iter()).map(facts).collect();
        assert_eq!(found, expected, "{mode:?}: {source}");
    }
}

#[test]
fn an_argument_keeps_the_constant_it_writes() {
    for (value, expected) in [
        ("M::class", "class M"),
        ("a.b.M::class", "class a.b.M"),
        ("`is`::class", "class is"),
        ("ERROR", "entry ERROR"),
        ("Level.ERROR", "entry Level.ERROR"),
        ("a.Level.`is`", "entry a.Level.is"),
        ("true", "boolean true"),
        ("1", "number 1"),
        ("-0x1FL", "number -0x1FL"),
        ("2.5f", "number 2.5f"),
        ("\"text\"", "string text"),
        ("\"a\\nb\"", "string a\nb"),
        ("\"\"\"a\\nb\"\"\"", "string a\\nb"),
        ("B(1)", "annotation B"),
    ] {
        assert_arguments(value, &[expected]);
        assert_arguments(&format!("x = {value}"), &[&format!("name x, {expected}")]);
    }
}

/// kotlinc reads the value inside parentheses.
#[test]
fn parentheses_around_a_value_state_nothing() {
    for (value, expected) in [
        ("(M::class)", "class M"),
        ("((Level.ERROR))", "entry Level.ERROR"),
        ("(((a.Level.ERROR)))", "entry a.Level.ERROR"),
        ("(true)", "boolean true"),
        ("(-1)", "number -1"),
        ("(\"text\")", "string text"),
        ("([M::class])", "[class M]"),
        ("(arrayOf((M::class), N::class))", "[class M; class N]"),
        ("(B(1))", "annotation B"),
        ("x = (1)", "name x, number 1"),
        (
            "level = (DeprecationLevel.HIDDEN)",
            "name level, entry DeprecationLevel.HIDDEN",
        ),
        ("x = *((arrayOf(M::class)))", "name x, [class M]"),
        ("[(M::class), (1)]", "[class M; number 1]"),
    ] {
        assert_arguments(value, &[expected]);
    }
}

#[test]
fn a_value_that_is_no_constant_is_not_guessed() {
    for value in [
        "1 + 2",
        "\"a\" + \"b\"",
        "\"$x\"",
        "\"${x}\"",
        "!true",
        "M::name",
        "::name",
        "f().ERROR",
        "a?.b",
        "if (c) A else B",
    ] {
        assert_arguments(value, &[""]);
    }
}

#[test]
fn an_array_keeps_each_element() {
    for (value, expected) in [
        ("[]", "[]"),
        ("[M::class, N::class]", "[class M; class N]"),
        ("arrayOf(M::class, N::class)", "[class M; class N]"),
        ("kotlin.arrayOf(M::class)", "[class M]"),
        ("intArrayOf(1, 2)", "[number 1; number 2]"),
        ("ubyteArrayOf(1u)", "[number 1u]"),
        (
            "[\"a\", Level.ERROR, true]",
            "[string a; entry Level.ERROR; boolean true]",
        ),
        ("[[1], [2]]", "[[number 1]; [number 2]]"),
        ("[1 + 2, 3]", "[; number 3]"),
        ("x = [M::class]", "name x, [class M]"),
        ("x = arrayOf(M::class)", "name x, [class M]"),
    ] {
        assert_arguments(value, &[expected]);
    }
    // Another function that is given the elements makes no array.
    assert_arguments("listOf(1)", &["annotation listOf"]);
}

/// kotlinc gives a `vararg` parameter the elements of a spread array.
#[test]
fn a_spread_argument_keeps_the_array_it_spreads() {
    for (arguments, expected) in [
        ("*[M::class]", &["[class M]"][..]),
        ("*arrayOf(M::class)", &["[class M]"]),
        ("*kotlin.arrayOf(M::class)", &["[class M]"]),
        ("*([M::class])", &["[class M]"]),
        ("x = *[M::class]", &["name x, [class M]"]),
        ("x = *arrayOf(M::class)", &["name x, [class M]"]),
        ("*[\"a\", \"b\"]", &["[string a; string b]"]),
        ("*intArrayOf(1, -2)", &["[number 1; number -2]"]),
        (
            "*[Level.ERROR, true]",
            &["[entry Level.ERROR; boolean true]"],
        ),
        (
            "M::class, *[N::class], O::class",
            &["class M", "[class N]", "class O"],
        ),
        ("*NAMES", &["entry NAMES"]),
    ] {
        assert_arguments(arguments, expected);
    }
}

/// Only an argument can be spread, so kotlinc reads no value from a `*`
/// within a literal.
#[test]
fn a_spread_within_a_literal_has_no_value() {
    assert_arguments("[*[M::class], 1]", &["[; number 1]"]);
    assert_arguments("x = [1, *[M::class]]", &["name x, [number 1; ]"]);
}

/// The label of an argument without a value is not its value.
#[test]
fn an_unfinished_argument_has_no_value() {
    assert_arguments("x = ", &["name x"]);
    assert_arguments("x = *", &["name x"]);
    assert_arguments("x = ()", &["name x"]);
}
