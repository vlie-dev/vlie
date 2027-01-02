// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes that type names in Kotlin bodies denote: a local class hides
//! an indexed class of its name from its declaration to the end of its block,
//! and has no identity that a check could take for the indexed one.

use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_declarations_kotlin::ClassifierLookup;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::token_at_offset;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

/// A package of the classes that the local ones are named like.
const INDEXED: &str = "package q
    class S { class Inside }
    class Inside
    class Nest
    open class Base { class Nest; private class Secret; companion object { class InCompanion } }
    open class Sub : Base()
    interface Face { class Nest }
    class Secret
    typealias Alias = S
";

/// The source without its marks, and where each marked text starts.
fn unmark(source: &str) -> (String, Vec<u32>) {
    let mut text = String::new();
    let mut starts = Vec::new();
    for c in source.chars() {
        match c {
            '«' => starts.push(u32::try_from(text.len()).unwrap()),
            '»' => {}
            _ => text.push(c),
        }
    }
    (text, starts)
}

/// Asserts that the marked types of `source` resolve to `expected` in order,
/// an empty name for a type that names no indexed class.
#[track_caller]
fn names(source: &str, expected: &[&str]) {
    let (text, starts) = unmark(&format!("package q\n{source}"));
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(&text);
    db.add_kotlin(INDEXED);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let found: Vec<String> = starts
        .iter()
        .map(|&start| {
            let ty = token_at_offset(&root, start.into())
                .right_biased()
                .and_then(|token| {
                    // The outermost type that starts here, all of a qualified
                    // one, and not a type that this one is an argument of.
                    let first = |n: &SyntaxNode| {
                        n.descendants_with_tokens()
                            .filter_map(|e| e.into_token())
                            .find(|t| !t.kind().is_trivia())
                    };
                    token
                        .parent_ancestors()
                        .filter(|n| n.kind() == SyntaxKind::KT_USER_TYPE)
                        .filter(|n| first(n).as_ref() == Some(&token))
                        .last()
                })
                .expect("a type at the mark");
            let written = vlie_item_tree::kotlin_type_ref(&ty);
            let resolved = cx.resolve_type_ref_at(&ty, &written);
            if let Some(class) = resolved {
                assert!(
                    matches!(
                        cx.classifier_at(&ty, &written),
                        Some(ClassifierLookup::Class { type_id, .. }) if type_id == class
                    ),
                    "both lookups agree on {ty} in {source}"
                );
            }
            resolved.map_or_else(String::new, |class| class.fqn(cx.db()).display())
        })
        .collect();
    assert_eq!(found, expected, "in {source}");
}

#[test]
fn a_local_class_hides_the_indexed_class_of_its_name() {
    names("fun f() { class S; val x: «S» }", &[""]);
    names("fun f() { interface S; val x: «S» }", &[""]);
    names("fun f() { class T; val x: «S» }", &["q.S"]);
}

#[test]
fn every_kind_of_body_has_local_classes() {
    for body in [
        "val x = run { class S; val y: «S» }",
        "val x: Int get() { class S; val y: «S»; return 1 }",
        "var x: Int = 1; set(v) { class S; val y: «S» }",
        "class C { init { class S; val y: «S» } }",
        "class C { constructor() { class S; val y: «S» } }",
        "class C { fun f() { class S; val y: «S» } }",
        "val x = fun() { class S; val y: «S» }",
        "val x = object { fun f() { class S; val y: «S» } }",
    ] {
        names(body, &[""]);
        names(&body.replace("class S;", ""), &["q.S"]);
    }
}

#[test]
fn a_local_class_is_in_scope_from_its_declaration() {
    names("fun f() { val x: «S»; class S; val y: «S» }", &["q.S", ""]);
    names("fun f() { class L : «S»; class S }", &["q.S"]);
    // Its own header and body included.
    names(
        "fun f() { class S(val x: «S») : Comparable<«S»> { val y: «S» } }",
        &["", "", ""],
    );
}

#[test]
fn a_local_class_is_hidden_again_after_its_block() {
    names(
        "fun f() { if (true) { class S; val x: «S» }; val y: «S» }",
        &["", "q.S"],
    );
    names(
        "fun f(i: Int) { when (i) { 1 -> { class S }; else -> { val y: «S» } } }",
        &["q.S"],
    );
    names("fun f() { class S }\nfun g(x: «S») {}", &["q.S"]);
}

#[test]
fn a_nested_body_sees_the_local_class_around_it() {
    names("fun f() { class S; run { val x: «S» } }", &[""]);
    names("fun f() { class S; fun g(x: «S») {} }", &[""]);
    names("fun f() { class S; class L { val x: «S» } }", &[""]);
    names("fun f() { class S; object { val x: «S» } }", &[""]);
}

#[test]
fn a_name_through_a_local_class_is_not_read_in_the_indexed_one() {
    names("fun f() { class S; val x: «S.Inside» }", &[""]);
    names("fun f() { val x: «S.Inside» }", &["q.S.Inside"]);
    names(
        "fun f() { class S { inner class Inside }; val x: «S.Inside» }",
        &[""],
    );
}

#[test]
fn the_indexed_class_lends_a_local_one_no_members() {
    names("fun f() { class S { val x: «Inside» } }", &["q.Inside"]);
    names("fun f() { class S(val x: «Inside») }", &["q.Inside"]);
    names(
        "fun f() { class S { inner class Inside; val x: «Inside» } }",
        &[""],
    );
}

#[test]
fn a_member_class_of_a_body_hides_an_indexed_one() {
    names("val x = object { inner class S; val y: «S» }", &[""]);
    names("fun f() { class L { val y: «S»; inner class S } }", &[""]);
    // The header comes before the members are in scope.
    names(
        "fun f() { class L : Comparable<«S»> { inner class S } }",
        &["q.S"],
    );
    names(
        "fun f() { class L { inner class S }; val y: «S» }",
        &["q.S"],
    );
}

#[test]
fn a_local_class_has_the_classes_of_its_superclass_in_scope() {
    names(
        "fun f() { class L : Base() { val x: «Nest» } }",
        &["q.Base.Nest"],
    );
    names("val x = object : Sub() { val x: «Nest» }", &["q.Base.Nest"]);
    names(
        "fun f() { class L : Base { constructor() : super(); val x: «Nest» } }",
        &["q.Base.Nest"],
    );
    names(
        "fun f() { open class K : Base(); class L : K() { val x: «Nest» }; val y: «L.Nest» }",
        &["q.Base.Nest", ""],
    );
    names(
        "fun f() { open class K { inner class S }; class L : K() { val x: «S» } }",
        &[""],
    );
    // An interface passes none on, nor does a class what it keeps private.
    names("fun f() { class L : Face { val x: «Nest» } }", &["q.Nest"]);
    names(
        "fun f() { class L : Base() { val x: «Secret» } }",
        &["q.Secret"],
    );
    names("fun f() { class L : Base() { val x: «S» } }", &["q.S"]);
    names("fun f() { class L : «Nest», Base() }", &["q.Nest"]);
}

#[test]
fn a_cycle_of_local_superclasses_ends() {
    names(
        "fun f() { open class S : S() { val x: «Nest» } }",
        &["q.Nest"],
    );
}

#[test]
fn a_type_parameter_hides_what_is_further_out() {
    let source = "fun <S> f() { val x: «S»; class S; val y: «S» }";
    names(source, &["", ""]);
    let local_at = |source: &str| {
        let (text, starts) = unmark(source);
        let (mut db, file) = TestDb::single_kotlin(&text);
        db.seal_workspace();
        let cx = SemanticContext::new(db.db(), file);
        let root = cx.cst_root();
        starts
            .iter()
            .map(|&start| {
                let token = token_at_offset(&root, start.into()).right_biased().unwrap();
                cx.local_type_in_scope(&token.parent().unwrap(), "S")
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(local_at(source), [false, true]);
    assert_eq!(
        local_at("fun f() { class S; fun <S> g(x: «S») {}; val y: «S» }"),
        [false, true]
    );
    assert_eq!(
        local_at("fun f() { class S; class L<S> { val x: «S» } }"),
        [false]
    );
    // A member class that isn't inner has no parameter of the class around it.
    assert_eq!(
        local_at("fun f() { class S; class L<S> { class M { val x: «S» } } }"),
        [true]
    );
}

#[test]
fn a_local_class_hides_an_alias() {
    let (text, starts) =
        unmark("package q\nfun f() { val a: «Alias»; class Alias; val b: «Alias» }");
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(&text);
    db.add_kotlin(INDEXED);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let aliases: Vec<bool> = starts
        .iter()
        .map(|&start| {
            let token = token_at_offset(&root, start.into()).right_biased().unwrap();
            let ty = token
                .parent_ancestors()
                .find(|n| n.kind() == SyntaxKind::KT_USER_TYPE)
                .unwrap();
            let written = vlie_item_tree::kotlin_type_ref(&ty);
            cx.type_alias_loc_at(&ty, &written).is_some()
        })
        .collect();
    assert_eq!(aliases, [true, false]);
}

#[test]
fn a_local_class_is_never_taken_for_an_indexed_one() {
    let source = "class S { class Inside { companion object } }
        fun f() { class S { inner class Inside } }
        val x = object { inner class S }
        val y = run { class S }
        class Outer { init { class S } }";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let declared: Vec<String> = cx
        .cst_root()
        .descendants()
        .filter(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            )
        })
        .map(|n| declared_class(&cx, &n).map_or_else(String::new, |c| c.fqn(cx.db()).display()))
        .collect();
    assert_eq!(
        declared,
        [
            "S",
            "S.Inside",
            "S.Inside.Companion",
            "",
            "",
            "",
            "",
            "Outer",
            ""
        ]
    );
}

#[test]
fn names_in_deeply_nested_objects_are_read_once_for_each_superclass() {
    // Reading the superclass of each object again for every one inside it
    // would double the work with each level.
    let depth = 40;
    let source = format!(
        "val x = {}val y: «Nest»{}",
        "object : Base() { val z = ".repeat(depth) + "object : Base() { ",
        " }".repeat(depth + 1)
    );
    names(&source, &["q.Base.Nest"]);
}
