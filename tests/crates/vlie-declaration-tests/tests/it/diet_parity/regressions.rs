// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The smallest files of the mismatches the properties found, and of the
//! rules that end a body (REQ-3002).

use vlie_core::Language;
use vlie_item_tree::{Item, ItemTree, MemberItem};

use super::assert_parity;

/// Require parity of each file, whose construct the test's name describes.
#[track_caller]
fn java(sources: &[&str]) {
    for source in sources {
        assert_parity("/src/C.java", source, Language::Java);
    }
}

#[track_caller]
fn kotlin(sources: &[&str]) {
    for source in sources {
        assert_parity("/src/a.kt", source, Language::Kotlin);
        assert_parity("/src/a.kts", source, Language::KotlinScript);
    }
}

/// The names of the top-level items and of their members.
fn names(tree: &ItemTree) -> Vec<String> {
    let mut names = Vec::new();
    for item in &tree.items {
        match item {
            Item::Class(class) => {
                names.extend(class.name.iter().map(ToString::to_string));
                for member in &class.members {
                    match member {
                        MemberItem::Method(f) => names.push(f.name.to_string()),
                        MemberItem::Field(field) => names.push(field.name.to_string()),
                        MemberItem::Property(property) => names.push(property.name.to_string()),
                        _ => {}
                    }
                }
            }
            Item::Function(f) => names.push(f.name.to_string()),
            Item::Property(property) => names.push(property.name.to_string()),
            Item::TypeAlias(alias) => names.push(alias.name.to_string()),
            Item::Module(_) => {}
        }
    }
    names
}

#[test]
fn java_block_without_its_brace_takes_the_body_s() {
    java(&[
        "class{{catch}f(",
        "class{{try}t f",
        "enum({try}i",
        "T s({synchronized}s B",
        "s A,{synchronized x}{",
        "class{{switch}\\u007b",
        "d d({switch}}",
    ]);
}

#[test]
fn java_header_that_recovery_leaves_early_keeps_its_brace_out_of_the_block() {
    java(&[
        "c a,{{switch(x n){case y}}}{",
        "d m({try((),e){}}}",
        "T _({try((g,1)){}}t x",
        "class{{try(a i++){}}}",
        "t h({{}catch(s n e){}};",
        "d f({try(n()r){}}c v",
        "t _({(v){}catch(A|new e){(s)}}}",
        "d f({try(n void){}}void",
    ]);
}

#[test]
fn java_expression_that_no_initializer_or_case_has_ends_early() {
    java(&[
        "class{{e a={t>.f}}t x",
        "class{{switch(\"\"){case B<>(v={{}})t x}}",
        "d n({A<>a={x instanceof A y.f}}",
        "class{{switch(o){case S->n;s->{}}}void",
    ]);
}

#[test]
fn java_label_or_case_without_a_statement_takes_the_body_s_brace() {
    java(&[
        "class{{case{}B e",
        "class{{default{}}",
        "class{{t:}{",
        "d A({t:}f(",
        "class{{new[{:}{",
    ]);
}

#[test]
fn java_local_type_with_a_broken_header_or_member_shifts_the_body_s_end() {
    java(&[
        "interface{{interface{y()f}}{",
        "d m({class{e(=2;2}}}",
        "{d d record R(}d f(",
        "d x({class L{A()f}}{",
        "class x{void x(){interface L{x(A M<A<B<?>,C<D>>>a,int b){}}}int h;}",
    ]);
}

/// The `->` after the guard is the one of the `case`, not of a lambda.
#[test]
fn java_second_arrow_after_a_guard_is_an_error() {
    java(&[
        "interface x{{switch(1){case A a when(A<?>)x->switch(1){default:{}}->{}default->f(1);}}}",
        "class x{{switch(1){case A a when x->switch(1){default:{}}.f->{}default->f(1);}}int h;}",
        "class x{{switch(1){case A a when x->{}->{}default->f(1);}}int h;}",
    ]);
}

/// No local variable has an access modifier, so recovery ends the block there.
#[test]
fn java_modifier_of_a_member_in_a_nested_block_ends_the_block() {
    java(&[
        "class x{void x(){record R(double x){{@A((int)1)protected int x=1,y={};int z;}}}}",
        "class x{void x(){class R{{@A protected int x=1;}}}int h;}",
        "class x{void x(){class R{{x=1;static int x=1;}}}int h;}",
        "class x{void x(){class R{{f(volatile int x);}}}int h;}",
    ]);
}

#[test]
fn java_brace_skipped_as_junk_closes_no_block() {
    java(&[
        "c A;{@g(}t z",
        "A s[{{instanceof{}}{",
        "{t i={;}f(}t x;",
        "w h(\"\"{S a={]}{",
        "k\nd({a a={;}x i",
        "{enum\\u007dt x=",
    ]);
}

/// The second `}` belongs to the class, because the `switch` without its `{`
/// took the one of the method.
#[test]
fn java_members_after_a_broken_body_are_the_ones_the_full_parser_finds() {
    let source = "class C { void f() { switch (a) case 1: g(); } } int h() { return 1; } }";
    let tree = assert_parity("/src/C.java", source, Language::Java);
    assert_eq!(names(&tree), ["C", "f", "h"]);
}

#[test]
fn kotlin_expression_ends_at_a_token_that_cannot_go_on_with_it() {
    kotlin(&[
        "val=1@A val",
        "val=2i",
        "val=e i",
        "val={}a",
        "val=s f(1,)",
        "fun=#fun f",
        "val=[[]]&",
        "var=$",
        "fun=:",
    ]);
}

#[test]
fn kotlin_expression_ends_before_a_declaration_or_an_accessor_on_its_line() {
    kotlin(&[
        "var=e set",
        "val=l set",
        "var=e fun a",
        "fun=n object",
        "val p by e field=",
        "val p by#object",
        "fun=.val",
        "fun=(f\nt\nfun l",
    ]);
}

#[test]
fn kotlin_initializer_that_starts_with_a_separator_is_empty() {
    kotlin(&["val=,", "val=;;"]);
}

#[test]
fn kotlin_unclosed_template_ends_the_body_with_its_line() {
    kotlin(&[
        "fun=\"${typealias",
        "fun=\"${\"\nval a=1",
        "val=\"a\nval b=1",
    ]);
}

#[test]
fn kotlin_parentheses_with_more_than_one_expression_end_early() {
    kotlin(&[
        "val=(T y)",
        "val=(T y)\nget",
        "fun=(T y)::class",
        "fun=if(x)(T y)::class",
        "var=(a?)::class",
        "val=(e:c)",
        "val=((()B))::class",
        "val t by('':())::class",
    ]);
}

#[test]
fn kotlin_list_with_a_part_that_no_expression_has_ends_early() {
    kotlin(&[
        "val=f(\"\"else[\"\"])",
        "fun=f(\"\"?=\"\"\"${{}}\"\"\"as t)",
        "val t by[(()->::class:n)]",
        "val t by[(()return)]",
        "var=f((a:n))",
        "fun=[(T&y)::class]",
        "fun x=[{}h(e E)]",
        "val=[(T y)]\nset",
        "val=[(\"\"n o 1)]",
        "fun=o(t:I{\nfun g})",
    ]);
}

/// An error in a body inside an annotation's arguments decides whether the
/// parentheses are the annotation's or the type's.
#[test]
fn kotlin_annotation_arguments_before_a_type_are_read_with_their_bodies() {
    kotlin(&[
        "typealias=@n ({val``=if})",
        "class:@n (object:(l){external fun()var e=\"\"\"${}\"\"\"})",
    ]);
}

#[test]
fn kotlin_brace_skipped_as_junk_closes_no_block() {
    kotlin(&["fun h{n(>{}}", "fun{A(object:suspend B(fun():B{}))val z}"]);
}

/// A property's initializer ends where `set` starts no infix call, and `set`
/// is then no accessor.
#[test]
fn kotlin_declarations_after_a_broken_initializer_are_the_ones_the_full_parser_finds() {
    let source = "val a = (b c)\nval d = 1 e\nfun f() = (1,)\nfun g() { h(> { }) }\nval i = 2\n";
    let tree = assert_parity("/src/a.kt", source, Language::Kotlin);
    assert_eq!(names(&tree), ["a", "d", "f", "g", "i"]);
}

/// A body nested deeper than the parser's own budget still ends where the full
/// parser ends it.
#[test]
fn bodies_past_the_nesting_budget_have_equal_item_trees() {
    for depth in [60, 70, 3_000] {
        let [open, close] = ["{ ", "} "].map(|brace| brace.repeat(depth));
        java(&[&format!(
            "class C {{ void f() {{ {open}{close} }} int x; }}"
        )]);
        kotlin(&[&format!("fun f() {{ {open}{close} }}\nval x = 1\n")]);
        let [open, close] = ["(", ")"].map(|paren| paren.repeat(depth));
        kotlin(&[&format!("val a = {open}1{close}\nval x = 1\n")]);
        let prefix = "!".repeat(depth);
        java(&[&format!(
            "class C {{ void f() {{ a = {prefix}b; }} int x; }}"
        )]);
        kotlin(&[&format!("val a = {prefix}b\nval x = 1\n")]);
    }
}

/// Many completed siblings leave the declaration boundary and AST ids
/// intact, including when a later construct needs full recovery.
#[test]
fn long_sibling_blocks_preserve_following_members() {
    let java_body = "if (a) b = 1; else b = 2; do { b = 1; } while (a);\n".repeat(600);
    let kotlin_body = "if (a) b = 1 else b = 2; do { b = 1 } while (a)\n".repeat(600);
    let source = format!("class C {{ void f() {{ {java_body} }} int x; }}");
    let tree = assert_parity("/src/C.java", &source, Language::Java);
    assert_eq!(names(&tree), ["C", "f", "x"]);
    let source = format!("class C {{ fun f() {{ {kotlin_body} }}\n val x = 1 }}");
    let tree = assert_parity("/src/a.kt", &source, Language::Kotlin);
    assert_eq!(names(&tree), ["C", "f", "x"]);

    let prefix = "! ".repeat(2200);
    for ending in ["do {}".to_string(), format!("b = {prefix}a;")] {
        java(&[&format!(
            "class C {{ void f() {{ {java_body}{ending} }} int x; }}"
        )]);
    }
    for ending in ["do {}".to_string(), format!("b = {prefix}a")] {
        kotlin(&[&format!(
            "class C {{ fun f() {{ {kotlin_body}{ending} }}\n val x = 1 }}"
        )]);
    }
}

/// The first trailing lambda after call parentheses can start on the next
/// line, including a label or annotations. An annotation of a declaration
/// and a second lambda on a different line are distinct statements.
#[test]
fn kotlin_call_arguments_take_a_trailing_lambda_on_the_next_line() {
    kotlin(&[
        "val x = f()\nlabel@ { 1 }\nval y = 2",
        "val x = f()\n@Ann { 1 }\nval y = 2",
        "val x = f()\n@Ann label@ { 1 }\nval y = 2",
        "val x = f()\n@Ann val y = 2",
        "val x = f() { 1 }\nlabel@ { 2 }\nval y = 3",
        "val x = f\nlabel@ { 1 }\nval y = 2",
    ]);
}

/// Generic supertype arguments can nest beyond the parser's depth limit.
#[test]
fn kotlin_diet_type_argument_scan_does_not_recurse() {
    for depth in [1, 60, 3000] {
        let ty = format!("{}Int{}", "A<".repeat(depth), ">".repeat(depth));
        kotlin(&[&format!("val x = object : {ty}() {{}}\nval y = 2")]);
    }
}

#[test]
fn kotlin_diet_postfix_continuations_match_full_grammar() {
    kotlin(&[
        "val x = a.foo<Int>\n(1)\nget() = 2",
        "val x = a.foo<Int>(1)\n{ }\nget() = 2",
        "val x = a?.foo<Int>(1)\nlabel@ { }\nget() = 2",
        "val x = a(1)!!\n{ }\nget() = 2",
        "val x = a(1)++\n{ }\nget() = 2",
        "val x = a(1)--\n{ }\nget() = 2",
    ]);
}

#[test]
fn kotlin_diet_deep_prefixes_use_full_recovery() {
    for count in [64, 2100] {
        let source = format!("val a = {}b\n.bar()\nget() = 2", "!".repeat(count));
        kotlin(&[&source]);
    }
}
