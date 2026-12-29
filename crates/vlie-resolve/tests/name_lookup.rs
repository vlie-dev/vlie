// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression and invariant tests for `vlie-resolve`'s `resolve` module.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::{ItemLoc, PackageName};
use vlie_hir::{FunctionLoc, InnerClass, Path, ScopeKind, function_body};
use vlie_resolve::{
    CompletionCandidateKind, Namespace, PathResolution, ResolvedName, StarImport,
    StarImportSource, WrittenFacts, class_layers, file_import_map, import_map_with,
    java_file_scope, members_over_type_closure, resolve_matching_value_in_body,
    resolve_name_in_body, resolve_name_in_class, resolve_path, resolve_type_ref_to_id,
    visible_names_at,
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

fn innermost_block_scope<'db>(bws: &vlie_hir::BodyWithSourceMap<'db>) -> vlie_hir::ScopeIdx<'db> {
    bws.scopes
        .iter()
        .rfind(|(_, s)| matches!(s.kind, ScopeKind::Block | ScopeKind::Declaration))
        .map(|(idx, _)| idx)
        .unwrap_or(bws.scopes.root)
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
    resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        name,
        ns,
        &WrittenFacts,
    )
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

    let res = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "Unknown",
        Namespace::Both,
        &WrittenFacts,
    );
    assert!(res.is_empty());

    let tr = vlie_def::TypeRef::named([], vlie_def::Name::new("Unknown"));
    assert!(resolve_type_ref_to_id(db.db(), &map, &tr).is_none());
}

#[test]
fn java_type_and_static_star_imports_resolve_nested_types() {
    let mut db = TestDb::new();
    db.add_java(
        "package lib; \
         public class Base { public static class InheritedNested {} } \
         public class Outer extends Base { \
             public static class DirectNested { public static int X = 1; } \
         }",
    );
    let (type_star, _) = db.add_java("package app; import lib.Outer.*; class A { void m() {} }");
    let (static_star, _) =
        db.add_java("package app; import static lib.Outer.*; class B { void m() {} }");
    db.seal_workspace();

    // Type-import-on-demand (`import lib.Outer.*;`) resolves DirectNested.
    let map_a = file_import_map(db.db(), type_star);
    let direct_body = lookup_root(&db, type_star, 0, 0, "DirectNested", Namespace::Type);
    assert!(
        matches!(direct_body.as_slice(), [ResolvedName::Type(_)]),
        "expected DirectNested via type-star import, got {direct_body:?}"
    );
    let direct_scope = java_file_scope(db.db(), &map_a, "DirectNested", Namespace::Type);
    assert!(
        matches!(direct_scope.as_slice(), [ResolvedName::Type(_)]),
        "expected DirectNested in java_file_scope, got {direct_scope:?}"
    );

    // Static-import-on-demand resolves declared and inherited static member types.
    let map_b = file_import_map(db.db(), static_star);
    for name in ["DirectNested", "InheritedNested"] {
        let found = lookup_root(&db, static_star, 0, 0, name, Namespace::Type);
        assert!(
            matches!(found.as_slice(), [ResolvedName::Type(_)]),
            "expected {name} via static-star import, got {found:?}"
        );
        let in_scope = java_file_scope(db.db(), &map_b, name, Namespace::Type);
        assert!(
            matches!(in_scope.as_slice(), [ResolvedName::Type(_)]),
            "expected {name} in java_file_scope via static-star import, got {in_scope:?}"
        );
    }
}

#[test]
fn kotlin_type_star_import_resolves_nested_class_and_hides_private_alias() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package lib\n\
         class Target\n\
         class Outer {\n\
             class Nested { companion object { val v = 1 } }\n\
             private typealias Secret = Target\n\
             typealias PublicAlias = Target\n\
         }",
    );
    let (sf, _) = db.add_kotlin("package app\nimport lib.Outer.*\nfun use() {}");
    db.seal_workspace();

    let nested = lookup_root(&db, sf, 0, 0, "Nested", Namespace::Type);
    assert!(
        matches!(nested.as_slice(), [ResolvedName::Type(_)]),
        "expected Nested via Kotlin class star import, got {nested:?}"
    );

    let public_alias = lookup_root(&db, sf, 0, 0, "PublicAlias", Namespace::Type);
    assert!(
        matches!(public_alias.as_slice(), [ResolvedName::Type(_)]),
        "expected PublicAlias via Kotlin class star import, got {public_alias:?}"
    );

    let secret = lookup_root(&db, sf, 0, 0, "Secret", Namespace::Type);
    assert!(
        secret.is_empty(),
        "private nested typealias must not resolve from another file, got {secret:?}"
    );
}

#[test]
fn java_package_star_and_implicit_imports_resolve_jdk_classpath_types() {
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
    db.db_mut().set_classpath(cp);
    let (sf, _) = db.add_java("package app; import java.util.*; class User { void m() {} }");
    db.seal_workspace();

    let map = file_import_map(db.db(), sf);
    for (name, expected_pkg) in [("String", "java.lang"), ("List", "java.util")] {
        let found = lookup_root(&db, sf, 0, 0, name, Namespace::Type);
        let [ResolvedName::Type(tid)] = found.as_slice() else {
            panic!("expected {expected_pkg}.{name} in resolve_name_in_body, got {found:?}");
        };
        assert_eq!(tid.fqn(db.db()).package.as_str(), expected_pkg);

        let scope_found = java_file_scope(db.db(), &map, name, Namespace::Type);
        let [ResolvedName::Type(scope_tid)] = scope_found.as_slice() else {
            panic!("expected {expected_pkg}.{name} in java_file_scope, got {scope_found:?}");
        };
        assert_eq!(*scope_tid, *tid);
    }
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
fn enclosing_nested_types_resolve_and_shadow_imports_in_java_and_kotlin() {
    let mut db = TestDb::new();
    db.add_java("package other; public class Target {}");
    let (java_sf, _) = db.add_java(
        "package app; \
         import other.Target; \
         class Base { static class Inherited {} } \
         class Outer extends Base { \
             static class Target { public static int K = 1; } \
             void m() {} \
         }",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         import other.Target\n\
         class KOuter {\n\
             class Target\n\
             fun m() {}\n\
         }",
    );
    db.seal_workspace();

    let j_map = file_import_map(db.db(), java_sf);
    let j_outer = top_level_type(&db, java_sf, 1);
    let j_found = lookup_root(&db, java_sf, 1, 1, "Target", Namespace::Type);
    let [ResolvedName::Type(j_tid)] = j_found.as_slice() else {
        panic!("expected Outer.Target, got {j_found:?}");
    };
    assert_eq!(j_tid.fqn(db.db()).class_path.as_ref(), ["Outer", "Target"]);

    let j_class_found = resolve_name_in_class(
        db.db(),
        &j_map,
        java_sf.file_id(db.db()),
        &[j_outer],
        "Target",
        Namespace::Type,
    );
    assert_eq!(j_class_found, j_found);

    let j_inherited = lookup_root(&db, java_sf, 1, 1, "Inherited", Namespace::Type);
    let [ResolvedName::Type(j_inh)] = j_inherited.as_slice() else {
        panic!("expected Base.Inherited, got {j_inherited:?}");
    };
    assert_eq!(
        j_inh.fqn(db.db()).class_path.as_ref(),
        ["Base", "Inherited"]
    );

    let k_found = lookup_root(&db, kt_sf, 0, 1, "Target", Namespace::Type);
    let [ResolvedName::Type(k_tid)] = k_found.as_slice() else {
        panic!("expected KOuter.Target, got {k_found:?}");
    };
    assert_eq!(k_tid.fqn(db.db()).class_path.as_ref(), ["KOuter", "Target"]);
}

#[test]
fn visible_names_includes_outer_enclosing_members_and_inherited_static_star_imports() {
    let mut db = TestDb::new();
    db.add_java("package lib; public class Base { public static int INHERITED_CONST = 1; }");
    db.add_java("package lib; public class Util extends Base {}");
    let (sf, _) = db.add_java(
        "package app; \
         import static lib.Util.*; \
         class Outer { \
             int outerField; \
             class Inner { int innerField; void m() {} } \
         }",
    );
    db.seal_workspace();

    let inner_func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc {
            top_level: 0,
            nesting: Box::new([1]),
        },
        1,
    );
    let bws = function_body(db.db(), inner_func);
    let visible: Vec<SmolStr> = visible_names_at(
        db.db(),
        inner_func,
        bws.scopes.root,
        Namespace::Value,
        None,
        &WrittenFacts,
    )
    .into_iter()
    .map(|c| c.name)
    .collect();
    for expected in ["innerField", "outerField", "INHERITED_CONST"] {
        assert!(
            visible.iter().any(|n| n == expected),
            "expected {expected} in {visible:?}"
        );
    }
}

#[test]
fn member_closure_shadows_primitive_array_function_and_type_var_array_overrides() {
    let (mut db, sf) = TestDb::single_java(
        "class Str {} \
         class Base<T> { void f(T x) {} void g(T[] xs) {} } \
         class Sub extends Base<int[]> { void f(int[] x) {} } \
         class StrSub extends Base<Str> { void g(Str[] xs) {} } \
         class Outer { static class T {} } \
         class ObjBase { void k(Object x) {} } \
         class QualSub<T> extends ObjBase { void k(Outer.T x) {} }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());

    let f_hits = members_over_type_closure(db.db(), top_level_type(&db, sf, 2), "f", file);
    assert_eq!(f_hits.len(), 1, "Sub.f(int[]) must shadow Base<int[]>.f(T): {f_hits:?}");

    let g_hits = members_over_type_closure(db.db(), top_level_type(&db, sf, 3), "g", file);
    assert_eq!(g_hits.len(), 1, "StrSub.g(Str[]) must shadow Base<Str>.g(T[]): {g_hits:?}");

    let k_hits = members_over_type_closure(db.db(), top_level_type(&db, sf, 6), "k", file);
    assert_eq!(k_hits.len(), 2, "QualSub.k(Outer.T) must not erase Outer.T as T: {k_hits:?}");

    let (mut kdb, ksf) = TestDb::single_kotlin(
        "open class Base<T> { open fun h(f: T) {} }\n\
         class Sub : Base<(Int) -> String>() { override fun h(f: (Int) -> String) {} }",
    );
    kdb.seal_workspace();
    let h_hits = members_over_type_closure(
        kdb.db(),
        top_level_type(&kdb, ksf, 1),
        "h",
        ksf.file_id(kdb.db()),
    );
    assert_eq!(
        h_hits.len(),
        1,
        "Sub.h((Int) -> String) must shadow Base<(Int) -> String>.h(T): {h_hits:?}"
    );
}

#[test]
fn conditional_pattern_local_rejected_by_predicate_falls_through_to_outer_local() {
    let (mut db, sf) = TestDb::single_java(
        "class A { \
             void m(Object a, Object b) { \
                 if (!(a instanceof String s)) return; \
                 { if (!(b instanceof String s)) return; int use = 0; } \
             } \
         }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 0, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);
    let scope = innermost_block_scope(&bws);

    let unfiltered = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        scope,
        "s",
        Namespace::Value,
        &WrittenFacts,
    );
    let [ResolvedName::Local(inner_binding)] = unfiltered.as_slice() else {
        panic!("expected inner pattern binding, got {unfiltered:?}");
    };

    let site = vlie_resolve::UseSite {
        imports: &map,
        func,
        body: &bws,
        scope,
    };
    let filtered = resolve_matching_value_in_body(db.db(), &site, "s", &WrittenFacts, &|c| {
        *c != ResolvedName::Local(*inner_binding)
    });
    let [ResolvedName::Local(outer_binding)] = filtered.as_slice() else {
        panic!("expected outer binding when inner conditional binding is rejected: {filtered:?}");
    };
    assert_ne!(outer_binding, inner_binding);
    assert_eq!(bws.body.bindings[*outer_binding].name, "s");
}

#[test]
fn java_resolve_path_hides_private_nested_type_across_files() {
    let mut db = TestDb::new();
    db.add_java("package a; public class Outer { private static class Secret {} }");
    let (sf, _) = db.add_java("package b; import a.Outer; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0, 0);
    let bws = function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let path = Path {
        segments: Box::new([SmolStr::new("Outer"), SmolStr::new("Secret")]),
    };
    assert_eq!(
        resolve_path(db.db(), &map, func, &bws, bws.scopes.root, &path, &WrittenFacts),
        PathResolution::Unresolved
    );
}

#[test]
fn negative_dependency_invalidates_when_new_file_is_added() {
    let mut db = TestDb::new();
    let (j_sf, _) = db.add_java("package p; class User { void m() { Object x = Added; } }");
    let (k_sf, _) = db.add_kotlin("package p\nfun use() { val x = Added }");
    db.seal_workspace();

    for sf in [j_sf, k_sf] {
        let func = func_loc(&db, sf, 0, 0);
        let bws = function_body(db.db(), func);
        let map = file_import_map(db.db(), sf);
        let scope = innermost_block_scope(&bws);
        assert!(resolve_name_in_body(
            db.db(),
            &map,
            func,
            &bws,
            scope,
            "Added",
            Namespace::Type,
            &WrittenFacts,
        )
        .is_empty());
        assert!(!visible_names_at(
            db.db(),
            func,
            scope,
            Namespace::Type,
            Some("Added"),
            &WrittenFacts,
        )
        .iter()
        .any(|c| c.name == "Added"));
    }

    db.add_java("package p; public class Added {}");
    db.seal_workspace();

    for sf in [j_sf, k_sf] {
        let func = func_loc(&db, sf, 0, 0);
        let bws = function_body(db.db(), func);
        let map = file_import_map(db.db(), sf);
        let scope = innermost_block_scope(&bws);
        assert!(matches!(
            resolve_name_in_body(
                db.db(),
                &map,
                func,
                &bws,
                scope,
                "Added",
                Namespace::Type,
                &WrittenFacts,
            )
            .as_slice(),
            [ResolvedName::Type(_)]
        ));
        assert!(visible_names_at(
            db.db(),
            func,
            scope,
            Namespace::Type,
            Some("Added"),
            &WrittenFacts,
        )
        .iter()
        .any(|c| c.name == "Added" && matches!(c.kind, CompletionCandidateKind::Type(_))));
    }
}

#[test]
fn cyclic_supertypes_companions_and_local_class_layers_terminate_safely() {
    let (mut db, sf) = TestDb::single_java(
        "class A extends B { int a; void m() { int x = missing; } } \
         class B extends A { int b; }",
    );
    db.seal_workspace();
    let a = top_level_type(&db, sf, 0);
    let file = sf.file_id(db.db());
    assert_eq!(members_over_type_closure(db.db(), a, "a", file).len(), 1);
    assert_eq!(members_over_type_closure(db.db(), a, "b", file).len(), 1);
    assert!(members_over_type_closure(db.db(), a, "missing", file).is_empty());

    let (mut kdb, ksf) = TestDb::single_kotlin(
        "open class A : B() { companion object { val ka = 1 }; fun m() {} }\n\
         open class B : A() { companion object { val kb = 2 } }",
    );
    kdb.seal_workspace();
    assert_eq!(lookup_root(&kdb, ksf, 0, 1, "kb", Namespace::Value).len(), 1);
    assert!(lookup_root(&kdb, ksf, 0, 1, "missing", Namespace::Value).is_empty());

    let make_local = |name: &str, parent: u32| vlie_hir::LocalClassInfo {
        name: SmolStr::new(name),
        declaration_site: vlie_hir::CstPtr {
            kind: vlie_common::SyntaxKind::CLASS_DECL,
            range: rowan::TextRange::default(),
        },
        methods: Box::default(),
        bodies: vlie_hir::InnerBodies::default(),
        parent_local_index: Some(parent),
        parent_anonymous_index: None,
        type_params: Box::default(),
        superclass: None,
        interfaces: Box::default(),
        kind: vlie_def::ClassKind::Class,
    };
    let mut body = vlie_hir::Body::default();
    body.local_classes = Box::new([make_local("L0", 1), make_local("L1", 0)]);
    assert_eq!(
        class_layers(&body, InnerClass::Local(0)),
        vec![InnerClass::Local(0), InnerClass::Local(1)]
    );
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

    // Java reading Kotlin across packages: sees KPublic, KInternal (JVM public), KDeclsKt; not KPrivate.
    for visible_name in ["KPublic", "KInternal", "KDeclsKt"] {
        assert!(
            matches!(
                lookup_root(&db, j_other, 0, 0, visible_name, Namespace::Type).as_slice(),
                [ResolvedName::Type(_)]
            ),
            "Java must see {visible_name}"
        );
    }
    assert!(lookup_root(&db, j_other, 0, 0, "KPrivate", Namespace::Type).is_empty());

    // Kotlin in same package sees Java package-private class; not KDeclsKt facade.
    assert!(matches!(
        lookup_root(&db, k_same, 0, 0, "JPackagePrivate", Namespace::Type).as_slice(),
        [ResolvedName::Type(_)]
    ));
    assert!(lookup_root(&db, k_same, 0, 0, "KDeclsKt", Namespace::Type).is_empty());

    // Kotlin across packages sees JPublic and PUB; not JPackagePrivate, PKG, or PRIV.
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
        assert!(
            lookup_root(&db, k_other, 0, 0, hidden, Namespace::Value).is_empty(),
            "Kotlin across packages must not see Java {hidden}"
        );
    }
}
