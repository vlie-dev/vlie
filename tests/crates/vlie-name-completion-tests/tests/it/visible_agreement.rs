// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names a scope lists are the names it resolves, in every scope of every
//! body of a set of programs that reuse a few names at every level.

use std::collections::BTreeSet;

use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{FunctionLoc, ScopeIdx, function_body};
use vlie_item_tree::MemberItem;
use vlie_name_completion::{CompletionCandidate, CompletionCandidateKind};
use vlie_name_resolution::resolve::enclosing::with_held_instances;
use vlie_name_resolution::{
    Namespace, ResolvedName, WrittenFacts, enclosing_type_ids, file_import_map,
    members_over_type_closure, resolve_callee_in_body,
};
use vlie_salsa::Language::{self, Java, Kotlin, KotlinScript};
use vlie_salsa::{Db, DeclOrigin, TestDb};

use crate::common::{resolve_name_in_body, visible_names_at};

/// Libraries every program sees: a Java class and a Kotlin package, which
/// have the names the programs use.
const LIBRARY: &[(Language, &str)] = &[
    (
        Java,
        "package j; public interface I { int a = 1; int i = 2; static void s() {} void t(); }",
    ),
    (
        Java,
        "package j; public class B implements I { public static int b; public int c; \
         protected int d; int e; private int g; public static void a() {} public void t() {} \
         public void h() {} public static class T {} public class U {} }",
    ),
    (
        Kotlin,
        "package k\nval a = 1\nfun b() {}\nclass T\n\
         open class C { val c = 1; private val d = 1; protected val e = 1; class U\n\
         companion object { val g = 1; fun h() {} } }\n\
         interface D { val i: Int; companion object { val j = 1 }; class W }",
    ),
];

const PROGRAMS: &[(Language, &str)] = &[
    (
        Java,
        "import static j.B.*; import j.*; class A { int a; void b() { int c = a; { int d = 1; } } \
         class T { int c; void a(int b) { for (int e = 0; ; ) { int g = e; } } } }",
    ),
    (
        Java,
        "class A extends j.B { int i; void h(int t) { new j.B() { int t; void c() { int a = 1; \
         new Object() { int h; void d(int b) { int i = b; } }; } }; } \
         static class T extends j.B { int h; void e() { int g = 1; } } }",
    ),
    (
        Java,
        "class A { int a; void m(int b) { class L { int b; class N { int c; void a() { \
         int d = b; } } void b() {} } enum E { c, d; void g() { int h = 1; } } } \
         enum F { a, e; void i() {} } interface G { int c = 1; default void a() { int t = c; } } }",
    ),
    (
        Java,
        "import static j.I.a; class A { void a(Object o) { if (o instanceof String b) { \
         int c = 1; } if (!(o instanceof String d)) return; int e = 1; \
         Runnable r = () -> { int g = 1; }; switch (o) { case String h -> { int i = 1; } \
         default -> {} } } }",
    ),
    (
        Kotlin,
        "import k.*\nval c = 1\nclass A { val a = 1; fun b(c: Int) { val d = a; run { val e = d } }\n\
         companion object { val g = 1; fun c() { val h = g } }\n\
         inner class N { val b = 1; fun a() { val d = b } } }",
    ),
    (
        Kotlin,
        "import k.a\nclass A : k.C() { val a = 1; fun f(b: Int) { val x = object : k.C() {\n\
         val b = 1; fun h(d: Int) { val i = 1 } } } }",
    ),
    (
        Kotlin,
        "import j.B.*\nclass A : j.B() { val a = 1; fun j.B.m(b: Int) { val x = b }\n\
         companion object { val b = 1; val i = 1 } }",
    ),
    (
        Kotlin,
        "import k.D\nenum class A { a, b; val c = 1; fun d() { val e = c } }\n\
         object O : D { override val i = 1; val a = 1; class N { val c = 1; fun b() { val d = a } } }\n\
         fun k.C.c(d: Int) { fun e() { val g = 1 } }\nfun D.i() { val a = 1 }",
    ),
    (
        Kotlin,
        "open class P { open fun a(x: P) {}; val b = 1 }\n\
         class A : P() { fun a(x: A) { val c = 1 }; fun b() {}; init { val d = 1 } }\n\
         fun <X> X.g() where X : P, X : k.D { val h = 1 }",
    ),
    (
        KotlinScript,
        "val a = 1\nfun b(c: Int) { val d = a }\nclass A { val b = 1; fun c() { val e = b } }",
    ),
];

/// Names only one program has are left out of the search for missing ones.
const NAMES: &[&str] = &[
    "a", "b", "c", "d", "e", "g", "h", "i", "j", "m", "s", "t", "x",
];

fn as_resolved<'db>(db: &'db dyn Db, candidate: &CompletionCandidate<'db>) -> ResolvedName<'db> {
    match candidate.kind {
        CompletionCandidateKind::Local(binding) => ResolvedName::Local(binding),
        CompletionCandidateKind::Captured { owner, binding } => {
            ResolvedName::Captured { owner, binding }
        }
        CompletionCandidateKind::TopLevel { file, item_index } => {
            let source = db.lookup_file(file).expect("the declaring file");
            let tree = vlie_item_tree::queries::item_tree(db, source);
            match tree.items[item_index as usize] {
                vlie_item_tree::Item::Function(_) => ResolvedName::TopLevelFn { file, item_index },
                _ => ResolvedName::ScriptProperty { file, item_index },
            }
        }
        CompletionCandidateKind::Member {
            owner,
            member_index,
        } => ResolvedName::Member {
            owner,
            member_index,
        },
        CompletionCandidateKind::Extension {
            receiver,
            member_index,
        } => ResolvedName::Extension {
            receiver,
            member_index,
        },
        CompletionCandidateKind::Type(class) => ResolvedName::Type(class),
    }
}

fn is_method<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, name: &ResolvedName<'db>) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = *name
    else {
        return false;
    };
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return matches!(members[member_index as usize], MemberItem::Method(_));
    }
    vlie_declaration_index::type_decl_from(db, func.file(db), owner)
        .member(db, member_index)
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
}

/// Call `visit` with every scope of every body of each program.
fn for_each_scope(
    mut visit: impl for<'db> FnMut(&'db TestDb, &str, FunctionLoc<'db>, ScopeIdx<'db>),
) {
    let mut visited = 0;
    for &(language, source) in PROGRAMS {
        let mut db = TestDb::new();
        for &(language, text) in LIBRARY {
            db.add_file_lang(text, language);
        }
        let (sf, _) = db.add_file_lang(source, language);
        db.seal_workspace();
        for func in vlie_hir_queries::file_functions(db.db(), sf) {
            let body = function_body(db.db(), func);
            for (scope, _) in body.scopes.iter() {
                visit(&db, source, func, scope);
                visited += 1;
            }
        }
    }
    assert!(visited > 100, "the programs have many scopes: {visited}");
}

#[test]
fn every_listed_name_resolves_to_what_is_listed() {
    for_each_scope(|db, source, func, scope| {
        let db = db.db();
        let sf = db.lookup_file(func.file(db)).expect("the file");
        let imports = file_import_map(db, sf);
        let body = function_body(db, func);
        for ns in [Namespace::Value, Namespace::Type] {
            for candidate in visible_names_at(db, func, scope, ns, None) {
                let listed = as_resolved(db, &candidate);
                // No library declares the built-in types here, which a list
                // models, as `UInt`, and only a type's own resolution finds.
                if matches!(listed, ResolvedName::Type(t)
                    if t.fqn(db).package.split('.').next() == Some("kotlin"))
                {
                    continue;
                }
                let name = candidate.name.as_str();
                let found = if is_method(db, func, &listed) {
                    resolve_callee_in_body(db, &imports, func, &body, scope, name, &WrittenFacts)
                } else {
                    resolve_name_in_body(db, &imports, func, &body, scope, name, ns)
                };
                assert!(
                    found.contains(&listed),
                    "`{name}` is listed as {listed:?} and resolves to {found:?} in {source}"
                );
            }
        }
    });
}

/// Whether `name` is a top-level declaration of another file that a package
/// brings in. Completion finds those by its index of packages, not by scope.
fn is_of_a_package<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, name: &ResolvedName<'db>) -> bool {
    match *name {
        ResolvedName::TopLevelFn { file, .. } | ResolvedName::ScriptProperty { file, .. } => {
            file != func.file(db)
        }
        ResolvedName::Member { owner, .. } => {
            let class = vlie_declaration_index::type_decl_from(db, func.file(db), owner);
            class.is_kotlin_file_facade(db) && owner.origin(db) != DeclOrigin::Source(func.file(db))
        }
        _ => false,
    }
}

/// Whether only a class whose instance the body doesn't hold has `name`, which
/// then resolves for the report of the access alone.
fn is_out_of_reach<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, name: &str) -> bool {
    let file = func.file(db);
    let enclosing = enclosing_type_ids(db, func);
    let has = |class| !members_over_type_closure(db, class, name, file).is_empty();
    let (held, unheld): (Vec<_>, Vec<_>) =
        with_held_instances(db, file, &enclosing).partition(|(_, held)| *held);
    !held.iter().any(|&(class, _)| has(class)) && unheld.iter().any(|&(class, _)| has(class))
}

#[test]
fn every_name_that_resolves_is_listed() {
    for_each_scope(|db, source, func, scope| {
        let db = db.db();
        let sf = db.lookup_file(func.file(db)).expect("the file");
        let imports = file_import_map(db, sf);
        let body = function_body(db, func);
        let listed: BTreeSet<String> = visible_names_at(db, func, scope, Namespace::Value, None)
            .iter()
            .map(|candidate| candidate.name.to_string())
            .collect();
        for &name in NAMES {
            let found =
                resolve_callee_in_body(db, &imports, func, &body, scope, name, &WrittenFacts);
            if !listed.contains(name)
                && !found.is_empty()
                && (found.iter().all(|found| is_of_a_package(db, func, found))
                    || (sf.language(db).is_kotlin() && is_out_of_reach(db, func, name)))
            {
                continue;
            }
            assert_eq!(
                listed.contains(name),
                !found.is_empty(),
                "`{name}` resolves to {found:?} in {source}"
            );
        }
    });
}

#[test]
fn a_list_repeats_no_name() {
    for_each_scope(|db, source, func, scope| {
        for ns in [Namespace::Value, Namespace::Type, Namespace::Both] {
            let names = visible_names_at(db.db(), func, scope, ns, None);
            let distinct: BTreeSet<_> = names.iter().map(|c| c.name.as_str()).collect();
            assert_eq!(distinct.len(), names.len(), "{ns:?} in {source}");
        }
    });
}

/// A prefix takes a part of the whole list in its order, and the empty one
/// takes all of it.
#[test]
fn a_prefix_keeps_the_order_of_the_whole_list() {
    for_each_scope(|db, source, func, scope| {
        for ns in [Namespace::Value, Namespace::Both] {
            let whole = visible_names_at(db.db(), func, scope, ns, None);
            for prefix in ["", "a", "T", "zz"] {
                let expected: Vec<_> = whole
                    .iter()
                    .filter(|c| c.name.starts_with(prefix))
                    .cloned()
                    .collect();
                assert_eq!(
                    visible_names_at(db.db(), func, scope, ns, Some(prefix)),
                    expected,
                    "{prefix:?} of {ns:?} in {source}"
                );
            }
        }
    });
}
