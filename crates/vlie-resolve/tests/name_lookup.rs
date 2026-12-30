// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Mechanism, incremental, bytecode, and malformed-input tests for
//! `vlie-resolve`'s `resolve` module (REQ-9420).

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::{ItemLoc, PackageName};
use vlie_hir::{Expr, FunctionLoc, InnerClass, Path, ScopeIdx, ScopeKind, function_body};
use vlie_resolve::{
    CompletionCandidateKind, Namespace, PathResolution, ResolvedName, StarImport, StarImportSource,
    UseSite, WrittenFacts, class_layers, file_import_map, import_map_with, java_file_scope,
    resolve_callee_in_body, resolve_matching_value_in_body, resolve_name_in_body,
    resolve_name_in_class, resolve_path, resolve_type_ref_to_id, visible_names_at,
};
use vlie_salsa::{DeclOrigin, SourceFile, TestDb, TypeId};

fn func_loc(db: &TestDb, sf: SourceFile, item: u32, member: u32) -> FunctionLoc<'_> {
    FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(item),
        member,
    )
}

fn top_level_type(db: &TestDb, sf: SourceFile, index: u32) -> TypeId<'_> {
    TypeId::new(
        db.db(),
        DeclOrigin::Source(sf.file_id(db.db())),
        vlie_def::compute_fqn(
            sf.file_id(db.db()),
            vlie_def::queries::item_tree(db.db(), sf),
            &ItemLoc::top_level(index),
        ),
    )
}

fn innermost_block_scope<'db>(bws: &vlie_hir::BodyWithSourceMap<'db>) -> ScopeIdx<'db> {
    bws.scopes
        .iter()
        .rfind(|(_, s)| matches!(s.kind, ScopeKind::Block | ScopeKind::Declaration))
        .map(|(idx, _)| idx)
        .unwrap_or(bws.scopes.root)
}

fn path_expr_scope<'db>(bws: &vlie_hir::BodyWithSourceMap<'db>, ident: &str) -> ScopeIdx<'db> {
    bws.body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Path(p) if p.segments.first().is_some_and(|s| s.as_str() == ident) => Some(
                bws.scopes
                    .expr_scopes
                    .get(&id)
                    .copied()
                    .unwrap_or(bws.scopes.root),
            ),
            _ => None,
        })
        .expect("expected path expression for identifier")
}

fn resolve_at<'db>(
    db: &'db TestDb,
    map: &vlie_resolve::FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bws: &vlie_hir::BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    resolve_name_in_body(db.db(), map, func, bws, scope, name, ns, &WrittenFacts)
}

fn lookup_root<'db>(
    db: &'db TestDb,
    sf: SourceFile,
    item: u32,
    member: u32,
    name: &str,
    ns: Namespace,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    let func = func_loc(db, sf, item, member);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    resolve_at(db, &map, func, &bws, bws.scopes.root, name, ns)
}

#[test]
fn explicit_import_visible_names_are_sorted_deterministically() {
    let mut db = TestDb::new();
    for name in ["Zebra", "Alpha", "Middle", "Beta", "Gamma", "Delta"] {
        db.add_java(&format!("package lib; public class {name} {{}}"));
    }
    let (sf, _) = db.add_java(
        "package app; \
         import lib.Zebra; import lib.Alpha; import lib.Middle; \
         import lib.Beta; import lib.Gamma; import lib.Delta; \
         class User { void m() {} }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 0, 0);
    let bws = function_body(db.db(), func);
    let names: Vec<SmolStr> = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Type,
        None,
        &WrittenFacts,
    )
    .into_iter()
    .filter(|c| {
        matches!(
            c.name.as_str(),
            "Zebra" | "Alpha" | "Middle" | "Beta" | "Gamma" | "Delta"
        )
    })
    .map(|c| c.name)
    .collect();
    assert_eq!(
        names,
        vec!["Alpha", "Beta", "Delta", "Gamma", "Middle", "Zebra"],
        "explicit import candidates must not depend on FxHashMap bucket order"
    );
}

#[test]
fn malformed_first_implicit_beyond_on_demand_len_does_not_panic() {
    let (mut db, sf) = TestDb::single_kotlin("package app\nfun f() {}");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0, 0);
    let bws = function_body(db.db(), func);
    let mut map = import_map_with(db.db(), sf, &[]);
    map.on_demand.clear();
    map.first_implicit = 99;

    assert!(
        resolve_at(
            &db,
            &map,
            func,
            &bws,
            bws.scopes.root,
            "Unknown",
            Namespace::Both
        )
        .is_empty()
    );

    let tr = vlie_def::TypeRef::named([], vlie_def::Name::new("Unknown"));
    assert!(resolve_type_ref_to_id(db.db(), &map, &tr).is_none());
}

#[test]
fn java_star_import_protected_ambiguity_and_callee_fallthrough() {
    let mut db = TestDb::new();
    db.add_java(
        "package lib; \
         public interface I1 { public static class Amb {} } \
         public interface I2 { public static class Amb {} } \
         public class Sub implements I1, I2 {} \
         public class Base { \
             public static int INHERITED_CONST = 1; \
             public static int HIDDEN_CONST = 2; \
             protected static class ProtNested {} \
         } \
         public class Outer extends Base { \
             private static int HIDDEN_CONST = 3; \
             public static class DirectNested {} \
         } \
         public class Fields { public static int clash = 1; } \
         public class Methods { public static void clash() {} }",
    );
    let (other_pkg, _) = db.add_java(
        "package app; \
         import lib.Outer.*; \
         import static lib.Outer.*; \
         import static lib.Sub.*; \
         import static lib.Fields.*; \
         import static lib.Methods.*; \
         class User { void m() {} }",
    );
    let (same_pkg, _) = db.add_java(
        "package lib; \
         import static lib.Base.*; \
         class Peer { void m() {} }",
    );
    db.seal_workspace();

    // Cross-package protected member type is not importable on demand (JLS 7.5.2/7.5.4/6.6.2).
    assert!(
        lookup_root(&db, other_pkg, 0, 0, "ProtNested", Namespace::Type).is_empty(),
        "protected member type must not resolve via cross-package star import"
    );
    // Same-package protected member type IS importable on demand.
    assert!(matches!(
        lookup_root(&db, same_pkg, 0, 0, "ProtNested", Namespace::Type).as_slice(),
        [ResolvedName::Type(_)]
    ));

    // Inherited ambiguous static member type is suppressed in lookup, but both
    // distinct candidates are returned by `java_file_scope`.
    let map = file_import_map(db.db(), other_pkg);
    assert!(lookup_root(&db, other_pkg, 0, 0, "Amb", Namespace::Type).is_empty());
    assert_eq!(
        java_file_scope(db.db(), &map, "Amb", Namespace::Type).len(),
        2,
        "java_file_scope must preserve both conflicting inherited static member types"
    );

    // Java callee lookup skips static field `Fields.clash` and reaches `Methods.clash()`.
    let func = func_loc(&db, other_pkg, 0, 0);
    let bws = function_body(db.db(), func);
    let callee = resolve_callee_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "clash",
        &WrittenFacts,
    );
    assert!(
        matches!(callee.as_slice(), [ResolvedName::Member { .. }]),
        "expected Methods.clash() after skipping Fields.clash, got {callee:?}"
    );

    // `visible_names_at` hides `HIDDEN_CONST` (shadowed by private static in Outer),
    // offers `INHERITED_CONST`, and offers star-imported member type `DirectNested`.
    let values: Vec<SmolStr> = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Value,
        None,
        &WrittenFacts,
    )
    .into_iter()
    .map(|c| c.name)
    .collect();
    assert!(values.iter().any(|n| n == "INHERITED_CONST"), "{values:?}");
    assert!(
        !values.iter().any(|n| n == "HIDDEN_CONST"),
        "private static field in Outer must hide Base.HIDDEN_CONST in completion: {values:?}"
    );
    let types: Vec<SmolStr> = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Type,
        None,
        &WrittenFacts,
    )
    .into_iter()
    .map(|c| c.name)
    .collect();
    assert!(types.iter().any(|n| n == "DirectNested"), "{types:?}");
    assert!(
        !types.iter().any(|n| n == "ProtNested"),
        "cross-package protected member type must not appear in completion: {types:?}"
    );
}

#[test]
fn java_file_scope_collects_ambiguous_module_imports() {
    let mut db = TestDb::new();
    db.add_java("package p1; public class Shared {}");
    db.add_java("package p2; public class Shared {}");
    let (sf, _) = db.add_java("package app; class User { void m() {} }");
    db.seal_workspace();

    let mut map = import_map_with(db.db(), sf, &[]);
    for pkg in ["p1", "p2"] {
        map.module_on_demand.push(StarImport {
            source: StarImportSource::Package(PackageName(Box::new([vlie_def::Name::new(pkg)]))),
        });
    }

    let found = java_file_scope(db.db(), &map, "Shared", Namespace::Type);
    assert_eq!(
        found.len(),
        2,
        "java_file_scope must return both conflicting module-import types, got {found:?}"
    );
}

#[test]
fn local_and_anonymous_class_nested_types_resolve_in_body() {
    let (mut db, sf) = TestDb::single_java(
        "interface R { void run(); } \
         class Host { \
             void f() { \
                 class Local { \
                     static class LocalNested {} \
                     void m() {} \
                 } \
                 R r = new R() { \
                     static class AnonNested {} \
                     public void run() {} \
                 }; \
             } \
         }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(1), 0);
    let map = file_import_map(db.db(), sf);

    let local_m = vlie_hir::inner_class_bodies(db.db(), creator, InnerClass::Local(0))[0];
    let local_bws = function_body(db.db(), local_m);
    let local_nested = resolve_at(
        &db,
        &map,
        local_m,
        &local_bws,
        local_bws.scopes.root,
        "LocalNested",
        Namespace::Type,
    );
    assert!(
        matches!(local_nested.as_slice(), [ResolvedName::Type(_)]),
        "expected LocalNested inside local class method, got {local_nested:?}"
    );

    let anon_run = vlie_hir::inner_class_bodies(db.db(), creator, InnerClass::Anonymous(0))[0];
    let anon_bws = function_body(db.db(), anon_run);
    let anon_nested = resolve_at(
        &db,
        &map,
        anon_run,
        &anon_bws,
        anon_bws.scopes.root,
        "AnonNested",
        Namespace::Type,
    );
    assert!(
        matches!(anon_nested.as_slice(), [ResolvedName::Type(_)]),
        "expected AnonNested inside anonymous class method, got {anon_nested:?}"
    );
}

#[test]
fn conditional_pattern_local_and_captured_binding_fall_through_when_rejected() {
    let (mut db, sf) = TestDb::single_java(
        "interface R { void run(); } \
         class A { \
             void m(Object a, Object b) { \
                 if (!(a instanceof String s)) return; \
                 { \
                     if (!(b instanceof String s)) return; \
                     int use = 0; \
                     R r = new R() { public void run() {} }; \
                 } \
             } \
         }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(1), 0);
    let bws = function_body(db.db(), creator);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);

    let s_bindings: Vec<_> = bws
        .body
        .bindings
        .iter()
        .filter_map(|(id, b)| (b.name == "s").then_some(id))
        .collect();
    let [expected_outer_s, expected_inner_s] = s_bindings.as_slice() else {
        panic!("expected exactly two pattern bindings named `s`, got {s_bindings:?}");
    };

    // Same-body conditional local rejected by predicate falls through to outer `s`.
    let inner_found = resolve_at(&db, &map, creator, &bws, scope, "s", Namespace::Value);
    let &[ResolvedName::Local(inner_binding)] = inner_found.as_slice() else {
        panic!("expected inner pattern binding");
    };
    assert_eq!(inner_binding, *expected_inner_s);
    assert_eq!(bws.body.bindings[inner_binding].name, "s");

    let site = UseSite {
        imports: &map,
        func: creator,
        body: &bws,
        scope,
    };
    let outer_found = resolve_matching_value_in_body(db.db(), &site, "s", &WrittenFacts, &|c| {
        *c != ResolvedName::Local(inner_binding)
    });
    let &[ResolvedName::Local(outer_binding)] = outer_found.as_slice() else {
        panic!("expected outer local binding when inner conditional binding is rejected");
    };
    assert_eq!(outer_binding, *expected_outer_s);
    assert_eq!(bws.body.bindings[outer_binding].name, "s");
    assert_ne!(outer_binding, inner_binding);

    // Creator-body captured conditional binding resolves to inner `s` by default
    // and falls through to outer `s` when inner `s` is rejected by the predicate.
    let anon_run = vlie_hir::inner_class_bodies(db.db(), creator, InnerClass::Anonymous(0))[0];
    let anon_bws = function_body(db.db(), anon_run);
    let captured_inner = resolve_at(
        &db,
        &map,
        anon_run,
        &anon_bws,
        anon_bws.scopes.root,
        "s",
        Namespace::Value,
    );
    assert_eq!(
        captured_inner.as_slice(),
        &[ResolvedName::Captured {
            owner: creator,
            binding: *expected_inner_s
        }],
        "unfiltered anonymous-class capture must bind inner pattern binding `s`"
    );
    let anon_site = UseSite {
        imports: &map,
        func: anon_run,
        body: &anon_bws,
        scope: anon_bws.scopes.root,
    };
    let captured_outer =
        resolve_matching_value_in_body(db.db(), &anon_site, "s", &WrittenFacts, &|c| {
            *c != ResolvedName::Captured {
                owner: creator,
                binding: *expected_inner_s,
            }
        });
    assert_eq!(
        captured_outer.as_slice(),
        &[ResolvedName::Captured {
            owner: creator,
            binding: *expected_outer_s
        }],
        "rejected inner captured conditional binding must fall through to outer pattern binding `s`"
    );
}

#[test]
fn negative_dependency_invalidates_scope_answers_memo_when_new_file_is_added() {
    let mut db = TestDb::new();
    let (j_sf, _) = db.add_java("package p; class User { void m() { Object x = Added; } }");
    let (k_sf, _) = db.add_kotlin("package p\nfun use() { val x = Added }");
    db.seal_workspace();

    let nonlocal_lookups = || {
        vlie_resolve::counters::snapshot()
            .into_iter()
            .find(|c| c.name == "nonlocal_lookups")
            .expect("nonlocal_lookups counter is registered")
            .value
    };

    // Query at the actual `Expr::Path("Added")` scope so `scope_answers` holds
    // the negative entry in both Java and Kotlin, and verify the second lookup
    // hits the memo (zero additional `nonlocal_lookups`).
    for (label, sf) in [("Java", j_sf), ("Kotlin", k_sf)] {
        let func = func_loc(&db, sf, 0, 0);
        let bws = function_body(db.db(), func);
        let map = file_import_map(db.db(), sf);
        let scope = path_expr_scope(&bws, "Added");

        let before = nonlocal_lookups();
        assert!(resolve_at(&db, &map, func, &bws, scope, "Added", Namespace::Type).is_empty());
        let after_first = nonlocal_lookups();
        assert!(
            after_first > before,
            "{label}: first lookup should populate scope_answers"
        );
        assert!(resolve_at(&db, &map, func, &bws, scope, "Added", Namespace::Type).is_empty());
        let after_second = nonlocal_lookups();
        assert_eq!(
            after_second, after_first,
            "{label}: second lookup at Expr::Path scope must hit memoized scope_answers"
        );
        assert!(
            !visible_names_at(
                db.db(),
                func,
                scope,
                Namespace::Type,
                Some("Added"),
                &WrittenFacts
            )
            .iter()
            .any(|c| c.name == "Added")
        );
    }

    db.add_java("package p; public class Added {}");
    db.seal_workspace();

    for (label, sf) in [("Java", j_sf), ("Kotlin", k_sf)] {
        let func = func_loc(&db, sf, 0, 0);
        let bws = function_body(db.db(), func);
        let map = file_import_map(db.db(), sf);
        let scope = path_expr_scope(&bws, "Added");
        assert!(
            matches!(
                resolve_at(&db, &map, func, &bws, scope, "Added", Namespace::Type).as_slice(),
                [ResolvedName::Type(_)]
            ),
            "{label}: memoized negative scope_answers must invalidate after adding file"
        );
        assert!(
            visible_names_at(
                db.db(),
                func,
                scope,
                Namespace::Type,
                Some("Added"),
                &WrittenFacts,
            )
            .iter()
            .any(|c| c.name == "Added" && matches!(c.kind, CompletionCandidateKind::Type(_))),
            "{label}: visible_names_in_scope must invalidate after adding file"
        );
    }
}

#[test]
fn class_layers_handles_deep_acyclic_chain_linearly_and_breaks_cycles() {
    let make_local = |name: String, parent: Option<u32>| vlie_hir::LocalClassInfo {
        name: SmolStr::new(name),
        declaration_site: vlie_hir::CstPtr::from_file_range(
            rowan::TextRange::default(),
            vlie_common::SyntaxKind::CLASS_DECL,
            rowan::TextSize::default(),
        ),
        methods: Box::default(),
        bodies: vlie_hir::InnerBodies::default(),
        parent_local_index: parent,
        parent_anonymous_index: None,
        type_params: Box::default(),
        superclass: None,
        interfaces: Box::default(),
        kind: vlie_def::ClassKind::Class,
    };

    // Cyclic parent_local_index terminates cleanly without duplicating layers.
    let cyclic = vlie_hir::Body {
        local_classes: Box::new([
            make_local("L0".into(), Some(1)),
            make_local("L1".into(), Some(0)),
        ]),
        ..Default::default()
    };
    assert_eq!(
        class_layers(&cyclic, InnerClass::Local(0)),
        vec![InnerClass::Local(0), InnerClass::Local(1)]
    );

    // Deep acyclic chain (2,000 nested local classes) runs in O(n) with FxHashSet.
    const DEPTH: usize = 2_000;
    let deep = vlie_hir::Body {
        local_classes: (0..DEPTH)
            .map(|i| {
                let parent = (i + 1 < DEPTH).then_some((i + 1) as u32);
                make_local(format!("L{i}"), parent)
            })
            .collect(),
        ..Default::default()
    };
    let layers = class_layers(&deep, InnerClass::Local(0));
    assert_eq!(layers.len(), DEPTH);
    assert_eq!(layers.first(), Some(&InnerClass::Local(0)));
    assert_eq!(layers.last(), Some(&InnerClass::Local((DEPTH - 1) as u32)));
}

#[test]
fn cyclic_supertypes_and_companions_terminate_safely() {
    let (mut db, sf) = TestDb::single_java(
        "class A extends B { int a; void m() { int x = missing; } } \
         class B extends A { int b; }",
    );
    db.seal_workspace();
    let a = top_level_type(&db, sf, 0);
    let file = sf.file_id(db.db());
    assert_eq!(
        vlie_resolve::members_over_type_closure(db.db(), a, "a", file).len(),
        1
    );
    assert_eq!(
        vlie_resolve::members_over_type_closure(db.db(), a, "b", file).len(),
        1
    );
    assert!(vlie_resolve::members_over_type_closure(db.db(), a, "missing", file).is_empty());

    let (mut kdb, ksf) = TestDb::single_kotlin(
        "open class A : B() { companion object { val ka = 1 }; fun m() {} }\n\
         open class B : A() { companion object { val kb = 2 } }",
    );
    kdb.seal_workspace();
    assert_eq!(
        lookup_root(&kdb, ksf, 0, 1, "kb", Namespace::Value).len(),
        1
    );
    assert!(lookup_root(&kdb, ksf, 0, 1, "missing", Namespace::Value).is_empty());
}

#[test]
fn bytecode_same_package_nested_type_and_qualified_path() {
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
    db.db_mut().set_classpath(cp);
    let (same_pkg, _) = db.add_java("package java.util; class SamePkg { void m() {} }");
    let (user, _) = db.add_java(
        "package app; \
         import java.util.*; \
         import java.util.Map.*; \
         class User { void m() {} }",
    );
    db.seal_workspace();

    // Same-package classpath hit (`java.util.ArrayList` without import).
    let arr = lookup_root(&db, same_pkg, 0, 0, "ArrayList", Namespace::Type);
    let [ResolvedName::Type(arr_tid)] = arr.as_slice() else {
        panic!("expected same-package classpath java.util.ArrayList, got {arr:?}");
    };
    assert_eq!(arr_tid.fqn(db.db()).package.as_str(), "java.util");

    // Package star (`java.util.List`), implicit (`java.lang.String`), and binary nested (`Map.Entry`).
    let map = file_import_map(db.db(), user);
    for (name, expected_pkg) in [
        ("String", "java.lang"),
        ("List", "java.util"),
        ("Entry", "java.util"),
    ] {
        let found = lookup_root(&db, user, 0, 0, name, Namespace::Type);
        let [ResolvedName::Type(tid)] = found.as_slice() else {
            panic!("expected {expected_pkg}.{name}, got {found:?}");
        };
        assert_eq!(tid.fqn(db.db()).package.as_str(), expected_pkg);
        assert_eq!(
            java_file_scope(db.db(), &map, name, Namespace::Type).as_slice(),
            &[ResolvedName::Type(*tid)]
        );
    }

    // `visible_names_at` includes binary nested type `Entry` from `import java.util.Map.*;`.
    let func = func_loc(&db, user, 0, 0);
    let bws = function_body(db.db(), func);
    assert!(
        visible_names_at(
            db.db(),
            func,
            bws.scopes.root,
            Namespace::Type,
            Some("Entry"),
            &WrittenFacts,
        )
        .iter()
        .any(|c| c.name == "Entry" && matches!(c.kind, CompletionCandidateKind::Type(_)))
    );

    // Package-qualified path to a binary nested type (`java.util.Map.Entry`).
    let path = Path {
        segments: Box::new([
            SmolStr::new("java"),
            SmolStr::new("util"),
            SmolStr::new("Map"),
            SmolStr::new("Entry"),
        ]),
    };
    assert!(matches!(
        resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &path, &WrittenFacts),
        PathResolution::Resolved(ref names)
            if matches!(names.as_slice(), [ResolvedName::Type(t)] if t.fqn(db.db()).class_path.as_ref() == ["Map", "Entry"])
    ));
}

#[test]
fn java_and_kotlin_bidirectional_visibility_rules() {
    let mut db = TestDb::new();
    db.add_file_at(
        "src/lib/KDecls.kt",
        "package lib\n\
         class KPublic { companion object { @JvmStatic fun pubFn() {} } }\n\
         internal class KInternal\n\
         private class KPrivate\n\
         fun kTopLevel(): Int = 1",
        Language::Kotlin,
    );
    db.add_file_at(
        "src/lib/JDecls.java",
        "package lib; \
         public class JPublic { \
             public static int PUB = 1; static int PKG = 2; private static int PRIV = 3; \
         } \
         class JPackagePrivate {}",
        Language::Java,
    );
    let (j_other, _) = db.add_file_at(
        "src/app/JavaCaller.java",
        "package app; import lib.*; class JavaCaller { void m() {} }",
        Language::Java,
    );
    let (k_same, _) = db.add_file_at(
        "src/lib/KotlinSamePkg.kt",
        "package lib\nfun m() {}",
        Language::Kotlin,
    );
    let (k_other, _) = db.add_file_at(
        "src/app/KotlinOtherPkg.kt",
        "package app\nimport lib.*\nimport lib.JPublic.*\nfun m() {}",
        Language::Kotlin,
    );
    db.seal_workspace();

    for visible_name in ["KPublic", "KInternal", "KDeclsKt"] {
        assert!(matches!(
            lookup_root(&db, j_other, 0, 0, visible_name, Namespace::Type).as_slice(),
            [ResolvedName::Type(_)]
        ));
    }
    assert!(lookup_root(&db, j_other, 0, 0, "KPrivate", Namespace::Type).is_empty());

    assert!(matches!(
        lookup_root(&db, k_same, 0, 0, "JPackagePrivate", Namespace::Type).as_slice(),
        [ResolvedName::Type(_)]
    ));
    assert!(lookup_root(&db, k_same, 0, 0, "KDeclsKt", Namespace::Type).is_empty());

    assert!(matches!(
        lookup_root(&db, k_other, 0, 0, "JPublic", Namespace::Type).as_slice(),
        [ResolvedName::Type(_)]
    ));
    assert!(matches!(
        lookup_root(&db, k_other, 0, 0, "PUB", Namespace::Value).as_slice(),
        [ResolvedName::Member { .. }]
    ));
    assert!(lookup_root(&db, k_other, 0, 0, "JPackagePrivate", Namespace::Type).is_empty());
    for hidden in ["PKG", "PRIV"] {
        assert!(lookup_root(&db, k_other, 0, 0, hidden, Namespace::Value).is_empty());
    }

    // Class-scope resolution mirrors body resolution for file-level imports
    // and for enclosing nested types shadowing explicit imports (Java & Kotlin).
    let j_map = file_import_map(db.db(), j_other);
    let j_class_kpub = resolve_name_in_class(
        db.db(),
        &j_map,
        j_other.file_id(db.db()),
        &[],
        "KPublic",
        Namespace::Type,
    );
    let j_body_kpub = lookup_root(&db, j_other, 0, 0, "KPublic", Namespace::Type);
    assert_eq!(j_class_kpub, j_body_kpub);
    let [ResolvedName::Type(kpub_tid)] = j_class_kpub.as_slice() else {
        panic!("expected lib.KPublic, got {j_class_kpub:?}");
    };
    assert_eq!(kpub_tid.fqn(db.db()).package.as_str(), "lib");
    assert_eq!(kpub_tid.fqn(db.db()).class_path.as_ref(), ["KPublic"]);

    // Enclosing `Outer.Target` shadows explicit `import other.Target` in both
    // `resolve_name_in_class` and `resolve_name_in_body` (Java and Kotlin).
    let mut sdb = TestDb::new();
    sdb.add_java("package other; public class Target {}");
    let (j_shadow, _) = sdb.add_java(
        "package app; import other.Target; \
         class Outer { static class Target {} void m() {} }",
    );
    let (k_shadow, _) = sdb.add_kotlin(
        "package app\nimport other.Target\n\
         class Outer { class Target; fun m() {} }",
    );
    sdb.seal_workspace();

    for (label, sf, method_idx) in [("Java", j_shadow, 1), ("Kotlin", k_shadow, 1)] {
        let outer_tid = top_level_type(&sdb, sf, 0);
        let map = file_import_map(sdb.db(), sf);
        let class_res = resolve_name_in_class(
            sdb.db(),
            &map,
            sf.file_id(sdb.db()),
            &[outer_tid],
            "Target",
            Namespace::Type,
        );
        let body_res = lookup_root(&sdb, sf, 0, method_idx, "Target", Namespace::Type);
        assert_eq!(
            class_res, body_res,
            "{label}: resolve_name_in_class must agree with resolve_name_in_body for Outer.Target"
        );
        let [ResolvedName::Type(tid)] = class_res.as_slice() else {
            panic!("{label}: expected Outer.Target, got {class_res:?}");
        };
        assert_eq!(tid.fqn(sdb.db()).package.as_str(), "app");
        assert_eq!(tid.fqn(sdb.db()).class_path.as_ref(), ["Outer", "Target"]);
    }
}
