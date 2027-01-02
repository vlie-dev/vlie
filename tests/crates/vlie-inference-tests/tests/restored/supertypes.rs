// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end integration tests verifying `vlie-type-hierarchy` qualified
//! anonymous creation hooks linked with `vlie-inference-bodies`.

use crate::infer_compat::supertypes::*;
use crate::prelude::*;
use vlie_salsa::TestDb;

/// A qualified anonymous creation's inherited member types need the
/// creating body's inference, which this integration test links.
#[test]
fn nested_class_in_qualified_anonymous_is_not_returned_for_value_namespace() {
    use vlie_name_resolution::{Namespace, ResolvedName, WrittenFacts};

    let mut fixture = TestDb::new();
    let (sf, _) = fixture.add_java(
        "class Outer {\n\
             class Inner {\n\
                 class SuperNested {}\n\
             }\n\
         }\n\
         class Test {\n\
             void m(Outer o) {\n\
                 o.new Inner() {\n\
                     class OwnNested {}\n\
                     void f() {\n\
                         OwnNested a = null;\n\
                         SuperNested b = null;\n\
                     }\n\
                 };\n\
             }\n\
         }\n",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let funcs = vlie_hir_queries::file_functions(db, sf);
    let inner_f = funcs
        .iter()
        .copied()
        .find(|func| {
            func.inner_step(db).is_some()
                && vlie_hir_queries::anonymous_method_item(db, *func)
                    .is_some_and(|m| m.name.as_str() == "f")
        })
        .expect("anonymous method f");
    let bwsm = vlie_hir_queries::function_body(db, inner_f);

    for nested_name in ["OwnNested", "SuperNested"] {
        let values = vlie_inference_bodies::resolve_name_in_body(
            db,
            &fim,
            inner_f,
            &bwsm,
            bwsm.scopes.root,
            nested_name,
            Namespace::Value,
            &WrittenFacts,
        );
        assert!(
            values.is_empty(),
            "nested class `{nested_name}` must not be returned for Namespace::Value, got {values:?}"
        );
        let types = vlie_inference_bodies::resolve_name_in_body(
            db,
            &fim,
            inner_f,
            &bwsm,
            bwsm.scopes.root,
            nested_name,
            Namespace::Type,
            &WrittenFacts,
        );
        assert!(
            matches!(types.as_slice(), [ResolvedName::Type(_)]),
            "nested class `{nested_name}` should resolve for Namespace::Type, got {types:?}"
        );
    }
}

#[test]
fn qualified_anonymous_nested_anonymous_and_local_inherit_members() {
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
             class Outer {\n\
                 class Inner {\n\
                     class Deep {\n\
                         void m() {}\n\
                     }\n\
                 }\n\
             }\n\
             class Use {\n\
                 void f(Outer outer) {\n\
                     outer.new Inner() {\n\
                         void run() {\n\
                             new Deep() {\n\
                                 void call() { m(); }\n\
                             };\n\
                             class Sub extends Deep {\n\
                                 void call2() { m(); }\n\
                             }\n\
                         }\n\
                     };\n\
                 }\n\
             }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let outer_tid = vlie_declaration_index::resolve_type_id(db, "p", "Outer").expect("Outer");
    let inner_tid = vlie_name_resolution::resolved_nested_type(
        db,
        outer_tid,
        vlie_salsa::Name::new(db, smol_str::SmolStr::new_static("Inner")),
    )
    .expect("Outer.Inner");
    let deep_tid = vlie_name_resolution::resolved_nested_type(
        db,
        inner_tid,
        vlie_salsa::Name::new(db, smol_str::SmolStr::new_static("Deep")),
    )
    .expect("Outer.Inner.Deep");
    let functions = vlie_hir_queries::file_functions(db, sf);
    let run_func = functions
        .iter()
        .copied()
        .find(|&f| {
            vlie_hir_queries::inner_member_item(db, f).is_some_and(
                |m| matches!(m, vlie_item_tree::MemberItem::Method(m) if m.name.as_str() == "run"),
            )
        })
        .expect("run method");
    let run_body = vlie_hir_queries::function_body(db, run_func);
    assert_eq!(run_body.body.anonymous_classes.len(), 1);
    let nested_anon_tid = vlie_hir_queries::anonymous_class_type_id(db, run_func, 0);
    let sub_tid =
        vlie_hir_queries::local_class_type_id(db, &run_body.body, run_func, 0).expect("Sub tid");

    assert!(
        direct_supertypes(db, view, nested_anon_tid).contains(&deep_tid),
        "nested anonymous creation inside qualified anonymous must extend Deep"
    );
    assert!(supertypes_resolved(db, view, nested_anon_tid));
    assert!(
        direct_supertypes(db, view, sub_tid).contains(&deep_tid),
        "nested local class inside qualified anonymous must extend Deep"
    );
    assert!(supertypes_resolved(db, view, sub_tid));

    for method_name in ["call", "call2"] {
        let method_func = functions
                .iter()
                .copied()
                .find(|&f| {
                    vlie_hir_queries::inner_member_item(db, f).is_some_and(|m| {
                        matches!(m, vlie_item_tree::MemberItem::Method(m) if m.name.as_str() == method_name)
                    })
                })
                .expect("inner call method");
        let bwsm = vlie_hir_queries::function_body(db, method_func);
        let scope = bwsm.scopes.root;
        let resolved = crate::infer_compat::resolve_callee_in_body(
            db,
            &fim,
            method_func,
            &bwsm,
            scope,
            "m",
            &crate::infer_compat::InferredFacts,
        );
        assert!(
            resolved.iter().any(|r| matches!(
                r,
                vlie_name_resolution::ResolvedName::Member { owner, .. } if *owner == deep_tid
            )),
            "{method_name} must resolve m() to Outer.Inner.Deep::m, got {resolved:?}"
        );
    }
}

#[test]
fn same_package_local_qualified_anonymous_sees_package_private_member_type() {
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
             class Use {\n\
                 void f() {\n\
                     class O {\n\
                         class I {\n\
                             class N {}\n\
                         }\n\
                     }\n\
                     O o = new O();\n\
                     o.new I() {\n\
                         N member;\n\
                     };\n\
                 }\n\
             }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let func = vlie_hir_queries::file_functions(db, sf)
        .iter()
        .copied()
        .find(|f| f.inner_class(db).is_none())
        .expect("Use.f");
    let bwsm = vlie_hir_queries::function_body(db, func);
    let n_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "N")
        .expect("local member N") as u32;
    let n_tid = vlie_hir_queries::local_class_type_id(db, &bwsm.body, func, n_idx).expect("N tid");
    let anon_tid = vlie_hir_queries::anonymous_class_type_id(db, func, 0);
    let found = body_class_signature_name(db, view, &fim, anon_tid, SignatureScope::Members, "N");
    assert!(
        matches!(found, Some(SignatureTypeName::Class(tid)) if tid == n_tid),
        "same-package qualified anonymous creation must see package-private local member N, got {found:?}"
    );
}
