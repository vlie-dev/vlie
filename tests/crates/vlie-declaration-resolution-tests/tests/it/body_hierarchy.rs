// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked hierarchy and body resolution for Java and Kotlin local and
//! anonymous classes (REQ-6216).

use vlie_declaration_resolution::{
    Namespace, ResolvedName, file_import_map, resolved_interfaces, resolved_nested_type,
    resolved_nested_types, resolved_superclass, resolved_supertypes_complete,
};
use vlie_name_resolution::{
    UseSite, WrittenFacts, resolve_callee_in_body, resolve_extension_in_body, resolve_name_in_body,
};
use vlie_salsa::{Db, Language, TestDb, TypeId};

fn ty<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id(db, package, name)
        .unwrap_or_else(|| panic!("missing test declaration {package}.{name}"))
}

fn nested<'db>(db: &'db dyn Db, owner: TypeId<'db>, name: &str) -> Option<TypeId<'db>> {
    resolved_nested_type(
        db,
        owner,
        vlie_salsa::Name::new(db, smol_str::SmolStr::new(name)),
    )
}

#[test]
fn java_local_and_anonymous_classes_resolve_imported_module_star_and_inherited_nested() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/lib/module-info.java",
        "module lib { exports api; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/lib/api/ModBase.java",
        "package api; public class ModBase { public static class ModNested {} }",
        Language::Java,
    );
    db.add_java(
        "package starpkg;\n\
         public class StarBase {\n\
             public static class Inherited {}\n\
         }\n\
         public interface Marker {}",
    );
    db.add_file_at(
        "/w/app/module-info.java",
        "module app { requires lib; }",
        Language::Java,
    );
    let (file, _) = db.add_file_at(
        "/w/app/Host.java",
        "package app;\n\
         import module lib;\n\
         import starpkg.*;\n\
         class Host {\n\
             void f() {\n\
                 class Local extends StarBase implements Marker {\n\
                     class Child extends Inherited {}\n\
                 }\n\
                 class ModLocal extends ModBase {\n\
                     class ModChild extends ModNested {}\n\
                 }\n\
                 Object anon = new StarBase() {\n\
                     Object nested = new Inherited() {};\n\
                 };\n\
                 Object modAnon = new ModBase() {};\n\
             }\n\
         }",
        Language::Java,
    );
    db.seal_workspace();
    let db = db.db();
    let star_base = ty(db, "starpkg", "StarBase");
    let marker = ty(db, "starpkg", "Marker");
    let inherited = nested(db, star_base, "Inherited").unwrap();
    let mod_base = ty(db, "api", "ModBase");
    let mod_nested = nested(db, mod_base, "ModNested").unwrap();

    let funcs = vlie_hir_queries::file_functions(db, file);
    let f_func = funcs
        .iter()
        .copied()
        .find(|&func| {
            vlie_hir_queries::function_body(db, func)
                .body
                .local_classes
                .iter()
                .any(|info| info.name == "Local")
        })
        .unwrap();
    let f_body = &vlie_hir_queries::function_body(db, f_func).body;
    let local_by = |name| {
        let idx = f_body
            .local_classes
            .iter()
            .position(|info| info.name == name)
            .unwrap();
        vlie_hir_queries::local_class_type_id(db, f_body, f_func, idx as u32).unwrap()
    };
    let local = local_by("Local");
    let child = local_by("Child");
    let mod_local = local_by("ModLocal");
    let mod_child = local_by("ModChild");
    let anon = vlie_hir_queries::anonymous_class_type_id(db, f_func, 0);
    let mod_anon = vlie_hir_queries::anonymous_class_type_id(db, f_func, 1);

    assert_eq!(resolved_superclass(db, local), Some(star_base));
    assert_eq!(resolved_interfaces(db, local).as_ref(), [marker]);
    assert!(resolved_supertypes_complete(db, local));
    assert_eq!(nested(db, local, "Inherited"), Some(inherited));
    assert_eq!(resolved_superclass(db, child), Some(inherited));
    assert_eq!(resolved_superclass(db, mod_local), Some(mod_base));
    assert_eq!(resolved_superclass(db, mod_child), Some(mod_nested));
    assert_eq!(resolved_superclass(db, anon), Some(star_base));
    assert_eq!(nested(db, anon, "Inherited"), Some(inherited));
    assert_eq!(resolved_superclass(db, mod_anon), Some(mod_base));

    let nested_anon = vlie_hir_queries::file_field_initializers(db, file)
        .into_iter()
        .chain(funcs)
        .find_map(|func| {
            let body = &vlie_hir_queries::function_body(db, func).body;
            let idx = body.anonymous_classes.iter().position(|info| {
                matches!(
                    info.base_type.unannotated(),
                    vlie_item_tree::TypeRef::Named { name, .. } if name.as_str() == "Inherited"
                )
            })?;
            Some(vlie_hir_queries::anonymous_class_type_id(
                db, func, idx as u32,
            ))
        })
        .unwrap();
    assert_eq!(resolved_superclass(db, nested_anon), Some(inherited));
}

#[test]
fn kotlin_local_and_object_classes_resolve_imported_default_bare_and_unresolved_clauses() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nopen class Any");
    db.add_kotlin("package kotlin.collections\nopen class DefaultBase\ninterface DefaultMarker");
    db.add_kotlin(
        "package lib\n\
         open class Base {\n\
             open class Inherited\n\
         }\n\
         interface Marker",
    );
    let (file, _) = db.add_kotlin(
        "package app\n\
         import lib.Base\n\
         import lib.Marker\n\
         fun f() {\n\
             class Local : Marker, Base() {\n\
                 class Child : Inherited()\n\
             }\n\
             class DefaultLocal : DefaultMarker, DefaultBase()\n\
             val obj = object : Marker, Base() {}\n\
             val defaultObj = object : DefaultMarker, DefaultBase() {}\n\
             val bare = object { fun x() = 1 }\n\
             val unresolved = object : Missing() {}\n\
             val mixedMissingClass = object : Marker, Missing() {}\n\
             val mixedKnownClass = object : Base(), Missing {}\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let any = ty(db, "kotlin", "Any");
    let base = ty(db, "lib", "Base");
    let marker = ty(db, "lib", "Marker");
    let inherited = nested(db, base, "Inherited").unwrap();
    let default_base = ty(db, "kotlin.collections", "DefaultBase");
    let default_marker = ty(db, "kotlin.collections", "DefaultMarker");

    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|&func| {
            !vlie_hir_queries::function_body(db, func)
                .body
                .local_classes
                .is_empty()
        })
        .unwrap();
    let body = &vlie_hir_queries::function_body(db, func).body;
    let local_by = |name| {
        let idx = body
            .local_classes
            .iter()
            .position(|info| info.name == name)
            .unwrap();
        vlie_hir_queries::local_class_type_id(db, body, func, idx as u32).unwrap()
    };
    let local = local_by("Local");
    let child = local_by("Child");
    let default_local = local_by("DefaultLocal");
    let obj = vlie_hir_queries::anonymous_class_type_id(db, func, 0);
    let default_obj = vlie_hir_queries::anonymous_class_type_id(db, func, 1);
    let bare = vlie_hir_queries::anonymous_class_type_id(db, func, 2);
    let unresolved = vlie_hir_queries::anonymous_class_type_id(db, func, 3);
    let mixed_missing_class = vlie_hir_queries::anonymous_class_type_id(db, func, 4);
    let mixed_known_class = vlie_hir_queries::anonymous_class_type_id(db, func, 5);

    assert_eq!(resolved_superclass(db, local), Some(base));
    assert_eq!(resolved_interfaces(db, local).as_ref(), [marker]);
    assert!(resolved_supertypes_complete(db, local));
    assert_eq!(nested(db, local, "Inherited"), Some(inherited));
    assert_eq!(resolved_superclass(db, child), Some(inherited));

    assert_eq!(resolved_superclass(db, default_local), Some(default_base));
    assert_eq!(
        resolved_interfaces(db, default_local).as_ref(),
        [default_marker]
    );
    assert!(resolved_supertypes_complete(db, default_local));

    assert_eq!(resolved_superclass(db, obj), Some(base));
    assert_eq!(resolved_interfaces(db, obj).as_ref(), [marker]);
    assert!(resolved_supertypes_complete(db, obj));
    assert_eq!(nested(db, obj, "Inherited"), Some(inherited));

    assert_eq!(resolved_superclass(db, default_obj), Some(default_base));
    assert_eq!(
        resolved_interfaces(db, default_obj).as_ref(),
        [default_marker]
    );
    assert!(resolved_supertypes_complete(db, default_obj));

    assert_eq!(resolved_superclass(db, bare), Some(any));
    assert!(resolved_interfaces(db, bare).is_empty());
    assert!(resolved_supertypes_complete(db, bare));

    assert_eq!(resolved_superclass(db, unresolved), None);
    assert!(resolved_interfaces(db, unresolved).is_empty());
    assert!(!resolved_supertypes_complete(db, unresolved));

    assert_eq!(resolved_superclass(db, mixed_missing_class), None);
    assert_eq!(
        resolved_interfaces(db, mixed_missing_class).as_ref(),
        [marker]
    );
    assert!(!resolved_supertypes_complete(db, mixed_missing_class));

    assert_eq!(resolved_superclass(db, mixed_known_class), Some(base));
    assert!(resolved_interfaces(db, mixed_known_class).is_empty());
    assert!(!resolved_supertypes_complete(db, mixed_known_class));
}

#[test]
fn inner_method_type_parameter_shadows_outer_class_across_java_and_kotlin_body_classes() {
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(
        "class T {}\n\
         class U {}\n\
         class Host {\n\
             void f() {\n\
                 class Outer {\n\
                     <T> void g() {\n\
                         class LocalInner extends T {}\n\
                         class LocalOther extends U {}\n\
                     }\n\
                 }\n\
                 Object anon = new Object() {\n\
                     <T> void h() {\n\
                         class AnonInner extends T {}\n\
                         class AnonOther extends U {}\n\
                     }\n\
                 };\n\
             }\n\
         }",
    );
    let (kt_file, _) = db.add_kotlin(
        "package k\n\
         open class KT\n\
         open class KU\n\
         fun f() {\n\
             class Outer {\n\
                 fun <KT> g() {\n\
                     class KLocalInner : KT()\n\
                     class KLocalOther : KU()\n\
                 }\n\
             }\n\
             val obj = object {\n\
                 fun <KT> h() {\n\
                     class KAnonInner : KT()\n\
                     class KAnonOther : KU()\n\
                 }\n\
             }\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();

    let find_local = |file, name: &str| {
        vlie_hir_queries::file_functions(db, file)
            .into_iter()
            .find_map(|func| {
                let body = &vlie_hir_queries::function_body(db, func).body;
                let idx = body
                    .local_classes
                    .iter()
                    .position(|info| info.name == name)?;
                vlie_hir_queries::local_class_type_id(db, body, func, idx as u32)
            })
            .unwrap_or_else(|| panic!("missing local class {name}"))
    };

    assert_eq!(
        resolved_superclass(db, find_local(java_file, "LocalInner")),
        None
    );
    assert_eq!(
        resolved_superclass(db, find_local(java_file, "LocalOther")),
        Some(ty(db, "", "U"))
    );
    assert_eq!(
        resolved_superclass(db, find_local(java_file, "AnonInner")),
        None
    );
    assert_eq!(
        resolved_superclass(db, find_local(java_file, "AnonOther")),
        Some(ty(db, "", "U"))
    );

    assert_eq!(
        resolved_superclass(db, find_local(kt_file, "KLocalInner")),
        None
    );
    assert_eq!(
        resolved_superclass(db, find_local(kt_file, "KLocalOther")),
        Some(ty(db, "k", "KU"))
    );
    assert_eq!(
        resolved_superclass(db, find_local(kt_file, "KAnonInner")),
        None
    );
    assert_eq!(
        resolved_superclass(db, find_local(kt_file, "KAnonOther")),
        Some(ty(db, "k", "KU"))
    );
}

#[test]
fn body_resolution_uses_hierarchy_queries_for_local_and_anonymous_classes() {
    let mut db = TestDb::new();
    db.add_java(
        "package lib;\n\
         public class Base {\n\
             public int baseField;\n\
             public void baseMethod() {}\n\
             public static class Nested {\n\
                 public void nestedMethod() {}\n\
             }\n\
         }",
    );
    let (java_file, _) = db.add_java(
        "package app;\n\
         import lib.Base;\n\
         class Host {\n\
             void f() {\n\
                 class Local extends Base {\n\
                     void use() { int x = baseField; baseMethod(); }\n\
                 }\n\
                 Object anon = new Base() {\n\
                     void outer() {\n\
                         Object inner = new Nested() {\n\
                             void callNested() { nestedMethod(); }\n\
                         };\n\
                     }\n\
                 };\n\
             }\n\
         }",
    );
    db.add_kotlin(
        "package klib\n\
         open class KBase {\n\
             val baseProp: Int = 1\n\
             fun baseFun() {}\n\
         }",
    );
    let (kt_file, _) = db.add_kotlin(
        "package kapp\n\
         import klib.KBase\n\
         fun f() {\n\
             class KLocal : KBase() {\n\
                 fun useLocal() { val y = baseProp; baseFun() }\n\
             }\n\
             val obj = object : KBase() {\n\
                 fun useObj() { val x = baseProp; baseFun() }\n\
             }\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();

    let java_base = ty(db, "lib", "Base");
    let java_nested = nested(db, java_base, "Nested").unwrap();
    let java_map = file_import_map(db, java_file);
    let local_use = vlie_hir_queries::file_functions(db, java_file)
        .into_iter()
        .find(|&func| {
            let body = vlie_hir_queries::function_body(db, func);
            body.body.exprs.iter().any(|(_, e)| {
                matches!(e, vlie_hir_queries::Expr::Path(p) if p.segments.as_ref() == ["baseField"])
            })
        })
        .unwrap();
    let local_use_body = vlie_hir_queries::function_body(db, local_use);
    let field_hit = resolve_name_in_body(
        db,
        &java_map,
        local_use,
        &local_use_body,
        local_use_body.scopes.root,
        "baseField",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(
        matches!(field_hit.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == java_base),
        "expected inherited field from imported Base, got {field_hit:?}"
    );
    let method_hit = resolve_callee_in_body(
        db,
        &java_map,
        local_use,
        &local_use_body,
        local_use_body.scopes.root,
        "baseMethod",
        &WrittenFacts,
    );
    assert!(
        matches!(method_hit.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == java_base),
        "expected inherited method from imported Base, got {method_hit:?}"
    );

    let call_nested = vlie_hir_queries::file_functions(db, java_file)
        .into_iter()
        .find(|&func| {
            let body = vlie_hir_queries::function_body(db, func);
            body.body.exprs.iter().any(|(_, e)| {
                matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "nestedMethod")
            })
        })
        .unwrap();
    let call_nested_body = vlie_hir_queries::function_body(db, call_nested);
    let nested_hit = resolve_callee_in_body(
        db,
        &java_map,
        call_nested,
        &call_nested_body,
        call_nested_body.scopes.root,
        "nestedMethod",
        &WrittenFacts,
    );
    assert!(
        matches!(nested_hit.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == java_nested),
        "expected inherited method from Nested inherited by enclosing anonymous class, got {nested_hit:?}"
    );

    let kt_base = ty(db, "klib", "KBase");
    let kt_map = file_import_map(db, kt_file);
    let kt_funcs: Vec<_> = vlie_hir_queries::file_functions(db, kt_file)
        .into_iter()
        .filter(|&func| {
            let body = vlie_hir_queries::function_body(db, func);
            body.body.exprs.iter().any(|(_, e)| {
                matches!(e, vlie_hir_queries::Expr::Path(p) if p.segments.as_ref() == ["baseProp"])
            })
        })
        .collect();
    assert_eq!(
        kt_funcs.len(),
        2,
        "expected both KLocal.useLocal and obj.useObj"
    );
    for kt_use in kt_funcs {
        let kt_use_body = vlie_hir_queries::function_body(db, kt_use);
        let prop_hit = resolve_name_in_body(
            db,
            &kt_map,
            kt_use,
            &kt_use_body,
            kt_use_body.scopes.root,
            "baseProp",
            Namespace::Value,
            &WrittenFacts,
        );
        assert!(
            matches!(prop_hit.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == kt_base),
            "expected inherited property from imported KBase, got {prop_hit:?}"
        );
        let fun_hit = resolve_callee_in_body(
            db,
            &kt_map,
            kt_use,
            &kt_use_body,
            kt_use_body.scopes.root,
            "baseFun",
            &WrittenFacts,
        );
        assert!(
            matches!(fun_hit.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == kt_base),
            "expected inherited function from imported KBase, got {fun_hit:?}"
        );
    }
}

#[test]
fn kotlin_object_own_method_does_not_suppress_inherited_extension_under_predicate() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        "open class Base {\n\
             fun String.render(): Int = 1\n\
         }\n\
         fun f() {\n\
             val obj = object : Base() {\n\
                 fun render(): Int = 0\n\
                 fun test(): Int = \"abc\".render()\n\
             }\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let base = ty(db, "", "Base");
    let map = file_import_map(db, file);
    let test_fn = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|&func| {
            vlie_hir_queries::function_body(db, func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "render"))
        })
        .unwrap();
    let body = vlie_hir_queries::function_body(db, test_fn);
    let site = UseSite {
        imports: &map,
        func: test_fn,
        body: &body,
        scope: body.scopes.root,
    };
    let found =
        resolve_extension_in_body(
            db,
            &site,
            "render",
            &WrittenFacts,
            &|candidate| match *candidate {
                ResolvedName::Member {
                    owner,
                    member_index,
                } => {
                    if vlie_hir_queries::is_local_or_anonymous(db, owner) {
                        vlie_hir_queries::local_or_anon_member_method(db, owner, member_index)
                            .is_some_and(|m| m.receiver_type.is_some())
                    } else {
                        vlie_declaration_index::type_decl_from(db, file.file_id(db), owner)
                            .member(db, member_index)
                            .is_some_and(|m| {
                                matches!(
                                    m.kind,
                                    vlie_declaration_types::MemberDeclKind::Method {
                                        receiver_type_index: Some(_),
                                        ..
                                    }
                                )
                            })
                    }
                }
                _ => false,
            },
        );
    assert!(
        matches!(found.as_slice(), [ResolvedName::Member { owner, .. }] if *owner == base),
        "expected inherited Base.String.render extension to survive own fun render(), got {found:?}"
    );
}

#[test]
fn resolved_nested_types_and_completeness_revalidate_across_salsa_edits() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (p_file, _) = db
        .add_java("package p; public class Base { public int val; public static class Inner {} }");
    db.add_java("package q; public class Base { public int val; public static class Inner {} }");
    let (b_file, _) = db.add_java("package r; public interface B { class Shared {} }");
    db.add_java("package r; public interface A { class Shared {} }");
    let (extra_file, _) = db.add_java("package r; public class Placeholder {}");
    let (use_file, _) = db.add_java(
        "package app;\n\
         import p.Base;\n\
         import r.A;\n\
         import r.B;\n\
         import r.Missing;\n\
         class Host {\n\
             void f() {\n\
                 class Local extends Base { int read() { return val; } }\n\
                 class Both implements A, B {}\n\
                 class Broken extends Missing {}\n\
             }\n\
         }",
    );
    db.seal_workspace();

    fn shared_name<'db>(db: &'db dyn Db) -> vlie_salsa::Name<'db> {
        vlie_salsa::Name::new(db, smol_str::SmolStr::new_static("Shared"))
    }
    fn find_local<'db>(db: &'db dyn Db, file: vlie_salsa::SourceFile, name: &str) -> TypeId<'db> {
        let func = vlie_hir_queries::file_functions(db, file)
            .into_iter()
            .find(|&func| {
                vlie_hir_queries::function_body(db, func)
                    .body
                    .local_classes
                    .iter()
                    .any(|info| info.name == name)
            })
            .unwrap();
        let body = &vlie_hir_queries::function_body(db, func).body;
        let idx = body
            .local_classes
            .iter()
            .position(|info| info.name == name)
            .unwrap();
        vlie_hir_queries::local_class_type_id(db, body, func, idx as u32).unwrap()
    }
    fn resolve_val_in_read<'db>(
        db: &'db dyn Db,
        file: vlie_salsa::SourceFile,
    ) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
        let read_fn = vlie_hir_queries::file_functions(db, file)
            .into_iter()
            .find(|&func| {
                vlie_hir_queries::function_body(db, func).body.exprs.iter().any(
                    |(_, e)| matches!(e, vlie_hir_queries::Expr::Path(p) if p.segments.as_ref() == ["val"]),
                )
            })
            .unwrap();
        let body = vlie_hir_queries::function_body(db, read_fn);
        let map = file_import_map(db, file);
        resolve_name_in_body(
            db,
            &map,
            read_fn,
            &body,
            body.scopes.root,
            "val",
            Namespace::Value,
            &WrittenFacts,
        )
    }

    // Initial state: Local extends p.Base, Both.Shared is ambiguous (2), Broken is incomplete.
    {
        let db = db.db();
        let p_base = ty(db, "p", "Base");
        let local = find_local(db, use_file, "Local");
        let both = find_local(db, use_file, "Both");
        let broken = find_local(db, use_file, "Broken");
        assert_eq!(resolved_superclass(db, local), Some(p_base));
        assert!(resolved_supertypes_complete(db, local));
        assert!(matches!(
            resolve_val_in_read(db, use_file).as_slice(),
            [ResolvedName::Member { owner, .. }] if *owner == p_base
        ));
        assert_eq!(resolved_nested_type(db, both, shared_name(db)), None);
        assert_eq!(resolved_nested_types(db, both, shared_name(db)).len(), 2);
        assert!(resolved_supertypes_complete(db, both));
        assert_eq!(resolved_superclass(db, broken), None);
        assert!(!resolved_supertypes_complete(db, broken));
    }

    // Edit 1: switch import from p.Base to q.Base, remove B.Shared (ambiguity -> unique),
    // and define r.Missing (incomplete -> complete).
    db.set_file_text(
        use_file,
        "package app;\n\
         import q.Base;\n\
         import r.A;\n\
         import r.B;\n\
         import r.Missing;\n\
         class Host {\n\
             void f() {\n\
                 class Local extends Base { int read() { return val; } }\n\
                 class Both implements A, B {}\n\
                 class Broken extends Missing {}\n\
             }\n\
         }",
    );
    db.set_file_text(b_file, "package r; public interface B {}");
    db.set_file_text(extra_file, "package r; public class Missing {}");
    {
        let db = db.db();
        let q_base = ty(db, "q", "Base");
        let a_shared = nested(db, ty(db, "r", "A"), "Shared").unwrap();
        let missing = ty(db, "r", "Missing");
        let local = find_local(db, use_file, "Local");
        let both = find_local(db, use_file, "Both");
        let broken = find_local(db, use_file, "Broken");
        assert_eq!(resolved_superclass(db, local), Some(q_base));
        assert!(matches!(
            resolve_val_in_read(db, use_file).as_slice(),
            [ResolvedName::Member { owner, .. }] if *owner == q_base
        ));
        assert_eq!(
            resolved_nested_type(db, both, shared_name(db)),
            Some(a_shared)
        );
        assert_eq!(
            resolved_nested_types(db, both, shared_name(db)).as_ref(),
            [a_shared]
        );
        assert_eq!(resolved_superclass(db, broken), Some(missing));
        assert!(resolved_supertypes_complete(db, broken));
    }

    // Edit 2: switch import back to p.Base and remove `val` from p.Base -> body lookup updates.
    db.set_file_text(
        p_file,
        "package p; public class Base { public static class Inner {} }",
    );
    db.set_file_text(
        use_file,
        "package app;\n\
         import p.Base;\n\
         import r.A;\n\
         import r.B;\n\
         import r.Missing;\n\
         class Host {\n\
             void f() {\n\
                 class Local extends Base { int read() { return val; } }\n\
                 class Both implements A, B {}\n\
                 class Broken extends Missing {}\n\
             }\n\
         }",
    );
    {
        let db = db.db();
        assert!(resolve_val_in_read(db, use_file).is_empty());
    }
}
