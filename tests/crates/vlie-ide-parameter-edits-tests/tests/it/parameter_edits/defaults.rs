// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_syntax_kind::SyntaxKind;

#[test]
fn move_default_with_named_and_positional_calls() {
    let source = "fun f(a: Int, b: String = \"x\") {}\nfun g() { f(1); f(a = 2); f(3, \"z\") }";
    let after = applied("a.kt", source, "a: Int", RIGHT).unwrap();
    assert_eq!(
        after,
        "fun f(b: String = \"x\", a: Int) {}\nfun g() { f(a = 1); f(a = 2); f(\"z\", 3) }"
    );
    no_new_diagnostics(source, &after);
}

#[test]
fn move_and_remove_from_java_overloads() {
    let source = "@JvmOverloads fun f(a: Int, b: String = \"x\") {}\n// file: U.java\nclass U { void g() { AKt.f(1); AKt.f(2, \"y\"); } }";
    let after = applied("a.kt", source, "a: Int", RIGHT).unwrap();
    assert_eq!(
        after,
        "@JvmOverloads fun f(b: String = \"x\", a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(1); AKt.f(\"y\", 2); } }"
    );
    no_new_diagnostics(source, &after);
    let after = applied("a.kt", source, "b: String", REMOVE).unwrap();
    assert_eq!(
        after,
        "@JvmOverloads fun f(a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(1); AKt.f(2); } }"
    );
    no_new_diagnostics(source, &after);
}

pub fn added(source: &str, parameter: &str) -> Result<String, TransactionError> {
    added_at("a.kt", source, None, parameter)
}

pub fn added_at(
    name: &str,
    source: &str,
    index: Option<usize>,
    parameter: &str,
) -> Result<String, TransactionError> {
    let writer = workspace(name, source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let at = file.content(db).find("f(").unwrap();
    let symbol = vlie_ide_symbol_queries::navigation::symbol_at(
        db,
        file,
        rowan::TextSize::try_from(at).unwrap(),
    )
    .unwrap();
    let function = SymbolId::of(db, &symbol).unwrap();
    let location = vlie_ide_symbol_queries::navigation::def_location(db, &symbol).unwrap();
    let node =
        vlie_ide_symbol_queries::navigation::declaration_node(db, location.file, location.ast_id)
            .unwrap();
    let list = node
        .children()
        .find(|child| {
            matches!(
                child.kind(),
                SyntaxKind::PARAM_LIST | SyntaxKind::KT_PARAM_LIST
            )
        })
        .unwrap();
    let parameter_count = list
        .children()
        .filter(|child| {
            matches!(child.kind(), SyntaxKind::PARAM | SyntaxKind::KT_PARAM)
                && !vlie_item_tree::decl_syntax::is_receiver_parameter(child)
        })
        .count();
    let edit = add_default_parameter(
        db,
        file,
        &function,
        index.unwrap_or(parameter_count),
        parameter,
    )?;
    Ok(edited(&writer, &edit))
}

/// Compare the diagnostics of the two languages after applying the edits.
pub fn no_new_diagnostics(before: &str, after: &str) {
    let diagnostics = |source: &str| {
        let writer = workspace("a.kt", source);
        let db = writer.test_db().db();
        let mut findings = Vec::new();
        for index in 0..writer.files().len() {
            let file = writer.source_file(index);
            let report = vlie_analysis::compute_file_diagnostics(
                db,
                file,
                vlie_salsa::AvailabilityLevel::FullSemantic,
            );
            assert!(!report.partial);
            findings.extend(
                report
                    .diagnostics
                    .iter()
                    .map(|diagnostic| (index, diagnostic.code(), diagnostic.args.to_vec())),
            );
        }
        findings
    };
    let mut before = diagnostics(before);
    for finding in diagnostics(after) {
        let index = before
            .iter()
            .position(|old| *old == finding)
            .unwrap_or_else(|| panic!("new diagnostic: {finding:?}\n{after}"));
        before.swap_remove(index);
    }
}

#[test]
fn append_default_keeps_kotlin_and_updates_java() {
    for annotation in ["", "@JvmOverloads "] {
        let source = format!(
            "{annotation}fun f(a: Int): Int = a\nfun g() {{ f(1); f(a = 2) }}\n// file: U.java\nclass U {{ int g() {{ return AKt.f(3); }} }}"
        );
        let expected = source.replace("a: Int)", "a: Int, b: Int = 7)");
        let expected = if annotation.is_empty() {
            expected.replace("AKt.f(3)", "AKt.f(3, 7)")
        } else {
            expected
        };
        let after = added(&source, "b: Int = 7").unwrap();
        assert_eq!(after, expected);
        no_new_diagnostics(&source, &after);
    }
}

#[test]
fn append_nonconstant_default_requires_an_overload_for_java() {
    let source =
        "fun f(a: Int) {}\nfun n() = 1\n// file: U.java\nclass U { void g() { AKt.f(3); } }";
    assert_eq!(
        added(source, "b: Int = n()"),
        Err(TransactionError::Refused(Refusal::DefaultValue))
    );
    let source = format!("@JvmOverloads {source}");
    let after = added(&source, "b: Int = n()").unwrap();
    assert_eq!(after, source.replace("a: Int)", "a: Int, b: Int = n())"));
    no_new_diagnostics(&source, &after);
}

#[test]
fn java_defaults_are_evaluated_in_the_kotlin_declaration_scope() {
    let source = "private const val BASE = 6\nfun f(a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(3); } }";
    for (parameter, value) in [
        ("b: Int = BASE + 1", "7"),
        ("b: Byte = 7", "(byte) 7"),
        ("b: Boolean = true", "true"),
        ("b: Short = 12", "(short) 12"),
        ("b: Char = 'a'", "'a'"),
        ("b: Float = 0.1f", "0.1f"),
        ("b: Double = 1.5", "1.5d"),
        ("b: Float = Float.NaN", "(0.0f / 0.0f)"),
        ("b: Double = Double.POSITIVE_INFINITY", "(1.0d / 0.0d)"),
        ("b: Double = Double.NEGATIVE_INFINITY", "(-1.0d / 0.0d)"),
        ("b: Long = BASE.toLong()", "6L"),
        ("b: String = \"\\$name\"", "\"$name\""),
        ("b: String? = null", "null"),
    ] {
        let after = added(source, parameter).unwrap_or_else(|error| panic!("{parameter}: {error}"));
        assert_eq!(
            after,
            source
                .replace("a: Int)", &format!("a: Int, {parameter})"))
                .replace("AKt.f(3)", &format!("AKt.f(3, {value})"))
        );
        no_new_diagnostics(source, &after);
    }
}

#[test]
fn swapping_two_defaults_materializes_the_newly_required_java_argument() {
    let source = "@JvmOverloads fun f(a: Int = 1, b: Int = 2) {}\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(3); AKt.f(4, 5); } }";
    let after = applied("a.kt", source, "a: Int", RIGHT).unwrap();
    assert_eq!(
        after,
        "@JvmOverloads fun f(b: Int = 2, a: Int = 1) {}\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(2, 3); AKt.f(5, 4); } }"
    );
    no_new_diagnostics(source, &after);
}

#[test]
fn inserting_between_defaults_updates_java_when_the_old_overload_disappears() {
    let source = "@JvmOverloads fun f(a: Int = 1, b: Int = 2) {}\nfun g() { f(a = 3, b = 4) }\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(3); AKt.f(4, 5); } }";
    let after = added_at("a.kt", source, Some(1), "c: Int = 7").unwrap();
    assert_eq!(
        after,
        "@JvmOverloads fun f(a: Int = 1, c: Int = 7, b: Int = 2) {}\nfun g() { f(a = 3, b = 4) }\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(3); AKt.f(4, 7, 5); } }"
    );
    no_new_diagnostics(source, &after);
}

#[test]
fn a_new_generated_signature_must_not_collide_with_another_function() {
    refused(
        "a.kt",
        "@JvmOverloads fun f(a: Int = 1, b: String = \"x\") {}\nfun f(b: String) {}",
        "a: Int",
        RIGHT,
        &Refusal::SignatureTaken,
    );
}

#[test]
fn omitted_defaults_keep_their_evaluation() {
    refused(
        "a.kt",
        "fun n() = 1\nfun f(a: Int = n()) {}\nfun g() { f() }",
        "a: Int",
        REMOVE,
        &Refusal::DefaultEffect,
    );
    refused(
        "a.kt",
        "fun n() = 1\nfun f(a: Int = n(), b: Int = n()) {}\nfun g() { f() }",
        "a: Int",
        RIGHT,
        &Refusal::EvaluationOrder,
    );
    assert!(
        !titles("a.kt", "fun f(a: Int, b: Int = a) {}", "a: Int")
            .iter()
            .any(|title| title.ends_with(RIGHT))
    );
}

#[test]
fn java_vararg_overloads_use_the_resolved_parameter_list() {
    let source = "@JvmOverloads fun f(a: Int = 1, vararg b: String) {}\n// file: U.java\nclass U { void g() { AKt.f(\"x\"); AKt.f(2, \"y\"); } }";
    let after = applied("a.kt", source, "a: Int", REMOVE).unwrap();
    assert_eq!(
        after,
        "@JvmOverloads fun f(vararg b: String) {}\n// file: U.java\nclass U { void g() { AKt.f(\"x\"); AKt.f(\"y\"); } }"
    );
    no_new_diagnostics(source, &after);
}

#[test]
fn inserting_a_parameter_cannot_capture_an_existing_reference() {
    for body in ["= a + b", "= \"$b\""] {
        let source = format!("val b = 4\nfun f(a: Int) {body}");
        assert_eq!(
            added(&source, "b: Int = 7"),
            Err(TransactionError::Refused(Refusal::Shadowing)),
        );
    }
}

#[test]
fn moving_an_omitted_default_keeps_type_arguments_before_the_new_parentheses() {
    for (before, after) in [
        (
            "fun f(a: Int = 1, block: () -> Int) {}\nfun g() { f { 2 } }",
            "fun f(block: () -> Int, a: Int = 1) {}\nfun g() { f(block = { 2 }) }",
        ),
        (
            "fun <T> f(a: Int = 1, block: () -> T) {}\nfun g() { f<Int> { 2 } }",
            "fun <T> f(block: () -> T, a: Int = 1) {}\nfun g() { f<Int>(block = { 2 }) }",
        ),
        (
            "fun <T> String.f(a: Int = 1, block: () -> T) {}\nfun g(x: String) { x.f<Int> { 2 } }",
            "fun <T> String.f(block: () -> T, a: Int = 1) {}\nfun g(x: String) { x.f<Int>(block = { 2 }) }",
        ),
    ] {
        let actual = applied("a.kt", before, "a: Int", RIGHT).unwrap();
        assert_eq!(actual, after);
        no_new_diagnostics(before, &actual);
    }
}

#[test]
fn inserting_a_default_preserves_kotlin_argument_mapping() {
    let source = "fun f(a: Int, block: () -> Int) {}\nfun g() { f(1) { 2 } }";
    assert_eq!(
        added_at("a.kt", source, Some(0), "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );
    let after = added_at("a.kt", source, Some(1), "b: Int = 7").unwrap();
    assert_eq!(after, source.replace("a: Int,", "a: Int, b: Int = 7,"));
    no_new_diagnostics(source, &after);
}

#[test]
fn adding_a_parameter_after_java_varargs_is_refused() {
    let source = "fun f(vararg a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(1, 2); } }";
    assert_eq!(
        added(source, "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::Vararg))
    );
}

#[test]
fn java_suspend_call_keeps_the_continuation_after_the_new_default() {
    let source = "suspend fun f(a: Int) {}\n// file: U.java\nclass U { void g(kotlin.coroutines.Continuation<? super kotlin.Unit> c) { AKt.f(1, c); } }";
    let after = added(source, "b: Int = 7").unwrap();
    assert_eq!(
        after,
        source
            .replace("a: Int)", "a: Int, b: Int = 7)")
            .replace("f(1, c)", "f(1, 7, c)")
    );
    no_new_diagnostics(source, &after);
}

#[test]
fn generated_member_and_extension_overloads_keep_java_callers() {
    for source in [
        "class A { @JvmOverloads fun f(a: Int) {} }\n// file: U.java\nclass U { void g(A a) { a.f(1); } }",
        "@JvmOverloads fun String.f(a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(\"x\", 1); } }",
    ] {
        let after = added(source, "b: Int = 7").unwrap();
        assert_eq!(after, source.replace("a: Int)", "a: Int, b: Int = 7)"));
        no_new_diagnostics(source, &after);
    }
}

#[test]
fn a_new_default_must_not_steal_an_existing_overload_call() {
    let source = "fun f(a: Int) {}\nfun f(a: Any, b: Any) {}\nfun g() { f(1, 2) }";
    assert_eq!(
        added(source, "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::OtherOverload(
            "f".into()
        )))
    );
}

#[test]
fn added_type_variables_use_their_jvm_erasure() {
    let source = "class A<T> { fun f(a: Int) {}; fun f(a: Int, b: Any) {} }";
    assert_eq!(
        added(source, "b: T? = null"),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );
}

#[test]
fn invalid_added_parameters_have_matching_refusals() {
    let source = "fun f(a: Int) {}";
    for (parameter, refusal) in [
        ("a: Int = 7", Refusal::DuplicateParameter),
        ("b = 7", Refusal::SyntaxError),
        ("b: Int", Refusal::MissingDefault),
        ("vararg b: Int = 7", Refusal::SyntaxError),
        ("val b: Int = 7", Refusal::SyntaxError),
        ("b: Int = b", Refusal::DefaultDependency),
    ] {
        assert_eq!(
            added(source, parameter),
            Err(TransactionError::Refused(refusal)),
            "{parameter}"
        );
    }
    assert_eq!(
        added_at("a.kt", source, Some(2), "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::ParameterPosition))
    );
    assert_eq!(
        added_at("A.java", "class A { void f(int a) {} }", None, "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::NotKotlin))
    );
}

#[test]
fn added_default_can_steal_a_java_overload_call() {
    let source = "fun f(a: Int) {}\nfun f(a: Any, b: Any) {}\n// file: U.java\nclass U { void g() { AKt.f(1, 2); } }";
    assert_eq!(
        added(source, "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::OtherOverload(
            "f".into()
        )))
    );
}

/// Kotlin rejects a default that reads its own parameter or a later one.
#[test]
fn an_added_default_reads_only_the_parameters_before_it() {
    let source = "class A(val a: Int)\nfun f(a: Int) {}\nfun g() { f(a = 1) }";
    for value in ["a", "\"$a\".length", "run { a }"] {
        assert_eq!(
            added_at("a.kt", source, Some(0), &format!("b: Int = {value}")),
            Err(TransactionError::Refused(Refusal::DefaultDependency)),
            "{value}"
        );
    }
    let after = added_at("a.kt", source, Some(0), "b: Int = A(a = 2).a").unwrap();
    assert_eq!(
        after,
        source.replace("f(a: Int)", "f(b: Int = A(a = 2).a, a: Int)")
    );
    let after = added_at("a.kt", source, Some(1), "b: Int = a").unwrap();
    assert_eq!(after, source.replace("f(a: Int)", "f(a: Int, b: Int = a)"));
}

/// Every name in the type has to resolve where the function is declared.
#[test]
fn an_added_parameter_has_a_type_the_declaration_can_name() {
    let file = |function: &str| {
        format!(
            "package p
import q.Far as Near
{function}
class Box<T>
typealias Name = Box<Int>
typealias Many<X> = Box<Box<X>>
// file: q/Far.kt
package q
class Far
class Hidden"
        )
    };
    let member = file("class Outer<C> {\n    class Nested\n    fun <T> f(a: Int) {}\n}");
    let top_level = file("fun <T> f(a: Int) {}\nclass Outer { class Nested }");
    for ty in [
        "Missing",
        "Box<Missing>",
        "Missing?",
        "(Missing) -> Int",
        "() -> Missing",
        "Hidden",
        "q.Missing",
        "Outer.Missing",
        "Many<Missing>",
        "U",
    ] {
        for source in [&member, &top_level] {
            assert_eq!(
                added_at("a.kt", source, None, &format!("b: {ty} = TODO()")),
                Err(TransactionError::Refused(Refusal::UnrepresentableType)),
                "{ty}"
            );
        }
    }
    for ty in [
        "Int",
        "String?",
        "T",
        "Box<T>",
        "Box<*>",
        "Many<T>",
        "Outer.Nested",
        "Near",
        "q.Hidden",
        "Name",
        "(T, Int) -> Unit",
        "suspend Near.() -> Box<T>?",
    ] {
        for source in [&member, &top_level] {
            let parameter = format!("b: {ty} = TODO()");
            let after = added_at("a.kt", source, None, &parameter);
            let expected = source.replace("f(a: Int)", &format!("f(a: Int, {parameter})"));
            assert_eq!(after, Ok(expected), "{ty}");
        }
    }
    // Only a member sees what its class declares.
    for ty in ["C", "Box<out C>", "Nested"] {
        let parameter = format!("b: {ty} = TODO()");
        assert!(added_at("a.kt", &member, None, &parameter).is_ok(), "{ty}");
        assert_eq!(
            added_at("a.kt", &top_level, None, &parameter),
            Err(TransactionError::Refused(Refusal::UnrepresentableType)),
            "{ty}"
        );
    }
}

#[test]
fn a_default_that_reads_its_neighbor_in_a_string_template_cannot_move_before_it() {
    for template in ["\"$a\"", "\"${a}\""] {
        let source = format!("fun f(a: Int, b: String = {template}) {{}}");
        assert!(
            !titles("a.kt", &source, "a: Int")
                .iter()
                .any(|title| title.ends_with(RIGHT)),
            "{source}"
        );
        let writer = workspace("a.kt", &source);
        let db = writer.test_db().db();
        let file = writer.source_file(0);
        let at = file.content(db).find("fun f").unwrap() + 4;
        let def = vlie_ide_symbol_queries::navigation::symbol_at(
            db,
            file,
            rowan::TextSize::try_from(at).unwrap(),
        )
        .unwrap();
        let function = SymbolId::of(db, &def).unwrap();
        let result = compute_code_action(
            db,
            file,
            &CodeActionData::MoveParameter {
                function,
                name: "a".into(),
                index: 0,
                direction: vlie_ide_edit::code_action_api::MoveDirection::Right,
            },
            &FormatOptions::default(),
        );
        assert_eq!(
            result,
            Err(TransactionError::Refused(Refusal::DefaultDependency)),
            "{source}"
        );
    }
}
