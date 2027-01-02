// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin visibility of the override that a syntax node declares, and
//! the visibility an override takes from supertypes that are missing, cyclic
//! or met twice.

// The walk resolves supertypes through the entry this crate submits.
use vlie_name_resolution as _;

use vlie_declarations_kotlin::override_visibility::OverrideVisibilityIndex;
use vlie_item_tree::Visibility;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{SourceFile, TestDb};

use crate::jvm_view::View;

fn root(db: &TestDb, file: SourceFile) -> SyntaxNode {
    vlie_parse_queries::queries::full_cst(db.db(), file).cst()
}

/// The declaration that `text` starts in `root`: the largest node there that
/// isn't the file.
fn declaration(root: &SyntaxNode, text: &str) -> SyntaxNode {
    let at = root.text().to_string().find(text).expect("the text given");
    root.descendants()
        .find(|node| {
            usize::from(node.text_range().start()) <= at && node.text().to_string().trim() == text
        })
        .unwrap_or_else(|| panic!("no node is `{text}`"))
}

/// The visibility the index of a file holding `source` gives each of the
/// declarations written as `texts`.
fn visibilities(source: &str, texts: &[&str]) -> Vec<Visibility> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let root = root(&db, file);
    let index = OverrideVisibilityIndex::new(db.db(), file, &root);
    texts
        .iter()
        .map(|text| index.visibility(db.db(), &declaration(&root, text)))
        .collect()
}

/// The index answers in Kotlin's own visibilities, where the projection
/// writes `internal` as `public`.
#[test]
fn an_override_has_the_kotlin_visibility_of_what_it_overrides() {
    let found = visibilities(
        "open class A {\n\
             protected open fun f() {}\n\
             internal open fun g() {}\n\
             open fun h() {}\n\
             protected open val p: Int = 1\n\
         }\n\
         class B : A() {\n\
             override fun f() { }\n\
             override fun g() { }\n\
             override fun h() { }\n\
             override val p: Int = 2\n\
         }",
        &[
            "override fun f() { }",
            "override fun g() { }",
            "override fun h() { }",
            "override val p: Int = 2",
        ],
    );
    assert_eq!(
        found,
        [
            Visibility::Protected,
            Visibility::Internal,
            Visibility::Public,
            Visibility::Protected,
        ]
    );
}

/// The generated `copy` and `componentN` of a data class share its slots, and
/// must not shift the member a node is matched to.
#[test]
fn a_member_is_found_among_generated_and_nested_ones() {
    let found = visibilities(
        "open class A { protected open fun f() {}; internal open fun g() {} }\n\
         data class D(val x: Int, val y: Int) : A() {\n\
             class N : A() { override fun f() { 1 } }\n\
             companion object : A() { override fun g() { 2 } }\n\
             override fun f() { 3 }\n\
             object O { class Deep : A() { override fun g() { 4 } } }\n\
         }\n\
         enum class E { X; interface I { class Last : A() { override fun f() { 5 } } } }",
        &[
            "override fun f() { 1 }",
            "override fun g() { 2 }",
            "override fun f() { 3 }",
            "override fun g() { 4 }",
            "override fun f() { 5 }",
        ],
    );
    assert_eq!(
        found,
        [
            Visibility::Protected,
            Visibility::Internal,
            Visibility::Protected,
            Visibility::Internal,
            Visibility::Protected,
        ]
    );
}

/// A node that declares no class member inherits nothing.
#[test]
fn a_node_the_index_has_no_member_for_is_public() {
    let found = visibilities(
        "open class A { protected open fun f() {} }\n\
         class B : A() {\n\
             override fun f() { fun local() { } }\n\
             constructor(x: Int)\n\
             class Inside\n\
         }\n\
         fun top() { }",
        &[
            "fun local() { }",
            "constructor(x: Int)",
            "class Inside",
            "fun top() { }",
        ],
    );
    assert_eq!(found, [Visibility::Public; 4]);
}

/// Nodes are matched by identity, so another parse of the same text has none
/// of them.
#[test]
fn a_node_of_another_tree_is_public() {
    let source = "open class A { protected open fun f() {} }\n\
                  class B : A() { override fun f() { } }";
    let (mut db, file) = TestDb::single_kotlin(source);
    let (other, _) = db.add_kotlin(source);
    db.seal_workspace();
    let own = root(&db, file);
    let index = OverrideVisibilityIndex::new(db.db(), file, &own);
    let text = "override fun f() { }";
    assert_eq!(
        index.visibility(db.db(), &declaration(&own, text)),
        Visibility::Protected
    );
    let stranger = root(&db, other);
    assert_eq!(
        index.visibility(db.db(), &declaration(&stranger, text)),
        Visibility::Public
    );
}

/// The methods of `Impl` in `source`, as `javap` prints them.
fn methods(source: &str) -> Vec<String> {
    View::of(source).members("Impl")
}

#[test]
fn an_override_of_nothing_is_public() {
    for (what, source) in [
        ("no supertype", "class Impl { override fun f() {} }"),
        (
            "an unresolved supertype",
            "class Impl : Missing() { override fun f() {} }",
        ),
        (
            "a supertype without the member",
            "open class A { protected open fun g() {} }\n\
             class Impl : A() { override fun f() {} }",
        ),
        (
            "a member of another kind",
            "open class A { protected open val f: Int = 1 }\n\
             class Impl : A() { override fun f() {} }",
        ),
        (
            "a member of another arity",
            "open class A { protected open fun f(x: Int) {} }\n\
             class Impl : A() { override fun f() {} }",
        ),
        (
            "a supertype that inherits it from nothing",
            "open class A { override fun f() {} }\n\
             class Impl : A() { override fun f() {} }",
        ),
    ] {
        assert_eq!(methods(source), ["public void f()"], "{what}");
    }
}

/// A class can be met on several paths, and an invalid one can extend itself.
#[test]
fn a_supertype_met_again_ends_the_walk() {
    for (what, source, method) in [
        (
            "a cycle",
            "open class A : B() { override fun f() {} }\n\
             open class B : A() { override fun f() {} }\n\
             class Impl : A() { override fun f() {} }",
            "public void f()",
        ),
        (
            "a class that extends itself",
            "open class Impl : Impl() { override fun f() {} }",
            "public void f()",
        ),
        (
            "a cycle around the answer",
            "open class A : B() { protected override fun f() {} }\n\
             open class B : A() { override fun f() {} }\n\
             class Impl : B() { override fun f() {} }",
            "protected void f()",
        ),
        (
            "a diamond",
            "interface Top { fun f() }\n\
             interface Left : Top { override fun f() }\n\
             interface Right : Top { override fun f() }\n\
             class Impl : Left, Right { override fun f() {} }",
            "public void f()",
        ),
    ] {
        assert_eq!(methods(source), [method], "{what}");
    }
}

/// A bound that leads back to its own parameter erases to nothing, which
/// fits any parameter rather than none.
#[test]
fn a_parameter_of_unknown_type_fits_any() {
    for (what, source) in [
        (
            "bounds that name each other",
            "open class A { protected open fun <T : U, U : T> f(x: T) {} }\n\
             class Impl : A() { override fun <T : U, U : T> f(x: T) {} }",
        ),
        (
            "an unresolved argument of the supertype",
            "open class A<T> { protected open fun f(x: T) {} }\n\
             class Impl : A<Missing>() { override fun f(x: Missing) {} }",
        ),
        (
            "an unresolved type on both sides",
            "open class A { protected open fun f(x: Missing) {} }\n\
             class Impl : A() { override fun f(x: Missing) {} }",
        ),
    ] {
        let found = methods(source);
        assert!(found[0].starts_with("protected "), "{what}: {found:?}");
    }
}

/// A bound is followed through a fixed number of parameters.
#[test]
fn a_long_chain_of_bounds_still_tells_overloads_apart() {
    for links in [2, 5] {
        let chain: Vec<String> = (0..links)
            .map(|i| format!("T{i} : T{}", i + 1))
            .chain([format!("T{links} : Number")])
            .collect();
        let params = chain.join(", ");
        let source = format!(
            "open class A {{\n\
                 protected open fun <{params}> f(x: T0) {{}}\n\
                 open fun f(x: String) {{}}\n\
             }}\n\
             class Impl : A() {{\n\
                 override fun <{params}> f(x: T0) {{}}\n\
                 override fun f(x: String) {{}}\n\
             }}"
        );
        let found = methods(&source);
        assert!(found[0].starts_with("protected "), "{links}: {found:?}");
        assert_eq!(found[1], "public void f(String)", "{links}");
    }
}
