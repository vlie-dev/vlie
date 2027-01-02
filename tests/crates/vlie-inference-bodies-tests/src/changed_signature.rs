// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{Expr, ExprId, MemberId, file_functions, function_body};
use vlie_inference_bodies::{
    ChangedArgument, ChangedCall, ChangedMethod, ChangedSignatures, NewOverload, inference,
    inference_with_changes, member_function, moved_calls,
};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{PrimitiveType, Type};

#[test]
fn changed_method_result_is_visible_to_new_inference_only() {
    let (mut fixture, file) =
        TestDb::single_java("class A { int get() { return 1; } int m() { return get(); } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let functions = file_functions(db, file);
    let (callee, caller) = (functions[0], functions[1]);
    let view = ClassViewKey::of_file(db, caller.file(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").unwrap();
    let member = MemberId::new(owner, 0);
    assert_eq!(member_function(db, view, member), Some(callee));
    let call = function_body(db, caller)
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "get")
                .then_some(id)
        })
        .unwrap();
    let original = inference(db, caller);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let boolean = Type::new_primitive(db, PrimitiveType::Boolean);
    assert_eq!(original.expr_types.get(call), Some(int));
    let mut changes = ChangedSignatures::default();
    changes.methods.insert(
        member,
        ChangedMethod {
            result: Some(boolean),
            ..ChangedMethod::default()
        },
    );
    let changes = Arc::new(changes);
    let mut known = FxHashMap::default();
    let changed = inference_with_changes(db, caller, &changes, &mut known).unwrap();
    assert_eq!(changed.result.expr_types.get(call), Some(boolean));
    assert!(changed.lost.is_empty());
    assert!(changed.undecided.is_empty());
    assert_eq!(known.len(), 1);
    let reused = inference_with_changes(db, caller, &changes, &mut known).unwrap();
    assert!(Arc::ptr_eq(&changed.result, &reused.result));
    assert!(Arc::ptr_eq(&original, &inference(db, caller)));
}

#[test]
fn binary_members_have_no_source_body() {
    let (mut fixture, file) = TestDb::single_java("class A {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let binary = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
    assert!(member_function(db, view, MemberId::new(binary, 0)).is_none());
}

#[test]
fn new_overload_loses_only_calls_it_can_steal() {
    let (mut fixture, file) = TestDb::single_java(
        "class A { long pick(long x) { return x; } int extra(int x) { return x; } void m() { pick(1); pick(1L); } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let caller = file_functions(db, file)[2];
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").unwrap();
    let body = function_body(db, caller);
    let calls: Vec<ExprId<'_>> = body
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "pick")
                .then_some(id)
        })
        .collect();
    assert_eq!(calls.len(), 2);
    let mut changes = ChangedSignatures::default();
    changes.overloads.push(NewOverload {
        member: MemberId::new(owner, 1),
        name: Some("pick".into()),
        renamed_from: None,
        parameters: vec![Type::new_primitive(db, PrimitiveType::Int)],
        variadic: false,
        inherited: true,
        access_changes: false,
    });
    let result =
        inference_with_changes(db, caller, &Arc::new(changes), &mut FxHashMap::default()).unwrap();
    assert_eq!(result.lost.as_ref(), &calls[..1]);
}

#[test]
fn moving_a_call_checks_that_written_arguments_exist() {
    let (mut fixture, file) = TestDb::single_java(
        "class A { int pick(int x) { return x; } int m() { return pick(1); } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let caller = file_functions(db, file)[1];
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").unwrap();
    let call = function_body(db, caller)
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "pick")
                .then_some(id)
        })
        .unwrap();
    let member = MemberId::new(owner, 0);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let mut changes = ChangedSignatures::default();
    changes.followed.insert(member);
    changes.overloads.push(NewOverload {
        member,
        name: Some("pick".into()),
        renamed_from: None,
        parameters: vec![int],
        variadic: false,
        inherited: true,
        access_changes: false,
    });
    let changes = Arc::new(changes);
    let mut known = FxHashMap::default();
    for (argument, expected) in [
        (ChangedArgument::Written(0), vec![]),
        (ChangedArgument::Added(int), vec![]),
        (ChangedArgument::Written(1), vec![call]),
    ] {
        let calls = [ChangedCall {
            call,
            rivals: vec![],
            arguments: vec![argument],
        }];
        assert_eq!(
            moved_calls(db, caller, &changes, &calls, &mut known),
            Some(expected)
        );
    }
}

#[test]
fn moved_java_calls_compete_with_applicable_rivals_and_ignore_unreachable_owners() {
    let (mut fixture, file) = TestDb::single_java(
        "class A { long old(long x) { return x; } int pick(int x) { return x; }
         void use() { old(1); } } class Other { long pick(long x) { return x; } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let caller = file_functions(db, file)[2];
    let view = ClassViewKey::of_file(db, caller.file(db));
    let owner = resolve_type_id_in_view(db, view, "", "A").unwrap();
    let other = resolve_type_id_in_view(db, view, "", "Other").unwrap();
    let body = function_body(db, caller);
    let call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "old")
                .then_some(id)
        })
        .unwrap();
    let old = MemberId::new(owner, 0);
    assert!(
        matches!(inference(db, caller).call_resolutions.get(call).unwrap().kind,
        vlie_hir_queries::DefKind::Function(member) if member == old)
    );
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let mut changes = ChangedSignatures::default();
    changes.followed.insert(old);
    changes.overloads.push(NewOverload {
        member: old,
        name: Some("pick".into()),
        renamed_from: Some("old".into()),
        parameters: vec![long],
        variadic: false,
        inherited: true,
        access_changes: false,
    });
    let changes = Arc::new(changes);
    let mut known = FxHashMap::default();
    let int_rival = MemberId::new(owner, 1);
    let unrelated = MemberId::new(other, 0);
    for (rivals, argument, lost) in [
        (vec![int_rival], ChangedArgument::Written(0), true),
        (vec![int_rival], ChangedArgument::Added(long), false),
        (vec![unrelated], ChangedArgument::Written(0), false),
    ] {
        let calls = [ChangedCall {
            call,
            rivals,
            arguments: vec![argument],
        }];
        let expected = if lost { vec![call] } else { vec![] };
        assert_eq!(
            moved_calls(db, caller, &changes, &calls, &mut known),
            Some(expected)
        );
    }
}

/// The same static-import arrangement is legal in both languages; the
/// precedence of a named import over an on-demand import differs when
/// the nearer method is inapplicable to the argument.
fn moved_call_with_nearer_import(kotlin: bool, applicable: bool) -> bool {
    let mut fixture = TestDb::new();
    fixture
        .add_java("package p; public class Origin { public static int old(int n) { return n; } }");
    let parameter = if applicable { "int" } else { "boolean" };
    fixture.add_java(&format!(
        "package p; public class Near {{ public static int pick({parameter} n) {{ return 1; }} }}"
    ));
    let (file, _) = if kotlin {
        fixture.add_kotlin("package q\nimport p.Origin.*\nimport p.Near.pick\nfun use() { old(1) }")
    } else {
        fixture.add_java("package q; import static p.Origin.*; import static p.Near.pick; class Use { void use() { old(1); } }")
    };
    fixture.seal_workspace();
    let db = fixture.db();
    let caller = file_functions(db, file)[0];
    let view = ClassViewKey::of_file(db, caller.file(db));
    let owner = resolve_type_id_in_view(db, view, "p", "Origin").unwrap();
    let body = function_body(db, caller);
    let call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "old")
                .then_some(id)
        })
        .unwrap();
    let old = MemberId::new(owner, 0);
    assert!(
        matches!(inference(db, caller).call_resolutions.get(call).unwrap().kind,
        vlie_hir_queries::DefKind::Function(member) if member == old)
    );
    let mut changes = ChangedSignatures::default();
    changes.followed.insert(old);
    changes.overloads.push(NewOverload {
        member: old,
        name: Some("pick".into()),
        renamed_from: Some("old".into()),
        parameters: vec![Type::new_primitive(db, PrimitiveType::Int)],
        variadic: false,
        inherited: true,
        access_changes: false,
    });
    let calls = [ChangedCall {
        call,
        rivals: vec![],
        arguments: vec![ChangedArgument::Written(0)],
    }];
    let moved = moved_calls(
        db,
        caller,
        &Arc::new(changes),
        &calls,
        &mut FxHashMap::default(),
    )
    .unwrap();
    assert!(moved.is_empty() || moved == [call]);
    !moved.is_empty()
}

#[test]
fn moved_kotlin_call_falls_back_only_when_nearer_import_is_inapplicable() {
    assert!(!moved_call_with_nearer_import(true, false));
    assert!(moved_call_with_nearer_import(true, true));
}

#[test]
fn moved_java_call_stops_at_nearer_import_even_when_inapplicable() {
    assert!(moved_call_with_nearer_import(false, false));
    assert!(moved_call_with_nearer_import(false, true));
}

#[test]
fn local_and_anonymous_method_bodies_recover_their_lexical_owner() {
    use vlie_hir_queries::{DefKind, InnerClass};
    use vlie_type_model::TypeKind;

    let (mut fixture, file) = TestDb::single_java(
        "class C { void use() { int base = 1; class Local { int run() { return base; } }
         Local local = new Local(); var anon = new C() { int run() { return base; } };
         local.run(); anon.run(); } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let creator = file_functions(db, file)[0];
    let view = ClassViewKey::of_file(db, creator.file(db));
    let inferred = inference(db, creator);
    let resolved: Vec<_> = inferred
        .call_resolutions
        .iter()
        .filter_map(|(_, def)| match def.kind {
            DefKind::Function(member)
                if matches!(
                    member.owner.origin(db),
                    DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
                ) =>
            {
                Some(member)
            }
            _ => None,
        })
        .collect();
    assert_eq!(resolved.len(), 2);
    assert!(
        resolved
            .iter()
            .any(|member| matches!(member.owner.origin(db), DeclOrigin::Local { .. }))
    );
    assert!(
        resolved
            .iter()
            .any(|member| matches!(member.owner.origin(db), DeclOrigin::Anonymous { .. }))
    );
    let changes = Arc::new(ChangedSignatures::default());
    let mut known = FxHashMap::default();
    for member in resolved {
        let method = member_function(db, view, member).unwrap();
        assert_eq!(method.parent(db), creator);
        assert!(matches!(
            (
                member.owner.origin(db),
                method.inner_step(db).unwrap().class
            ),
            (DeclOrigin::Local { .. }, InnerClass::Local(_))
                | (DeclOrigin::Anonymous { .. }, InnerClass::Anonymous(_))
        ));
        let changed = inference_with_changes(db, method, &changes, &mut known).unwrap();
        assert!(known.contains_key(&creator));
        let body = function_body(db, method);
        let captured = body.body.exprs.iter().find_map(|(id, expr)| matches!(expr, Expr::Path(path) if path.segments.last().is_some_and(|name| name.as_str() == "base")).then_some(id)).unwrap();
        assert!(matches!(
            changed.result.expr_types.get(captured).unwrap().kind(db),
            TypeKind::Primitive(PrimitiveType::Int)
        ));
        assert!(member_function(db, view, MemberId::new(member.owner, u32::MAX)).is_none());
    }
}

#[test]
fn stale_source_member_or_missing_file_has_no_body() {
    use vlie_core::FileId;
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;

    let (mut fixture, file) = TestDb::single_java("class A { void m() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let missing = FileId::new(999);
    for source in [file.file_id(db), missing] {
        let stale = TypeId::new(
            db,
            DeclOrigin::Source(source),
            FqName::new("".into(), Box::new(["Missing".into()])),
        );
        assert!(member_function(db, view, MemberId::new(stale, 0)).is_none());
    }
    let func = FunctionLoc::of_member(db, missing, ItemLoc::top_level(0), 0);
    assert!(
        inference_with_changes(
            db,
            func,
            &Arc::new(ChangedSignatures::default()),
            &mut FxHashMap::default()
        )
        .is_none()
    );
}
