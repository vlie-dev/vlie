// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A written type that names nothing, or an enum entry: kotlinc's
//! `UNRESOLVED_REFERENCE` of a type and `ENUM_ENTRY_AS_TYPE`.

use vlie_analysis_declarations_kotlin::semantic::resolution::{
    KotlinUnresolvedTypeRefCheck, in_scope_type_param_names, is_type_node, tested_bare_name,
};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind::{KEnumEntryAsType, KUnresolvedTypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

use crate::marked::{Expected, Fixture, reports_of};

/// The classes the sources name, in the package of the sources.
const KNOWN: &str = "open class Known
interface Face
class Box<T>
open class Base { open class Nest }
enum class Top { T { class Z }; class Inner }
typealias Al = Top
typealias Fn = () -> Known\n";

const PKG: &str = "package lib.inner\nclass Far\nenum class Hue { RED }\n";

fn fixture() -> Fixture {
    Fixture::new(|| Box::new(KotlinUnresolvedTypeRefCheck))
        .with("Known.kt", KNOWN)
        .with("Far.kt", PKG)
}

/// Assert that each source reports the marked names as unresolved.
#[track_caller]
fn unresolved(sources: &[&str]) {
    for source in sources {
        let names: Vec<[&str; 1]> = source
            .split('«')
            .skip(1)
            .map(|rest| [rest.split('»').next().unwrap().trim_matches('`')])
            .collect();
        let expected: Vec<Expected<'_>> = names
            .iter()
            .map(|args| (KUnresolvedTypeRef, &args[..]))
            .collect();
        fixture().reports(source, &expected);
    }
}

#[test]
fn every_position_of_a_declaration_type_is_resolved() {
    unresolved(&[
        "fun f(x: «Gone») {}",
        "fun f(x: Known) {}",
        "fun f(): «Gone»? = null",
        "fun f(): Known = Known()",
        "fun «Gone».f() {}",
        "fun Known.f() {}",
        "val x: «Gone»? = null",
        "val «Gone».x: Known get() = Known()",
        "class C(x: «Gone», val y: «Lost»)",
        "class C : «Gone»()",
        "class C : Known(), «Gone»",
        "object O : «Gone»",
        "val o = object : «Gone» {}",
        "class C : «Gone» by Known()",
        "class C<T : «Gone»>",
        "class C<T> where T : «Gone»",
        "fun <T : «Gone»> f() {}",
        "typealias A = «Gone»",
        "typealias A = Known",
        "class C { constructor(x: «Gone») }",
        "fun f(x: Face) { val y: «Gone»? = null }",
    ]);
}

#[test]
fn a_cast_and_a_type_test_resolve_their_type() {
    unresolved(&[
        "fun f(x: Known) = x as «Gone»",
        "fun f(x: Known) = x as? «Gone»",
        "fun f(x: Known) = x as Known",
        "fun f(x: Known) = x is «Gone»",
        "fun f(x: Known) = x !is «Gone»",
        "fun f(x: Known) = when (x) { is «Gone» -> x; is Known -> x; else -> x }",
        // A value condition names no type.
        "fun f(x: Known) = when (x) { gone -> x; else -> x }",
    ]);
}

/// The wrappers of a type are never the unresolved name, and each name in them
/// is asked about once.
#[test]
fn each_name_inside_a_type_is_resolved_once() {
    unresolved(&[
        "fun f(x: («Gone»)) {}",
        "fun f(x: («Gone»)?) {}",
        "fun f(x: Box<«Gone»>) {}",
        "fun f(x: Box<in «Gone»>) {}",
        "fun f(x: Box<*>) {}",
        "fun f(x: Box<Box<out «Gone»>>) {}",
        "fun f(x: «Gone»<«Lost»>) {}",
        "fun f(x: («Gone») -> «Lost») {}",
        "fun f(x: (a: «Gone») -> Known) {}",
        "fun f(x: «Gone».(«Lost») -> Known) {}",
        "fun f(x: suspend («Gone») -> Known) {}",
        "fun <T> f(x: T & «Gone») {}",
        "fun f(x: () -> («Gone») -> Known) {}",
        "fun f(x: «`Gone`») {}",
    ]);
}

/// Annotations are resolved by another check, and a default value is an
/// expression.
#[test]
fn a_type_does_not_answer_for_its_annotation_or_default() {
    unresolved(&[
        "fun f(x: @Missing Known) {}",
        "fun f(@Missing x: Known = gone()) {}",
        "@Missing class C",
        "val x = gone<Known>()",
    ]);
}

#[test]
fn a_type_parameter_in_scope_is_resolved() {
    unresolved(&[
        "fun <T> f(x: T): T = x",
        "fun <T, R> T.f(x: Box<R>) {}",
        "val <T> T.x: T get() = this",
        "class C<T>(x: T) { fun f(y: T) {} }",
        "class C<T> { inner class D { fun f(x: T) {} } }",
        "typealias A<T> = Box<T>",
        "fun <T> f() { fun g(x: T) {} }",
        "class C<`T T`> { fun f(x: `T T`) {} }",
        "fun <T> f(x: T) {}\nfun g(x: «T») {}",
        "class C<T>\nfun f(x: «T») {}",
        "fun f(x: «T») { fun <T> g() {} }",
        // A type parameter has no classes in it.
        "class C<T> { fun f(x: T.«Gone») {} }",
    ]);
}

/// The type parameter of a class names nothing in its companion object. As a
/// member's receiver it has a report of its own, which this check leaves.
#[test]
fn the_receiver_of_a_companion_member_is_left_to_its_own_check() {
    unresolved(&[
        "class C<T> { companion object { fun T.f() {} } }",
        "class C<T> { companion object { val T.x: Known get() = Known() } }",
        "class C<T> { companion object { fun «Gone».f() {} } }",
        "class C { companion object { fun «T».f() {} } }",
    ]);
}

#[test]
fn a_qualified_name_is_resolved_as_a_whole() {
    unresolved(&[
        "fun f(x: lib.inner.Far) {}",
        "fun f(x: lib.inner.«Gone») {}",
        "fun f(x: lib.«Far») {}",
        "fun f(x: gone.«Far») {}",
        "fun f(x: Base.Nest) {}",
        "fun f(x: Base.«Gone») {}",
        "fun Base.«Gone».f() {}",
        "fun lib.inner.«Gone».f() {}",
        "fun f(x: Base.Nest.«Gone») {}",
        "fun f(x: Box<Known>.«Gone»<«Lost»>) {}",
        "import lib.inner.Far\nfun f(x: Far) {}",
        "import lib.inner.*\nfun f(x: Far) {}",
        "import lib.inner.Far as Near\nfun f(x: Near, y: «Far») {}",
        // An alias gives no access to what its class declares.
        "fun f(x: Al.«T») {}",
        "fun f(x: Top.«Gone») {}",
        "fun f(x: Top.Inner) {}",
    ]);
}

/// A class named in the class around it is a head like one at the top level:
/// what it doesn't declare is unresolved.
#[test]
fn a_nested_head_does_not_hide_the_unresolved_rest() {
    unresolved(&[
        "class C { class N\n fun f(x: N.«Gone») {} }",
        "class C { class N\n fun f(x: N) {} }",
        "class C { class N { class M }\n fun f(x: N.M) {} }",
        "class C { object O { class M }\n fun f(x: O.M, y: O.«Gone») {} }",
        "class C { companion object { class N }\n fun f(x: N.«Gone») {} }",
        "class C : Base() { fun f(x: Nest) {} }",
        "class C : Base() { fun f(x: Nest.«Gone») {} }",
        "class C { class N\n class D { fun f(x: N.«Gone») {} } }",
    ]);
}

/// A name is declared by a block, a class body, its companion or a supertype,
/// each in its own extent.
#[test]
fn a_local_or_nested_declaration_is_resolved() {
    unresolved(&[
        "fun f() { class L\n val x: L? = null }",
        "fun f() { val x: «L»? = null\n class L }",
        "fun f() { class L }\nfun g(x: «L») {}",
        "fun f() { typealias A = Known\n val x: A? = null }",
        "fun f() { class L { inner class M }\n val x: L.M? = null }",
        // A member of a local class isn't modeled, so it is never reported.
        "fun f() { class L\n val x: L.Gone? = null }",
        "fun f(x: «N») {}\nclass C { class N }",
        "class C(x: N) { class N }",
        "class C<T : «N»> { class N }",
        "class C : «N»() { open class N }",
        "class C { interface N\n companion object { fun f(x: N) {} } }",
        "class C { typealias A = Known\n fun f(x: A) {} }",
        "class C { typealias A = Base\n fun f(x: A.«Nest») {} }",
    ]);
}

/// A declared alias that stands for no class is a binding all the same.
#[test]
fn an_alias_is_a_binding_whatever_it_stands_for() {
    unresolved(&[
        "fun f(x: Fn) {}",
        "typealias A = «Gone»\nfun f(x: A) {}",
        "typealias A = («Gone») -> Known\nfun f(x: A) {}",
    ]);
}

/// An alias of a class that is on a cycle is unresolved at the types that close
/// the cycle, where kotlinc reports it too, and nowhere else.
#[test]
fn an_alias_on_a_cycle_is_unresolved_where_it_closes_the_cycle() {
    unresolved(&[
        "class C { typealias A = «A»\n fun f(x: A) {} }",
        "class C { typealias A = C.«A» }",
        "class C { typealias A = «B»\n typealias B = «A»\n fun f(x: A, y: B) {} }",
        "class C { typealias A = Known\n typealias B = A }",
        // A name of the cycle outside of it is a declared one.
        "class C { typealias A = «A»\n typealias B = A }",
        "class C { typealias A = «A»\n val x: A? = null }",
        "typealias A = A.«Nest»",
        "class C : C.«A»() { typealias A = Known }",
    ]);
}

/// Assert that each source gives the listed reports at its marks.
#[track_caller]
fn entries(cases: &[(&str, &[Expected<'_>])]) {
    for (source, expected) in cases {
        fixture().reports(source, expected);
    }
}

#[test]
fn an_enum_entry_is_no_type() {
    const TOP: Expected<'_> = (KEnumEntryAsType, &["Top"]);
    entries(&[
        ("fun f(x: Top.«T») {}", &[TOP]),
        ("fun f(x: Known) = x is Top.«T»", &[TOP]),
        ("fun f(x: Box<Top.«T»>) {}", &[TOP]),
        ("fun f(x: Top) {}", &[]),
        (
            "fun f(x: Top.«Gone») {}",
            &[(KUnresolvedTypeRef, &["Gone"])],
        ),
        // A bare entry, or what an entry declares, is only unresolved.
        ("fun f(x: «T») {}", &[(KUnresolvedTypeRef, &["T"])]),
        ("fun f(x: Top.T.«Z») {}", &[(KUnresolvedTypeRef, &["Z"])]),
        (
            "fun f(x: lib.inner.Hue.«RED») {}",
            &[(KEnumEntryAsType, &["Hue"])],
        ),
        (
            "import lib.inner.Hue as Tint\nfun f(x: Tint.«RED») {}",
            &[(KEnumEntryAsType, &["Tint"])],
        ),
    ]);
}

/// The qualifier is looked up where it is written, so an enum of the class
/// around the type, its companion or a supertype counts.
#[test]
fn an_entry_of_a_nested_enum_is_found_in_the_lexical_scope() {
    const E: Expected<'_> = (KEnumEntryAsType, &["E"]);
    entries(&[
        ("class C { enum class E { A }\n fun f(x: E.«A») {} }", &[E]),
        (
            "class C { enum class E { A }\n fun f(x: E.«B») {} }",
            &[(KUnresolvedTypeRef, &["B"])],
        ),
        (
            "class C { object O { enum class E { A } }\n fun f(x: O.E.«A») {} }",
            &[E],
        ),
        (
            "class C { companion object { enum class E { A } }\n fun f(x: E.«A») {} }",
            &[E],
        ),
        (
            "class C { enum class E { A }\n class D { fun f(x: E.«A») {} } }",
            &[E],
        ),
        ("class C { enum class E { A } }\nfun f(x: C.E.«A») {}", &[E]),
        // The nearer class of the name has no entry.
        (
            "enum class E { A }\nclass C { class E\n fun f(x: E.«A») {} }",
            &[(KUnresolvedTypeRef, &["A"])],
        ),
        // A class member named like an entry is a type.
        ("class C { class E { class A }\n fun f(x: E.A) {} }", &[]),
    ]);
}

#[test]
fn an_unfinished_type_has_no_name_to_resolve() {
    let fixture = fixture().malformed();
    for source in ["fun f(x: ) {}", "val x:", "fun f(x: Box<>) {}", "class C :"] {
        fixture.silent(source);
    }
}

/// With context-sensitive resolution the type of the tested value can give a
/// bare tested name its class, so inference reports it instead.
#[test]
fn a_bare_tested_name_waits_for_the_type_of_the_value() {
    let sensitive = fixture().flag("-Xcontext-sensitive-resolution");
    for source in [
        "fun f(x: Known) = x is Gone",
        "fun f(x: Known) = x is Gone?",
        "fun f(x: Known) = when (x) { is Gone -> x; else -> x }",
    ] {
        sensitive.silent(source);
    }
    let gone: &[Expected<'_>] = &[(KUnresolvedTypeRef, &["Gone"])];
    for source in [
        "fun f(x: Known) = x is lib.«Gone»",
        "fun f(x: Known) = x is «Gone»<*>",
        "fun f(x: Known) = x is Box<«Gone»>",
        "fun f(x: Known) = x as «Gone»",
        "fun f(x: «Gone») {}",
    ] {
        sensitive.reports(source, gone);
        fixture().reports(source, gone);
    }
}

/// The syntax tree of the Kotlin `source`.
fn tree(source: &str) -> SyntaxNode {
    let (db, file) = TestDb::single_kotlin(source);
    vlie_parse_queries::queries::full_cst(db.db(), file).cst()
}

fn user_type(root: &SyntaxNode, text: &str) -> SyntaxNode {
    root.descendants()
        .filter(|node| node.kind() == SyntaxKind::KT_USER_TYPE)
        .find(|node| node.text().to_string().trim() == text)
        .expect("the written type")
}

#[test]
fn a_tested_bare_name_gives_the_test_around_it() {
    for (source, name, test) in [
        ("val a = x is Gone", "Gone", Some(SyntaxKind::KT_IS_EXPR)),
        ("val a = x !is Gone", "Gone", Some(SyntaxKind::KT_IS_EXPR)),
        ("val a = x is (Gone)?", "Gone", Some(SyntaxKind::KT_IS_EXPR)),
        (
            "val a = when (x) { is Gone -> 1 }",
            "Gone",
            Some(SyntaxKind::KT_WHEN_CONDITION),
        ),
        ("val a = x is a.Gone", "a.Gone", None),
        ("val a = x is Gone<*>", "Gone<*>", None),
        ("val a = x is Box<Gone>", "Gone", None),
        ("val a = x as Gone", "Gone", None),
        ("val a: Gone = x", "Gone", None),
    ] {
        let found = tested_bare_name(&user_type(&tree(source), name)).map(|node| node.kind());
        assert_eq!(found, test, "`{name}` in `{source}`");
    }
}

/// The names of every list around a position count, and no list beside it.
#[test]
fn the_type_parameters_in_scope_are_those_of_the_declarations_around() {
    for (source, expected) in [
        ("fun <A, B> f(x: Here) {}", &["A", "B"][..]),
        ("class C<A> { fun <B> f(x: Here) {} }", &["A", "B"]),
        (
            "class C<A> { inner class D<B> { val x: Here } }",
            &["A", "B"],
        ),
        ("fun <A> f() { fun <B> g(x: Here) {} }", &["A", "B"]),
        ("typealias X<A> = Here", &["A"]),
        ("fun <A> f() {}\nfun g(x: Here) {}", &[]),
        ("class C<A>\nval x: Here = 1", &[]),
        ("fun f(x: Here) {}", &[]),
    ] {
        let root = tree(source);
        let mut names: Vec<String> = in_scope_type_param_names(&user_type(&root, "Here"))
            .into_iter()
            .collect();
        names.sort_unstable();
        assert_eq!(
            names, expected,
            "type parameters around `Here` in `{source}`"
        );
    }
}

#[test]
fn a_type_node_is_one_of_the_written_type_forms() {
    for (source, kind) in [
        ("val x: A", SyntaxKind::KT_USER_TYPE),
        ("val x: A?", SyntaxKind::KT_NULLABLE_TYPE),
        ("val x: () -> A", SyntaxKind::KT_FUNCTION_TYPE),
        ("val x: (A)", SyntaxKind::KT_PAREN_TYPE),
        (
            "fun <T> f(x: T & Any) {}",
            SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE,
        ),
    ] {
        let root = tree(source);
        let found = root.descendants().any(|node| node.kind() == kind);
        assert!(found, "a {kind:?} in `{source}`");
        assert!(is_type_node(kind), "{kind:?}");
    }
    for kind in [
        SyntaxKind::KT_NAME_REF,
        SyntaxKind::KT_TYPE_ARG_LIST,
        SyntaxKind::KT_TYPE_PROJECTION,
        SyntaxKind::KT_RECEIVER_TYPE,
        SyntaxKind::KT_PARAM,
    ] {
        assert!(!is_type_node(kind), "{kind:?}");
    }
}

/// A name is resolved against the files as they are: declaring it, renaming it,
/// or making an enum of its qualifier changes the report.
#[test]
fn a_report_follows_the_declarations_of_another_file() {
    let mut db = TestDb::new();
    let (types, _) = db.add_file_at("Types.kt", "", Language::Kotlin);
    let (file, _) = db.add_file_at("Main.kt", "fun f(x: E.A) {}", Language::Kotlin);
    db.seal_workspace();
    let unresolved = vec![(11, 12, KUnresolvedTypeRef, vec!["A".to_string()])];
    let entry = vec![(11, 12, KEnumEntryAsType, vec!["E".to_string()])];
    for (text, expected) in [
        ("class E", &unresolved),
        ("class E { class A }", &vec![]),
        ("class E { class B }", &unresolved),
        ("enum class E { A }", &entry),
        ("enum class E { B }", &unresolved),
        ("object E { object A }", &vec![]),
        ("package e\nclass E { class A }", &unresolved),
        ("package E\nclass A", &vec![]),
    ] {
        db.set_file_text(types, text);
        let found = reports_of(&db, file, Box::new(KotlinUnresolvedTypeRefCheck));
        assert_eq!(&found, expected, "after the edit to `{text}`");
    }
}

/// Every place that can write a type against every place that can declare one:
/// a name is resolved exactly where its declaration is in scope.
#[test]
fn a_declaration_is_in_scope_of_the_places_inside_it() {
    // The source with each place that a type is written at, and the places
    // that see a class declared at the numbered position.
    const PLACES: &str = "#0
fun top(x: $0) { val y: $1? = null\n #1\n val z: $2? = null\n run { val w: $3? = null } }
class C { #2\n fun member(x: $4) {}
  class D { #3\n fun nested(x: $5) {} }
  companion object { #4\n fun shared(x: $6) {} } }
class Sub : Base() { fun inherited(x: $7) {} }
open class Base { #5 }";
    let seen: [&[usize]; 6] = [
        &[0, 1, 2, 3, 4, 5, 6, 7],
        &[2, 3],
        &[4, 5, 6],
        &[5],
        &[4, 5, 6],
        &[7],
    ];
    for (declared, sees) in seen.iter().enumerate() {
        let mut source = PLACES.to_string();
        for position in 0..seen.len() {
            let text = if position == declared { "class N" } else { "" };
            source = source.replace(&format!("#{position}"), text);
        }
        let mut count = 0;
        for place in 0..8 {
            let found = sees.contains(&place);
            count += usize::from(!found);
            let text = if found { "N" } else { "«N»" };
            source = source.replace(&format!("${place}"), text);
        }
        let expected = vec![(KUnresolvedTypeRef, &["N"][..]); count];
        fixture().reports(&source, &expected);
    }
}
