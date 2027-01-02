// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type references and the type parameters Kotlin source writes.

use vlie_item_tree::{
    TypeParam, TypeRef, kotlin_merge_where_constraints, kotlin_type_arg_list, kotlin_type_params,
    kotlin_type_ref,
};
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use super::{class, function, list, parse, property, tree, ty, type_param};

/// The type `written` stands for, which every place that writes one gives.
fn written(text: &str) -> String {
    let p = property(&format!("val p: {text}"));
    let of_property = ty(p.type_ref.as_ref().unwrap());
    let f = function(&format!("fun f(x: {text}): {text} = x"));
    assert_eq!(ty(&f.params[0].type_ref), of_property, "a parameter {text}");
    let result = f.return_type.as_ref().unwrap();
    assert_eq!(ty(result), of_property, "a result {text}");
    let alias = format!("typealias T = {text}");
    let Some(vlie_item_tree::Item::TypeAlias(alias)) = tree(&alias).items.first().cloned() else {
        panic!("no alias {text}");
    };
    assert_eq!(ty(&alias.aliased_type), of_property, "an alias {text}");
    of_property
}

/// The first node of `kind` in `text`.
fn node(text: &str, kind: SyntaxKind) -> SyntaxNode {
    parse(text, ParseMode::Full)
        .descendants()
        .find(|node| node.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?} in {text:?}"))
}

fn params(params: &[TypeParam]) -> String {
    list(params, type_param)
}

#[test]
fn a_class_type_keeps_its_path_and_arguments() {
    for text in [
        "Int",
        "kotlin.Int",
        "a.b.c.D",
        "List<Int>",
        "a.Map<K, List<V>>",
        "Outer<A>.Inner<B, C>",
        "a.Outer<A>.Mid.Inner<B>",
        "Int?",
        "List<Int?>?",
        "List<*>",
        "Map<in K, out V>",
        "Array<out List<in T?>>",
    ] {
        assert_eq!(written(text), text);
    }
    for (text, kept) in [
        ("`in`.`A B`", "in.A B"),
        ("List < /* each */ Int , >", "List<Int>"),
        ("a . b\n. C", "a.b.C"),
        ("Int??", "Int?"),
        ("(Int)", "Int"),
        ("((Int))?", "Int?"),
        ("(List<Int>?)", "List<Int>?"),
    ] {
        assert_eq!(written(text), kept, "{text}");
    }
}

#[test]
fn a_path_without_arguments_has_no_list_for_them() {
    let args = |text: &str| match property(&format!("val p: {text}")).type_ref {
        Some(TypeRef::Named { qualifier_args, .. }) => qualifier_args.len(),
        other => panic!("{text}: {other:?}"),
    };
    assert_eq!(args("a.b.C<D>"), 0);
    assert_eq!(
        args("a.B<X>.C"),
        2,
        "one list for each class or package before"
    );
}

#[test]
fn a_function_type_keeps_every_part() {
    for text in [
        "() -> Unit",
        "(Int, String?) -> Int?",
        "A.() -> Unit",
        "a.B<C>.(D) -> E",
        "A?.(B) -> C",
        "suspend () -> Unit",
        "suspend A.(B) -> C",
        "(() -> Unit)?",
        "() -> () -> Unit",
        "(() -> Unit) -> Unit",
        "context(A) () -> Unit",
        "context(A, b.B<C>) D.(E) -> F",
        "List<(Int) -> Unit>",
        "() -> suspend () -> Unit",
    ] {
        assert_eq!(written(text), text);
    }
    for (text, kept) in [
        // The names of parameters aren't a part of the type.
        ("(x: Int, y: String) -> Unit", "(Int, String) -> Unit"),
        ("(x: Int, String,) -> Unit", "(Int, String) -> Unit"),
        ("context(a: A, B) () -> Unit", "context(A, B) () -> Unit"),
        // Parentheses around a type change nothing but where `?` belongs.
        ("(A).() -> Unit", "A.() -> Unit"),
        ("(A?).() -> Unit", "A?.() -> Unit"),
        ("(() -> Int?)", "() -> Int?"),
        ("((suspend () -> Unit))?", "(suspend () -> Unit)?"),
        ("suspend (() -> Unit)", "suspend () -> Unit"),
        ("(() -> Unit).() -> Unit", "() -> Unit.() -> Unit"),
    ] {
        assert_eq!(written(text), kept, "{text}");
    }
}

#[test]
fn suspend_belongs_to_the_function_type_it_is_written_on() {
    let flags = |text: &str| match property(&format!("val p: {text}")).type_ref {
        Some(TypeRef::Function { suspend, ret, .. }) => (
            suspend,
            matches!(*ret, TypeRef::Function { suspend: true, .. }),
        ),
        other => panic!("{text}: {other:?}"),
    };
    assert_eq!(flags("() -> () -> Unit"), (false, false));
    assert_eq!(flags("suspend () -> () -> Unit"), (true, false));
    assert_eq!(flags("() -> suspend () -> Unit"), (false, true));
    assert_eq!(flags("suspend () -> suspend () -> Unit"), (true, true));
    // kotlinc rejects `suspend` on a nullable type. The parser leaves the word
    // in the outer function type, which still isn't a suspending one.
    assert!(!flags("() -> suspend (() -> Unit)?").0);
    // A class can have the name `suspend`.
    assert_eq!(written("suspend.Job"), "suspend.Job");
}

#[test]
fn a_definitely_non_null_type_has_no_nullable_form() {
    for (text, kept) in [
        ("T & Any", "(T & Any)"),
        ("(T & Any)", "(T & Any)"),
        ("List<T & Any>", "List<(T & Any)>"),
        ("(T & Any) -> T", "((T & Any)) -> T"),
        // kotlinc reports the `?` and reads the type without it.
        ("(T & Any)?", "(T & Any)"),
        ("T?", "T?"),
    ] {
        assert_eq!(written(text), kept, "{text}");
    }
}

#[test]
fn a_type_without_source_is_an_error_in_its_place() {
    for (text, kept) in [
        ("fun f(a, b: Int) {}", "<error>, Int"),
        ("fun f(a: , b: Int) {}", "<error>, Int"),
        ("fun f(a: (Int, ) -> Unit, b: Int) {}", "(Int) -> Unit, Int"),
        ("fun f(a: (x: , Int) -> Unit) {}", "(<error>, Int) -> Unit"),
        ("fun f(a: () -> ) {}", "() -> <error>"),
        // A parameter's name is never read as its type.
        (
            "fun f(a: context(x: ) () -> Unit) {}",
            "context(<error>) () -> Unit",
        ),
    ] {
        let f = function(text);
        assert_eq!(list(&f.params, |p| ty(&p.type_ref)), kept, "{text}");
    }
}

#[test]
fn a_node_of_another_kind_is_no_type() {
    let text = "class C<T>(val x: List<Int>) where T : A";
    let class = node(text, SyntaxKind::KT_CLASS_DECL);
    assert_eq!(kotlin_type_ref(&class), TypeRef::Error);
    assert!(kotlin_type_arg_list(&class).is_empty());
    assert!(kotlin_type_params(&class).is_empty());
    let params = kotlin_type_params(&node(text, SyntaxKind::KT_TYPE_PARAM_LIST));
    let merged = kotlin_merge_where_constraints(params.to_vec(), &class);
    assert_eq!(merged, params.to_vec(), "no constraint is added");

    let args = kotlin_type_arg_list(&node(text, SyntaxKind::KT_TYPE_ARG_LIST));
    assert_eq!(list(&args, ty), "Int");
}

#[test]
fn a_type_argument_list_reads_each_projection() {
    let text = "val x = f<Int, *, out A?, in @N B, (C) -> D>()";
    let args = kotlin_type_arg_list(&node(text, SyntaxKind::KT_TYPE_ARG_LIST));
    assert_eq!(list(&args, ty), "Int, *, out A?, in [@N] B, (C) -> D");
}

#[test]
fn a_written_type_is_not_null_unless_it_says_so() {
    let p = property("val p: List<Int>");
    let Some(TypeRef::Named {
        nullable,
        type_args,
        ..
    }) = &p.type_ref
    else {
        panic!("{p:?}");
    };
    assert_eq!(*nullable, Nullability::NotNull);
    assert!(
        matches!(&type_args[..], [TypeRef::Named { nullable, .. }] if *nullable == Nullability::NotNull)
    );
}

#[test]
fn type_parameters_keep_variance_bounds_and_reified() {
    for (text, kept) in [
        ("<T>", "T"),
        ("<in T, out U, V>", "in T, out U, V"),
        ("<T : Any>", "T : Any"),
        ("<T : Comparable<T>, U : T?>", "T : Comparable<T>, U : T?"),
        ("<@A T>", "[@A] T"),
        ("<@A(1) @b.B out T : C>", "[@A(1) @b.B] out T : C"),
        ("<@[A B] T>", "[@A @B] T"),
        ("<`in`,>", "in"),
        // The bound's annotations are the bound's.
        ("<T : @A Any>", "T : [@A] Any"),
    ] {
        let item = class(&format!("class C{text}"));
        assert_eq!(params(&item.type_params), kept, "{text}");
    }
    let f = function("inline fun <reified T : Any, U> f() {}");
    assert_eq!(params(&f.type_params), "reified T : Any, U");
    // The deprecated place for them is after the name.
    let f = function("fun f<T : Any>() {}");
    assert_eq!(params(&f.type_params), "T : Any");
}

#[test]
fn a_where_clause_adds_bounds_to_the_parameter_it_names() {
    for (constraints, kept) in [
        ("T : A", "T : A, U : B"),
        ("T : A, T : a.C<U>", "T : A & a.C<U>, U : B"),
        // The bound in the header stays the first.
        ("U : C, T : A", "T : A, U : B & C"),
        ("`U` : C", "T, U : B & C"),
        // Another name bounds nothing, and an unfinished one neither.
        ("X : C", "T, U : B"),
        ("T : ", "T, U : B"),
        ("U : C, T : , T : D", "T : D, U : B & C"),
    ] {
        for declaration in [
            format!("class C<T, U : B> where {constraints}"),
            format!("fun <T, U : B> f() where {constraints}"),
            format!("val <T, U : B> Map<T, U>.p: Int where {constraints}"),
        ] {
            let tree = tree(&declaration);
            let declared = match &tree.items[0] {
                vlie_item_tree::Item::Class(item) => &item.type_params,
                vlie_item_tree::Item::Function(item) => &item.type_params,
                vlie_item_tree::Item::Property(item) => &item.type_params,
                other => panic!("{other:?}"),
            };
            assert_eq!(params(declared), kept, "{declaration}");
        }
    }
    let item = class("class C where T : A");
    assert!(item.type_params.is_empty(), "no parameter to bound");
}

#[test]
fn a_repeated_parameter_name_gives_its_bounds_to_the_first() {
    let item = class("class C<T, T : B> where T : A");
    assert_eq!(params(&item.type_params), "T : A, T : B");
}

#[test]
fn a_deep_type_is_read_whole() {
    let depth = 60;
    let text = format!("{}Int{}", "List<".repeat(depth), ">".repeat(depth));
    let p = property(&format!("val p: {text}"));
    assert_eq!(ty(p.type_ref.as_ref().unwrap()), text);
    let text = format!("{}Unit", "() -> ".repeat(depth));
    let p = property(&format!("val p: {text}"));
    assert_eq!(ty(p.type_ref.as_ref().unwrap()), text);
}
