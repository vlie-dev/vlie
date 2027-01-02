// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for `data class` primary-constructor parameter and
//! own-member conflict checks.

use vlie_diagnostics::DiagnosticKind as D;

use super::{assert_args, assert_ranges, assert_script_ranges, check_kotlin};

#[test]
fn data_class_invalid_parameter_reports_exact_name_args_and_spans() {
    for (source, expected) in [
        ("data class D(x: Int)", &[("x", &["x"][..])][..]),
        (
            "data class D(x: Int, val y: String, z: Boolean)",
            &[("x", &["x"][..]), ("z", &["z"][..])],
        ),
        ("data class D(vararg val xs: Int)", &[("xs", &["xs"][..])]),
        ("data class D(vararg var xs: Int)", &[("xs", &["xs"][..])]),
        ("data class D(vararg xs: Int)", &[("xs", &["xs"][..])]),
        (
            "data class D(private val a: Int, internal var b: String)",
            &[],
        ),
        (
            "data class D(override val a: Int = 1, @Ann var b: String = \"\")",
            &[],
        ),
        (
            "data class D(val x: Int) { constructor(y: Int) : this(y) }",
            &[],
        ),
    ] {
        assert_args(source, D::KDataClassInvalidParameter, expected);
    }
}

#[test]
fn data_class_stray_comma_positions_emit_empty_name_arg() {
    for (source, expected) in [
        ("data class D(,)", &[(",", &[""][..])][..]),
        ("data class D(,,)", &[(",", &[""][..]), (",", &[""][..])]),
        ("data class D(, val x: Int)", &[(",", &[""][..])]),
        ("data class D(val x: Int,, val y: Int)", &[(",", &[""][..])]),
        (
            "data class D(val x: Int,,, val y: Int)",
            &[(",", &[""][..]), (",", &[""][..])],
        ),
        (
            "data class D(, x: Int,, vararg val z: Int,)",
            &[
                (",", &[""][..]),
                ("x", &["x"][..]),
                (",", &[""][..]),
                ("z", &["z"][..]),
            ],
        ),
        ("data class D(val x: Int,)", &[]),
    ] {
        assert_args(source, D::KDataClassInvalidParameter, expected);
    }
}

#[test]
fn data_class_without_primary_constructor_or_empty_is_not_flagged_for_invalid_params() {
    for source in [
        "data class D",
        "data class D {}",
        "data class D()",
        "data class D() { constructor(x: Int) : this() }",
        "class Plain(x: Int, vararg y: String)",
        "class Plain(, x: Int)",
    ] {
        assert_ranges(source, D::KDataClassInvalidParameter, &[]);
    }
}

#[test]
fn data_class_without_primary_constructor_checks_empty_and_secondary_only() {
    for (source, expected) in [
        ("data class Empty", &["data class Empty"][..]),
        ("data class Empty {}", &["data class Empty {}"][..]),
        ("data class Empty()", &["data class Empty()"][..]),
        (
            "data class SecondaryOnly { constructor(x: Int) }",
            &["data class SecondaryOnly { constructor(x: Int) }"][..],
        ),
        ("data class Valid(val x: Int)", &[]),
        ("data class ValidWithBadParam(x: Int)", &[]),
        ("class Plain", &[]),
        ("class Plain()", &[]),
    ] {
        assert_ranges(source, D::KDataClassWithoutPrimaryConstructor, expected);
    }
}

#[test]
fn data_class_copy_conflict_matches_normalized_written_types() {
    for (source, expected) in [
        (
            "data class Box(val x: Int) { fun copy(a: Int) = Box(a) }",
            &[("copy", &["copy"][..])][..],
        ),
        (
            "data class Box(val xs: List<Int>) { fun copy(ys: List< Int >) = Box(ys) }",
            &[("copy", &["copy"][..])],
        ),
        (
            "data class Box(val f: (Int, String) -> Unit) { fun copy(g: (Int,String)->Unit) = Box(g) }",
            &[("copy", &["copy"][..])],
        ),
        (
            "data class Box(val x: Int?) { fun copy(a: Int ?) = Box(a) }",
            &[("copy", &["copy"][..])],
        ),
        (
            "data class Pair(val a: Int, val b: String) { fun copy(x: Int, y: String) = Pair(x, y) }",
            &[("copy", &["copy"][..])],
        ),
        (
            "data class Pair(val a: Int, val b: String) { fun copy(x: String, y: Int) = Pair(y, x) }",
            &[],
        ),
        (
            "data class Pair(val a: Int, val b: String) { fun copy(x: Int) = Pair(x, b) }",
            &[],
        ),
        (
            "data class Pair(val a: Int, val b: String) { fun copy(x: Int, y: String, z: Boolean) = Pair(x, y) }",
            &[],
        ),
        (
            "data class Box(val x: Int) { fun copy(x: Int? = null) = this }",
            &[],
        ),
    ] {
        assert_args(source, D::KDataClassOwnMemberConflict, expected);
    }
}

#[test]
fn data_class_copy_conflict_respects_vararg_and_generic_and_extension_signatures() {
    for (source, expected) in [
        (
            "data class D(val x: Int) { fun copy(vararg x: Int) = this }",
            &[][..],
        ),
        (
            "data class D(vararg val x: Int) { fun copy(x: Int) = this }",
            &[],
        ),
        (
            "data class D(vararg val x: Int) { fun copy(vararg x: Int) = this }",
            &["copy"],
        ),
        (
            "data class D(val x: Int) { fun <T> copy(x: Int) = this }",
            &[],
        ),
        (
            "data class D(val x: Int) { fun String.copy(x: Int) = this }",
            &[],
        ),
        (
            "data class D(val x: Int) { fun List<Int>.copy(x: Int) = this }",
            &[],
        ),
        (
            "class NonData(val x: Int) { fun copy(x: Int) = this; fun component1() = x }",
            &[],
        ),
    ] {
        assert_ranges(source, D::KDataClassOwnMemberConflict, expected);
    }
}

#[test]
fn data_class_component_index_boundaries_and_overloads() {
    for (source, expected) in [
        (
            "data class Triple(val a: Int, val b: Int, val c: Int) {\n\
                fun component1() = a\n\
                fun component2() = b\n\
                fun component3() = c\n\
                fun component4() = 0\n\
             }",
            &[
                ("component1", &["component1"][..]),
                ("component2", &["component2"][..]),
                ("component3", &["component3"][..]),
            ][..],
        ),
        (
            "data class Single(val a: Int) {\n\
                fun component0() = 0\n\
                fun component01() = 1\n\
                fun component() = 0\n\
                fun componentA() = 0\n\
                fun component1a() = 0\n\
                fun component999999999999999999999999999999() = 0\n\
             }",
            &[],
        ),
        (
            "data class Single(val a: Int) {\n\
                fun component1(extra: Int) = a + extra\n\
                fun <T> component1() = a\n\
                fun Any.component1() = a\n\
                fun other() = a\n\
             }",
            &[],
        ),
        (
            "data class Many(val p1: Int, val p2: Int, val p3: Int, val p4: Int, val p5: Int,\n\
                            val p6: Int, val p7: Int, val p8: Int, val p9: Int, val p10: Int) {\n\
                fun component10() = p10\n\
                fun component11() = 0\n\
             }",
            &[("component10", &["component10"][..])],
        ),
    ] {
        assert_args(source, D::KDataClassOwnMemberConflict, expected);
    }
}

#[test]
fn data_class_own_member_conflict_ignores_nested_class_members() {
    let source = r#"
data class Outer(val x: Int) {
    class Inner {
        fun component1() = 1
        fun copy(x: Int) = x
    }
    companion object {
        fun component1() = 1
        fun copy(x: Int) = x
    }
}
"#;
    assert!(check_kotlin(source, D::KDataClassOwnMemberConflict).is_empty());
}

#[test]
fn data_class_checks_apply_in_kotlin_scripts() {
    assert_script_ranges(
        "data class Point(x: Int, vararg val ys: Int)",
        D::KDataClassInvalidParameter,
        &["x", "ys"],
    );
    assert_script_ranges(
        "data class Point(val x: Int) { fun component1() = x; fun copy(a: Int) = Point(a) }",
        D::KDataClassOwnMemberConflict,
        &["component1", "copy"],
    );
    assert_script_ranges(
        "data class Empty()",
        D::KDataClassWithoutPrimaryConstructor,
        &["data class Empty()"],
    );
}

#[test]
fn data_object_and_complex_generic_copy_signatures_and_partial_csts() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind as K;

    // `data object` is a KT_OBJECT_DECL, never flagged by data class checks.
    for source in [
        "data object Singleton",
        "data object Singleton { val x = 1 }",
    ] {
        assert_ranges(source, D::KDataClassWithoutPrimaryConstructor, &[]);
        assert_ranges(source, D::KDataClassInvalidParameter, &[]);
        assert_ranges(source, D::KDataClassOwnMemberConflict, &[]);
    }

    // Complex nested generic & nullable types match when trivia differs, and reject mismatched nesting.
    for (source, expected) in [
        (
            "data class Holder(val m: Map<String, List<Int?>>) { fun copy(x: Map< String , List< Int ? > >) = Holder(x) }",
            &["copy"][..],
        ),
        (
            "data class Holder(val m: Map<String, List<Int?>>) { fun copy(x: Map<String, List<Int>>) = Holder(x) }",
            &[],
        ),
        (
            "data class Holder(val x: Int = 0, val y: String = \"\") { fun copy(a: Int = 1, b: String = \"a\") = Holder(a, b) }",
            &["copy"],
        ),
        // Trailing commas in both primary constructor and copy keep arity exact.
        (
            "data class Trailing(val x: Int, val y: Int,) { fun copy(a: Int, b: Int,) = Trailing(a, b) }",
            &["copy"],
        ),
        // Nested data classes inside a regular class are checked independently.
        (
            "class Outer { data class Inner(val a: Int) { fun component1() = a }; data class Other(val a: Int, val b: Int) { fun component2() = b } }",
            &["component1", "component2"],
        ),
    ] {
        assert_ranges(source, D::KDataClassOwnMemberConflict, expected);
    }

    // Partial CST: `data class D(val x: )` where the node after `:` contains only trivia -> param_type_key returns None.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(K::KT_CLASS_DECL as u16));
    builder.start_node(RawKind(K::KT_MODIFIER_LIST as u16));
    builder.token(RawKind(K::IDENT as u16), "data");
    builder.finish_node();
    builder.start_node(RawKind(K::KT_PRIMARY_CONSTRUCTOR as u16));
    builder.start_node(RawKind(K::KT_CLASS_PARAM_LIST as u16));
    builder.start_node(RawKind(K::KT_CLASS_PARAM as u16));
    builder.token(RawKind(K::KT_VAL_KW as u16), "val");
    builder.token(RawKind(K::COLON as u16), ":");
    builder.start_node(RawKind(K::KT_USER_TYPE as u16));
    builder.token(RawKind(K::WHITESPACE as u16), " ");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.start_node(RawKind(K::KT_CLASS_BODY as u16));
    builder.start_node(RawKind(K::KT_FUN_DECL as u16));
    builder.start_node(RawKind(K::KT_NAME as u16));
    builder.token(RawKind(K::IDENT as u16), "copy");
    builder.finish_node();
    builder.start_node(RawKind(K::KT_PARAM_LIST as u16));
    builder.start_node(RawKind(K::KT_PARAM as u16));
    builder.token(RawKind(K::COLON as u16), ":");
    builder.start_node(RawKind(K::KT_USER_TYPE as u16));
    builder.token(RawKind(K::IDENT as u16), "Int");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let partial = SyntaxNode::new_root(builder.finish());
    assert!(super::run_check_on_root(&partial, "KDataClassOwnMemberConflict").is_empty());
}
