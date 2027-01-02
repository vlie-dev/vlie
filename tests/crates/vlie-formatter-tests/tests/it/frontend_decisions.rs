// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Small Java and Kotlin CST inputs exercise shared list, chain and sequence
//! layout and the distinct spacing rules of each frontend.

use vlie_core::Language;
use vlie_formatter::{FormatOptions, format_source, format_source_at};

fn assert_layout(language: Language, source: &str, width: u16, expected: &str) {
    let options = FormatOptions {
        line_width: width,
        ..FormatOptions::default()
    };
    let actual = format_source(source, language, &options).unwrap().code;
    assert_eq!(actual, expected);
    assert_eq!(
        format_source(&actual, language, &options).unwrap().code,
        actual
    );
}

fn java(source: &str, expected: &str) {
    assert_layout(Language::Java, source, 120, expected);
}

fn kotlin(source: &str, expected: &str) {
    assert_layout(Language::Kotlin, source, 120, expected);
}

#[test]
fn java_root_separates_packages_import_sections_and_types() {
    java(
        "package p;import q.X;import q.Y;class A{}class B{}",
        concat!("package p;\n\nimport q.X;\nimport q.Y;\n\nclass A {}\n\nclass B {}\n"),
    );
}

#[test]
fn kotlin_root_separates_packages_imports_and_function_declarations() {
    kotlin(
        "package p\nimport q.X\nimport q.Y\nfun a()=1\nfun b()=2",
        concat!("package p\n\nimport q.X\nimport q.Y\n\nfun a() = 1\n\nfun b() = 2\n"),
    );
}

#[test]
fn java_annotations_stand_on_own_lines_for_declarations() {
    java("@A @B public class C{}", "@A\n@B\npublic class C {}\n");
    java(
        "class C{void f(@A int x){}}",
        "class C {\n    void f(@A int x) {}\n}\n",
    );
}

#[test]
fn java_annotation_arguments_keep_commas_and_equals_distinct() {
    java("@A(x=1,y=2) class B{}", "@A(x = 1, y = 2)\nclass B {}\n");
}

#[test]
fn java_contextual_non_sealed_modifier_is_one_unit() {
    java(
        "public non-sealed class C{}",
        "public non-sealed class C {}\n",
    );
}

#[test]
fn java_annotation_type_keyword_is_tight() {
    java("@interface A{}", "@interface A {}\n");
}

#[test]
fn java_declaration_names_stay_with_type_parameters_and_parameter_lists() {
    java(
        "class A < T > { void f (T x){} }",
        "class A<T> {\n    void f(T x) {}\n}\n",
    );
}

#[test]
fn java_varargs_and_array_types_have_a_space_before_the_name() {
    java(
        "class A{void f(int[] x,String...y){}}",
        "class A {\n    void f(int[] x, String... y) {}\n}\n",
    );
}

#[test]
fn java_explicit_type_arguments_stay_next_to_the_method_name() {
    java(
        "class A{void f(){a.<T> f();}}",
        "class A {\n    void f() {\n        a.<T>f();\n    }\n}\n",
    );
}

#[test]
fn java_enhanced_for_and_assert_use_spaced_colons() {
    java(
        "class A{void f(){for(int x:xs){}assert x:y;}}",
        concat!(
            "class A {\n    void f() {\n        for (int x : xs) {}\n",
            "        assert x : y;\n    }\n}\n"
        ),
    );
}

#[test]
fn java_postfix_and_method_reference_operators_are_tight() {
    java(
        "class A{void f(){x ++;g(A :: f);}}",
        "class A {\n    void f() {\n        x++;\n        g(A::f);\n    }\n}\n",
    );
}

#[test]
fn java_ternary_breaks_before_both_operators() {
    let source = "class A{int x=condition?yes:no;}";
    assert_layout(
        Language::Java,
        source,
        120,
        "class A {\n    int x = condition ? yes : no;\n}\n",
    );
    assert_layout(
        Language::Java,
        source,
        22,
        "class A {\n    int x = condition\n        ? yes\n        : no;\n}\n",
    );
}

#[test]
fn java_multi_operator_chain_breaks_before_each_operator() {
    let source = "class A{int x=first+second+third;}";
    assert_layout(
        Language::Java,
        source,
        120,
        "class A {\n    int x = first + second + third;\n}\n",
    );
    assert_layout(
        Language::Java,
        source,
        20,
        "class A {\n    int x = first\n        + second\n        + third;\n}\n",
    );
}

#[test]
fn java_chained_calls_break_before_dots_but_a_single_dot_stays() {
    assert_layout(
        Language::Java,
        "class A{Object x=a.b().c();}",
        20,
        "class A {\n    Object x = a\n        .b()\n        .c();\n}\n",
    );
    assert_layout(
        Language::Java,
        "class A{Object x=a.b();}",
        12,
        "class A {\n    Object x = a.b();\n}\n",
    );
}

#[test]
fn java_array_initializers_have_spaced_edges_and_wrap_items() {
    let source = "class A{int[] x={1,2,3};}";
    assert_layout(
        Language::Java,
        source,
        120,
        "class A {\n    int[] x = { 1, 2, 3 };\n}\n",
    );
    assert_layout(
        Language::Java,
        source,
        19,
        "class A {\n    int[] x = {\n        1,\n        2,\n        3\n    };\n}\n",
    );
}

#[test]
fn java_enum_entries_and_members_have_distinct_spacing() {
    java(
        "enum E{A,B;int x;}",
        "enum E {\n    A, B;\n\n    int x;\n}\n",
    );
    assert_layout(
        Language::Java,
        "enum E{Alpha,Beta}",
        12,
        "enum E {\n    Alpha,\n    Beta\n}\n",
    );
}

#[test]
fn java_if_ladder_and_try_clauses_stay_on_closing_brace_line() {
    java(
        "class A{void f(){if(a){}else if(b){}else{}try{}catch(E e){}finally{}}}",
        concat!(
            "class A {\n    void f() {\n        if (a) {} else if (b) {} else {}\n",
            "        try {} catch (E e) {} finally {}\n    }\n}\n"
        ),
    );
}

#[test]
fn java_module_body_directives_are_independent_items() {
    let output = format_source_at(
        "module-info.java",
        "module m{requires a;exports p;}",
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(
        output.code,
        "module m {\n    requires a;\n    exports p;\n}\n"
    );
}

#[test]
fn kotlin_type_annotations_and_supertype_colons_have_different_spacing() {
    kotlin("class C(x : Int):B()", "class C(x: Int) : B()\n");
    kotlin("val x : String?=null", "val x: String? = null\n");
}

#[test]
fn kotlin_generic_functions_and_extension_receivers_keep_their_spacing() {
    kotlin(
        "fun<T> List<T>.f():T=first()",
        "fun <T> List<T>.f(): T = first()\n",
    );
    kotlin("class C<T>(x:T)", "class C<T>(x: T)\n");
}

#[test]
fn kotlin_decl_annotations_are_separate_from_parameter_annotations() {
    kotlin("@A @B fun f(@C x:Int){}", "@A\n@B\nfun f(@C x: Int) {}\n");
}

#[test]
fn kotlin_bound_and_unbound_callable_references_keep_correct_gaps() {
    kotlin(
        "val a=String :: length\nval b=::println",
        "val a = String::length\nval b = ::println\n",
    );
}

#[test]
fn kotlin_range_and_nullable_operators_stay_tight() {
    kotlin(
        "val a=1 .. 4\nval b:String?=null",
        "val a = 1..4\nval b: String? = null\n",
    );
}

#[test]
fn kotlin_arithmetic_and_boolean_chains_break_on_opposite_sides() {
    assert_layout(
        Language::Kotlin,
        "val x=first+second+third",
        16,
        "val x = first +\n    second +\n    third\n",
    );
    assert_layout(
        Language::Kotlin,
        "val x=first&&second&&third",
        16,
        "val x = first\n    && second\n    && third\n",
    );
    kotlin(
        "val x=first+second+third",
        "val x = first + second + third\n",
    );
    kotlin(
        "val x=first&&second&&third",
        "val x = first && second && third\n",
    );
}

#[test]
fn kotlin_safe_calls_break_with_dots_but_single_links_remain_tight() {
    assert_layout(
        Language::Kotlin,
        "val x=a?.b()?.c()",
        14,
        "val x = a\n    ?.b()\n    ?.c()\n",
    );
    assert_layout(Language::Kotlin, "val x=a?.b()", 10, "val x = a?.b()\n");
}

#[test]
fn kotlin_lambda_body_has_flat_and_expanded_layouts() {
    kotlin("val f={x->x+1}", "val f = { x -> x + 1 }\n");
    kotlin(
        "val f={x->val y=x\ny+1}",
        "val f = { x ->\n    val y = x\n    y + 1\n}\n",
    );
}

#[test]
fn kotlin_trailing_lambda_has_a_space_after_the_call() {
    kotlin("val x=f(){1}", "val x = f() { 1 }\n");
}

#[test]
fn kotlin_when_entry_negated_keywords_keep_the_bang_adjacent() {
    kotlin(
        "fun f(x:Any)=when(x){!is String->1\n!in xs->2\nelse->3}",
        concat!(
            "fun f(x: Any) = when (x) {\n    !is String -> 1\n",
            "    !in xs -> 2\n    else -> 3\n}\n"
        ),
    );
}

#[test]
fn kotlin_index_arguments_are_separated_but_brackets_stay_tight() {
    kotlin("val x=a [1,2]", "val x = a[1, 2]\n");
}

#[test]
fn kotlin_labels_and_labeled_jumps_stay_adjacent() {
    kotlin(
        "fun f(){loop@while(true){break@loop}}",
        "fun f() {\n    loop@ while (true) {\n        break@loop\n    }\n}\n",
    );
}

#[test]
fn kotlin_enum_entries_and_members_have_distinct_spacing() {
    kotlin(
        "enum class E{A,B;val x=1}",
        "enum class E {\n    A, B;\n\n    val x = 1\n}\n",
    );
}

#[test]
fn kotlin_scripts_treat_top_level_calls_as_items() {
    assert_layout(
        Language::KotlinScript,
        "f(1,2)\ng(3,4)",
        120,
        "f(1, 2)\ng(3, 4)\n",
    );
}

#[test]
fn kotlin_string_template_whitespace_is_verbatim() {
    kotlin("val x=\"a ${ 1+2 } b\"", "val x = \"a ${ 1+2 } b\"\n");
}

#[test]
fn shared_sequence_keeps_at_most_one_blank_line_between_members() {
    java(
        "class A{int x;\n\n\nint y;}",
        "class A {\n    int x;\n\n    int y;\n}\n",
    );
    kotlin(
        "class A{val x=1\n\n\nval y=2}",
        "class A {\n    val x = 1\n\n    val y = 2\n}\n",
    );
}

#[test]
fn shared_delimited_lists_wrap_each_argument_when_width_is_exceeded() {
    assert_layout(
        Language::Java,
        "class A{Object x=f(alpha,beta);}",
        20,
        "class A {\n    Object x = f(\n        alpha,\n        beta\n    );\n}\n",
    );
    assert_layout(
        Language::Kotlin,
        "val x=f(alpha,beta)",
        16,
        "val x = f(\n    alpha,\n    beta\n)\n",
    );
}

#[test]
fn kotlin_elvis_breaks_before_its_operator_and_infix_breaks_after() {
    assert_layout(
        Language::Kotlin,
        "val x=first?:second",
        18,
        "val x = first\n    ?: second\n",
    );
    assert_layout(
        Language::Kotlin,
        "val x=first to second",
        18,
        "val x = first to\n    second\n",
    );
    kotlin("val x=first?:second", "val x = first ?: second\n");
    kotlin("val x=first to second", "val x = first to second\n");
}

#[test]
fn kotlin_property_accessors_are_indented_relative_to_property() {
    kotlin("val x:Int get()=1", "val x: Int\n    get() = 1\n");
    kotlin("val x:Int=1", "val x: Int = 1\n");
}

#[test]
fn kotlin_empty_lambda_is_tight_and_header_only_lambda_has_no_body_indent() {
    kotlin("val f={}", "val f = {}\n");
    kotlin("val f={x->}", "val f = { x -> }\n");
}

#[test]
fn java_type_use_annotation_keeps_spaces_between_array_dimensions() {
    java(
        "class A{int@X[]@Y[] x;}",
        "class A {\n    int @X [] @Y [] x;\n}\n",
    );
    java("class A{int x @X[];}", "class A {\n    int x @X [];\n}\n");
    java(
        "class A{int[][] x=new int@X[1]@Y[];}",
        "class A {\n    int[][] x = new int @X [1] @Y [];\n}\n",
    );
    java(
        "class A{int[][] x=new int[1][];}",
        "class A {\n    int[][] x = new int[1][];\n}\n",
    );
}
