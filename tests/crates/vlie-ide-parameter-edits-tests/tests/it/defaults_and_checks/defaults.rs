// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API tests covering `change_signature::defaults`:
//! parameter parsing, insertion positions, dependency and shadowing rules,
//! type resolution, Java constant evaluation and escaping, `@JvmOverloads`,
//! vararg and trailing-lambda interactions, overload conflicts, multi-file
//! callers, and declaration/stale-symbol refusals.

use smol_str::SmolStr;
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::{Refusal, add_default_parameter};
use vlie_ide_symbol_queries::symbol::SymbolId;

use crate::support::{RIGHT, added_at, applied, edited, symbol_id_at, workspace};

fn add_at_needle(
    name: &str,
    source: &str,
    needle: &str,
    index: usize,
    parameter: &str,
) -> Result<String, TransactionError> {
    let writer = workspace(name, source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let function = symbol_id_at(&writer, needle);
    let tx = add_default_parameter(db, file, &function, index, parameter)?;
    Ok(edited(&writer, &tx))
}

#[test]
fn insert_into_empty_parameter_list_updates_kotlin_and_java() {
    let source = "fun f() {}\nfun g() { f() }\n// file: U.java\nclass U { void g() { AKt.f(); } }";
    let expected = "fun f(a: Int = 1) {}\nfun g() { f() }\n// file: U.java\nclass U { void g() { AKt.f(1); } }";
    assert_eq!(
        added_at("a.kt", source, 0, "a: Int = 1"),
        Ok(expected.to_owned())
    );
}

#[test]
fn insert_at_start_middle_and_end_trims_parameter_source() {
    let source = "fun f(a: Int, b: String) {}\nfun g() { f(a = 1, b = \"x\") }";
    let at_start = added_at("a.kt", source, 0, "  c: Int = 0  ").unwrap();
    assert_eq!(
        at_start,
        "fun f(c: Int = 0, a: Int, b: String) {}\nfun g() { f(a = 1, b = \"x\") }"
    );

    let middle_src = "fun f(a: Int, b: String) {}\nfun g() { f(1, b = \"x\") }";
    let at_middle = added_at("a.kt", middle_src, 1, "c: Int = 0").unwrap();
    assert_eq!(
        at_middle,
        "fun f(a: Int, c: Int = 0, b: String) {}\nfun g() { f(1, b = \"x\") }"
    );

    let end_src = "fun f(a: Int, b: String) {}\nfun g() { f(1, \"x\") }";
    let at_end = added_at("a.kt", end_src, 2, "c: Int = 0").unwrap();
    assert_eq!(
        at_end,
        "fun f(a: Int, b: String, c: Int = 0) {}\nfun g() { f(1, \"x\") }"
    );
}

#[test]
fn insert_before_positional_kotlin_arguments_refuses_argument_mismatch() {
    let single = "fun f(a: Int) {}\nfun g() { f(1) }";
    assert_eq!(
        added_at("a.kt", single, 0, "b: Int = 2"),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );

    let pair = "fun f(a: Int, b: String) {}\nfun g() { f(1, \"x\") }";
    assert_eq!(
        added_at("a.kt", pair, 1, "c: Int = 2"),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );
}

#[test]
fn out_of_bounds_insertion_index_refused() {
    for (source, index) in [
        ("fun f() {}", 1),
        ("fun f(a: Int) {}", 2),
        ("fun f(a: Int, b: Int) {}", 3),
        ("fun f(a: Int, b: Int) {}", 99),
    ] {
        assert_eq!(
            added_at("a.kt", source, index, "c: Int = 1"),
            Err(TransactionError::Refused(Refusal::ParameterPosition)),
            "{source} at {index}"
        );
    }
}

#[test]
fn insert_before_and_after_vararg_in_kotlin_and_java() {
    // Before vararg with no positional arguments or named vararg succeeds.
    let named_vararg = "fun f(vararg a: Int) {}\nfun g() { f(); f(a = intArrayOf(1)) }";
    let before = added_at("a.kt", named_vararg, 0, "b: Int = 0").unwrap();
    assert_eq!(
        before,
        "fun f(b: Int = 0, vararg a: Int) {}\nfun g() { f(); f(a = intArrayOf(1)) }"
    );

    // Before vararg with positional arguments breaks argument mapping.
    let positional_vararg = "fun f(vararg a: Int) {}\nfun g() { f(1, 2) }";
    assert_eq!(
        added_at("a.kt", positional_vararg, 0, "b: Int = 0"),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );

    // After vararg in Kotlin succeeds and can read the vararg array.
    let after = added_at("a.kt", positional_vararg, 1, "b: Int = a.size").unwrap();
    assert_eq!(
        after,
        "fun f(vararg a: Int, b: Int = a.size) {}\nfun g() { f(1, 2) }"
    );

    // After vararg with a Java caller is refused because Java varargs must be last.
    let java_vararg =
        "fun f(vararg a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(1, 2); } }";
    assert_eq!(
        added_at("a.kt", java_vararg, 1, "b: Int = 0"),
        Err(TransactionError::Refused(Refusal::Vararg))
    );

    // Before vararg with a Java caller inserts the default before the vararg arguments.
    let before_java = added_at("a.kt", java_vararg, 0, "b: Int = 0").unwrap();
    assert_eq!(
        before_java,
        "fun f(b: Int = 0, vararg a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(0, 1, 2); } }"
    );
}

#[test]
fn insert_before_and_after_trailing_lambda() {
    let trailing = "fun f(a: Int, block: () -> Int) {}\nfun g() { f(1) { 2 } }";

    // Index 0 shifts `a`, breaking positional `1`.
    assert_eq!(
        added_at("a.kt", trailing, 0, "b: Int = 0"),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );

    // Index 1 keeps `a` at 0 and `block` last so the trailing lambda still maps to `block`.
    let middle = added_at("a.kt", trailing, 1, "b: Int = 0").unwrap();
    assert_eq!(
        middle,
        "fun f(a: Int, b: Int = 0, block: () -> Int) {}\nfun g() { f(1) { 2 } }"
    );

    // Index 2 puts `b` after `block`, so the trailing lambda no longer targets `block`.
    assert_eq!(
        added_at("a.kt", trailing, 2, "b: Int = 0"),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );

    // When the lambda is passed inside parentheses, appending after `block` succeeds.
    let inside = "fun f(a: Int, block: () -> Int) {}\nfun g() { f(1, { 2 }) }";
    let end = added_at("a.kt", inside, 2, "b: Int = 0").unwrap();
    assert_eq!(
        end,
        "fun f(a: Int, block: () -> Int, b: Int = 0) {}\nfun g() { f(1, { 2 }) }"
    );
}

#[test]
fn invalid_parameter_syntax_and_missing_default_refused() {
    let source = "fun f(a: Int) {}";
    for parameter in [
        "",
        "   ",
        "b = 1",
        "b: Int = ",
        "b: Int = 1,",
        "b: Int = 1, c: Int = 2",
        "b: Int = 1)",
        "123: Int = 1",
        "vararg b: Int = 1",
        "val b: Int = 1",
        "var b: Int = 1",
    ] {
        assert_eq!(
            added_at("a.kt", source, 1, parameter),
            Err(TransactionError::Refused(Refusal::SyntaxError)),
            "expected SyntaxError for `{parameter}`"
        );
    }

    assert_eq!(
        added_at("a.kt", source, 1, "b: Int"),
        Err(TransactionError::Refused(Refusal::MissingDefault))
    );
}

#[test]
fn duplicate_parameter_name_including_backtick_escaped_refused() {
    let source = "fun f(a: Int) {}";
    for parameter in ["a: Int = 1", "`a`: Int = 1"] {
        assert_eq!(
            added_at("a.kt", source, 1, parameter),
            Err(TransactionError::Refused(Refusal::DuplicateParameter)),
            "{parameter}"
        );
    }
}

#[test]
fn self_and_later_parameter_references_refused_while_earlier_allowed() {
    let source = "class Box(val a: Int)\nfun f(a: Int) {}\nfun g() { f(a = 1) }";

    // Self-references are always refused.
    for parameter in [
        "b: Int = b",
        "b: Int = b + 1",
        "b: String = \"$b\"",
        "b: String = \"${b}\"",
    ] {
        assert_eq!(
            added_at("a.kt", source, 1, parameter),
            Err(TransactionError::Refused(Refusal::DefaultDependency)),
            "self-ref `{parameter}`"
        );
    }

    // Referencing a parameter positioned at or after the insertion point is refused.
    for parameter in [
        "b: Int = a",
        "b: String = \"$a\"",
        "b: String = \"${a}\"",
        "b: Int = run { a }",
    ] {
        assert_eq!(
            added_at("a.kt", source, 0, parameter),
            Err(TransactionError::Refused(Refusal::DefaultDependency)),
            "later-ref `{parameter}`"
        );
    }

    // Qualified property access and named argument labels do not read the later parameter.
    let qualified = added_at("a.kt", source, 0, "b: Int = Box(a = 2).a").unwrap();
    assert_eq!(
        qualified,
        source.replace("f(a: Int)", "f(b: Int = Box(a = 2).a, a: Int)")
    );

    // Referencing an earlier parameter is allowed.
    let earlier = added_at("a.kt", source, 1, "b: Int = a + 1").unwrap();
    assert_eq!(
        earlier,
        source.replace("f(a: Int)", "f(a: Int, b: Int = a + 1)")
    );
}

#[test]
fn shadowing_body_and_later_defaults_refused_while_earlier_and_qualified_allowed() {
    // Shadowing a top-level reference in the body (direct or in string template).
    for body in ["= a + b", "= \"$b\"", "= \"${b}\""] {
        let source = format!("val b = 4\nfun f(a: Int) {body}");
        assert_eq!(
            added_at("a.kt", &source, 1, "b: Int = 7"),
            Err(TransactionError::Refused(Refusal::Shadowing)),
            "{body}"
        );
    }

    // Shadowing a reference in a later parameter's default value.
    let later_default = "val b = 4\nfun f(c: Int = b) {}";
    assert_eq!(
        added_at("a.kt", later_default, 0, "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::Shadowing))
    );

    // Inserting AFTER a parameter whose default reads `b` does not shadow it.
    let after_default = added_at("a.kt", later_default, 1, "b: Int = 7").unwrap();
    assert_eq!(after_default, "val b = 4\nfun f(c: Int = b, b: Int = 7) {}");

    // Qualified access, safe access, and named-argument labels are not shadowed.
    let non_shadowing = "class Box(val b: Int)\nfun h(b: Int) = b\nfun f(box: Box?) { val x = box?.b; val y = Box(b = 1).b; h(b = 2) }";
    let ok = added_at("a.kt", non_shadowing, 1, "b: Int = 7").unwrap();
    assert_eq!(
        ok,
        non_shadowing.replace("f(box: Box?)", "f(box: Box?, b: Int = 7)")
    );
}

#[test]
fn type_resolution_checks_scope_for_top_level_and_member_functions() {
    let make_workspace = |decl: &str| {
        format!(
            "package p
import q.Remote as Alias
{decl}
class Box<X>
typealias IntBox = Box<Int>
// file: q/Remote.kt
package q
class Remote
class Unimported"
        )
    };
    let member = make_workspace("class Host<C> {\n    class Inner\n    fun <T> f(a: Int) {}\n}");
    let top_level = make_workspace("fun <T> f(a: Int) {}\nclass Host { class Inner }");

    for bad_ty in [
        "NoSuchType",
        "NoSuchType?",
        "Box<NoSuchType>",
        "(NoSuchType) -> Unit",
        "() -> NoSuchType",
        "(NoSuchType)",
        "Unimported",
        "q.NoSuchType",
        "Host.NoSuchType",
        "U",
    ] {
        for source in [&member, &top_level] {
            assert_eq!(
                added_at("a.kt", source, 1, &format!("b: {bad_ty} = TODO()")),
                Err(TransactionError::Refused(Refusal::UnrepresentableType)),
                "expected UnrepresentableType for `{bad_ty}`"
            );
        }
    }

    for good_ty in [
        "Int",
        "String?",
        "T",
        "T & Any",
        "(Int)",
        "Box<T>",
        "Box<*>",
        "Host.Inner",
        "Alias",
        "q.Unimported",
        "IntBox",
        "(T, Int) -> Unit",
    ] {
        for source in [&member, &top_level] {
            let param = format!("b: {good_ty} = TODO()");
            let expected = source.replace("f(a: Int)", &format!("f(a: Int, {param})"));
            assert_eq!(
                added_at("a.kt", source, 1, &param),
                Ok(expected),
                "{good_ty}"
            );
        }
    }

    // Class type parameter and unqualified nested class resolve only on members.
    for member_only in ["C", "Box<out C>", "Inner"] {
        let param = format!("b: {member_only} = TODO()");
        assert!(
            added_at("a.kt", &member, 1, &param).is_ok(),
            "{member_only}"
        );
        assert_eq!(
            added_at("a.kt", &top_level, 1, &param),
            Err(TransactionError::Refused(Refusal::UnrepresentableType)),
            "{member_only}"
        );
    }
}

#[test]
fn java_constant_primitive_and_null_formatting() {
    let source = "private const val BASE = 6\nfun f(a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(3); } }";
    for (param, java_lit) in [
        ("b: Boolean = true", "true"),
        ("b: Boolean = false", "false"),
        ("b: Byte = 7", "(byte) 7"),
        ("b: Byte = -1", "(byte) -1"),
        ("b: Short = 12", "(short) 12"),
        ("b: Short = -5", "(short) -5"),
        ("b: Int = BASE + 1", "7"),
        ("b: Long = BASE.toLong()", "6L"),
        ("b: Float = 0.25f", "0.25f"),
        ("b: Float = Float.NaN", "(0.0f / 0.0f)"),
        ("b: Float = Float.POSITIVE_INFINITY", "(1.0f / 0.0f)"),
        ("b: Float = Float.NEGATIVE_INFINITY", "(-1.0f / 0.0f)"),
        ("b: Double = 1.5", "1.5d"),
        ("b: Double = Double.NaN", "(0.0d / 0.0d)"),
        ("b: Double = Double.POSITIVE_INFINITY", "(1.0d / 0.0d)"),
        ("b: Double = Double.NEGATIVE_INFINITY", "(-1.0d / 0.0d)"),
        ("b: String? = null", "null"),
    ] {
        let actual =
            added_at("a.kt", source, 1, param).unwrap_or_else(|err| panic!("{param}: {err}"));
        let expected = source
            .replace("a: Int)", &format!("a: Int, {param})"))
            .replace("AKt.f(3)", &format!("AKt.f(3, {java_lit})"));
        assert_eq!(actual, expected, "{param}");
    }
}

#[test]
fn java_constant_char_and_string_escaping() {
    let source = "fun f(a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(1); } }";
    for (param, java_lit) in [
        ("b: Char = 'a'", "'a'"),
        ("b: Char = '\\b'", "'\\b'"),
        ("b: Char = '\\t'", "'\\t'"),
        ("b: Char = '\\n'", "'\\n'"),
        ("b: Char = '\\u000c'", "'\\f'"),
        ("b: Char = '\\r'", "'\\r'"),
        ("b: Char = '\\\\'", "'\\\\'"),
        ("b: Char = '\\''", "'\\''"),
        ("b: Char = '\\u00e9'", "'\\u00e9'"),
        ("b: String = \"hi\"", "\"hi\""),
        (
            "b: String = \"a\\tb\\nc\\rd\\\\e\\\"f\"",
            "\"a\\tb\\nc\\rd\\\\e\\\"f\"",
        ),
        ("b: String = \"\\b\\u000c\\u00e9\"", "\"\\b\\f\\u00e9\""),
    ] {
        let actual =
            added_at("a.kt", source, 1, param).unwrap_or_else(|err| panic!("{param}: {err}"));
        let expected = source
            .replace("a: Int)", &format!("a: Int, {param})"))
            .replace("AKt.f(1)", &format!("AKt.f(1, {java_lit})"));
        assert_eq!(actual, expected, "{param}");
    }
}

#[test]
fn non_constant_default_requires_jvm_overloads_for_java_callers() {
    let plain =
        "fun n() = 1\nfun f(a: Int) {}\n// file: U.java\nclass U { void g() { AKt.f(3); } }";
    assert_eq!(
        added_at("a.kt", plain, 1, "b: Int = n()"),
        Err(TransactionError::Refused(Refusal::DefaultValue))
    );

    let overloaded = format!("@JvmOverloads\n{plain}").replace(
        "@JvmOverloads\nfun n() = 1\n",
        "fun n() = 1\n@JvmOverloads ",
    );
    let actual = added_at("a.kt", &overloaded, 1, "b: Int = n()").unwrap();
    assert_eq!(
        actual,
        overloaded.replace("a: Int)", "a: Int, b: Int = n())")
    );
}

#[test]
fn jvm_overloads_insert_at_start_middle_and_end_updates_only_needed_java_calls() {
    let source = "@JvmOverloads fun f(a: Int = 1, b: Int = 2) {}\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(3); AKt.f(4, 5); } }";

    // Index 0: `AKt.f()` stays 0-arg; `AKt.f(3)` and `AKt.f(4, 5)` need `c` inserted at front.
    let at_start = added_at("a.kt", source, 0, "c: Int = 7").unwrap();
    assert_eq!(
        at_start,
        "@JvmOverloads fun f(c: Int = 7, a: Int = 1, b: Int = 2) {}\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(7, 3); AKt.f(7, 4, 5); } }"
    );

    // Index 1: `AKt.f()` and `AKt.f(3)` keep their overloads; `AKt.f(4, 5)` gains `7` in the middle.
    let at_middle = added_at("a.kt", source, 1, "c: Int = 7").unwrap();
    assert_eq!(
        at_middle,
        "@JvmOverloads fun f(a: Int = 1, c: Int = 7, b: Int = 2) {}\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(3); AKt.f(4, 7, 5); } }"
    );

    // Index 2: all existing Java overloads remain unchanged.
    let at_end = added_at("a.kt", source, 2, "c: Int = 7").unwrap();
    assert_eq!(
        at_end,
        "@JvmOverloads fun f(a: Int = 1, b: Int = 2, c: Int = 7) {}\n// file: U.java\nclass U { void g() { AKt.f(); AKt.f(3); AKt.f(4, 5); } }"
    );
}

#[test]
fn existing_java_default_materialized_or_refused_when_non_constant() {
    // Swapping two defaults materializes the existing constant default in Java.
    let constant_swap = "@JvmOverloads fun f(a: Int = 1, b: String = \"ok\") {}\n// file: U.java\nclass U { void g() { AKt.f(3); } }";
    let swapped = applied("a.kt", constant_swap, "a: Int", RIGHT).unwrap();
    assert_eq!(
        swapped,
        "@JvmOverloads fun f(b: String = \"ok\", a: Int = 1) {}\n// file: U.java\nclass U { void g() { AKt.f(\"ok\", 3); } }"
    );

    // When the existing default that must be materialized is not a Java constant, refuse.
    let non_constant_swap = "fun make() = \"ok\"\n@JvmOverloads fun f(a: Int = 1, b: String = make()) {}\n// file: U.java\nclass U { void g() { AKt.f(3); } }";
    assert_eq!(
        applied("a.kt", non_constant_swap, "a: Int", RIGHT),
        Err(TransactionError::Refused(Refusal::DefaultValue))
    );
}

#[test]
fn overload_collision_and_call_stealing_refused() {
    // Exact signature collision.
    let exact = "fun f(a: Int) {}\nfun f(a: Int, b: Int) {}";
    assert_eq!(
        added_at("a.kt", exact, 1, "b: Int = 1"),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );

    // Erased type variable collision (`T?` erases to `Any`).
    let erased = "class Box<T> { fun f(a: Int) {}; fun f(a: Int, b: Any) {} }";
    assert_eq!(
        added_at("a.kt", erased, 1, "b: T? = null"),
        Err(TransactionError::Refused(Refusal::SignatureTaken))
    );

    // Kotlin call to another overload would be stolen.
    let kt_steal = "fun f(a: Int) {}\nfun f(a: Any, b: Any) {}\nfun g() { f(1, 2) }";
    assert_eq!(
        added_at("a.kt", kt_steal, 1, "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::OtherOverload(
            SmolStr::new_static("f")
        )))
    );

    // Java call to another overload would be stolen.
    let java_steal = "fun f(a: Int) {}\nfun f(a: Any, b: Any) {}\n// file: U.java\nclass U { void g() { AKt.f(1, 2); } }";
    assert_eq!(
        added_at("a.kt", java_steal, 1, "b: Int = 7"),
        Err(TransactionError::Refused(Refusal::OtherOverload(
            SmolStr::new_static("f")
        )))
    );
}

#[test]
fn multi_file_kotlin_and_java_callers_updated_together() {
    let source = "package p
fun f(a: Int): Int = a
// file: b.kt
package p
fun ktCaller(): Int = f(1) + f(a = 2)
// file: U.java
package p;
class U { int call() { return AKt.f(3); } }
// file: V.java
package p;
class V { int call() { return AKt.f(4); } }";

    let actual = added_at("a.kt", source, 1, "b: Int = 9").unwrap();
    let expected = source
        .replace("fun f(a: Int)", "fun f(a: Int, b: Int = 9)")
        .replace("AKt.f(3)", "AKt.f(3, 9)")
        .replace("AKt.f(4)", "AKt.f(4, 9)");
    assert_eq!(actual, expected);
}

#[test]
fn non_kotlin_target_and_stale_or_non_function_symbol_refused() {
    // Java method is refused with `NotKotlin`.
    assert_eq!(
        added_at("A.java", "class A { void f(int a) {} }", 1, "b: Int = 1"),
        Err(TransactionError::Refused(Refusal::NotKotlin))
    );

    // Stale SymbolId after the function is deleted.
    let mut writer = workspace("a.kt", "fun f(a: Int) {}");
    let function = symbol_id_at(&writer, "f(");
    writer.set_file_text(0, "fun other() {}");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    assert_eq!(
        add_default_parameter(db, file, &function, 1, "b: Int = 1"),
        Err(TransactionError::StaleContent(file.file_id(db)))
    );

    // Completely fabricated SymbolId is treated as stale.
    let bogus = SymbolId {
        key: SmolStr::new_static("NonExistent#f:(I)V"),
        archive: None,
        usage: None,
    };
    assert_eq!(
        add_default_parameter(db, file, &bogus, 0, "b: Int = 1"),
        Err(TransactionError::StaleContent(file.file_id(db)))
    );

    // Passing a SymbolId declared in another file returns StaleContent.
    let multi = workspace("a.kt", "fun a() {}\n// file: b.kt\nfun f(x: Int) {}");
    let mdb = multi.test_db().db();
    let file_a = multi.source_file(0);
    let file_b = multi.source_file(1);
    let sym_b = crate::support::symbol_at_needle(mdb, file_b, "f(");
    let id_b = SymbolId::of(mdb, &sym_b).unwrap();
    assert_eq!(
        add_default_parameter(mdb, file_a, &id_b, 1, "y: Int = 1"),
        Err(TransactionError::StaleContent(file_a.file_id(mdb)))
    );

    // Passing a class or property SymbolId (not a function) returns StaleContent.
    let non_fn = workspace("a.kt", "class Box(val x: Int)\nval top = 1");
    let ndb = non_fn.test_db().db();
    let nfile = non_fn.source_file(0);
    let class_id = symbol_id_at(&non_fn, "Box(");
    let prop_id = symbol_id_at(&non_fn, "top");
    assert_eq!(
        add_default_parameter(ndb, nfile, &class_id, 0, "b: Int = 1"),
        Err(TransactionError::StaleContent(nfile.file_id(ndb)))
    );
    assert_eq!(
        add_default_parameter(ndb, nfile, &prop_id, 0, "b: Int = 1"),
        Err(TransactionError::StaleContent(nfile.file_id(ndb)))
    );
}

#[test]
fn declaration_constraints_overrides_interfaces_and_containers() {
    // Override family refused on both base and override.
    let hierarchy = "interface I { fun f(a: Int) }\nclass C : I { override fun f(a: Int) {} }";
    assert_eq!(
        add_at_needle("a.kt", hierarchy, "f(a: Int) }", 1, "b: Int = 1"),
        Err(TransactionError::Refused(Refusal::Overrides))
    );
    assert_eq!(
        add_at_needle("a.kt", hierarchy, "f(a: Int) {}", 1, "b: Int = 1"),
        Err(TransactionError::Refused(Refusal::Overrides))
    );

    // Functional interface SAM method refused with Lambda.
    assert_eq!(
        added_at(
            "a.kt",
            "fun interface Sam { fun f(a: Int) }",
            1,
            "b: Int = 1"
        ),
        Err(TransactionError::Refused(Refusal::Lambda))
    );

    // Entry point, native/external, and convention functions refused.
    assert_eq!(
        add_at_needle(
            "a.kt",
            "fun main(args: Array<String>) {}",
            "main(",
            1,
            "b: Int = 1"
        ),
        Err(TransactionError::Refused(Refusal::EntryPoint))
    );
    assert_eq!(
        added_at("a.kt", "external fun f(a: Int)", 1, "b: Int = 1"),
        Err(TransactionError::Refused(Refusal::Native))
    );
    assert_eq!(
        added_at("a.kt", "infix fun Int.f(a: Int) = a", 1, "b: Int = 1"),
        Err(TransactionError::Refused(Refusal::Convention))
    );

    // Standalone non-SAM interface method and abstract method with no override family succeed.
    let iface = "interface Solo { fun f(a: Int); fun other() }";
    assert_eq!(
        added_at("a.kt", iface, 1, "b: Int = 1"),
        Ok("interface Solo { fun f(a: Int, b: Int = 1); fun other() }".to_owned())
    );
    let abs = "abstract class SoloAbs { abstract fun f(a: Int) }";
    assert_eq!(
        added_at("a.kt", abs, 1, "b: Int = 1"),
        Ok("abstract class SoloAbs { abstract fun f(a: Int, b: Int = 1) }".to_owned())
    );

    // Companion object, nested class, and extension functions all locate their FunctionLoc.
    for source in [
        "class Outer { companion object { fun f(a: Int) {} } }",
        "class Outer { class Nested { fun f(a: Int) {} } }",
        "object Singleton { fun f(a: Int) {} }",
        "fun String.f(a: Int) {}",
    ] {
        let actual = added_at("a.kt", source, 1, "b: Int = 1").unwrap();
        assert_eq!(
            actual,
            source.replace("a: Int)", "a: Int, b: Int = 1)"),
            "{source}"
        );
    }
}
