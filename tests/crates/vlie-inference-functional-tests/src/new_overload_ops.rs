// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context};
use vlie_hir_queries::MemberId;
use vlie_inference_context::state::{NewOverload, ReferencedAfter};
use vlie_inference_functional::new_overload_ops::*;
use vlie_test_mocks::TestDb;
use vlie_type_model::{PrimitiveType, Type};

#[test]
fn overload_reachability_respects_inheritance_and_nominal_owner() {
    use std::sync::Arc;
    use vlie_inference_context::state::ChangedSignatures;
    let (mut fixture, file) = TestDb::single_java(
        "class A { A() {} void m() {} } class B extends A {} class C { void f() {} }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let a_ty = applied(ctx.db, a, vec![]);
    let b_ty = applied(ctx.db, b, vec![]);
    let ctor = MemberId { owner: a, index: 0 };
    let method = MemberId { owner: a, index: 1 };
    assert!(ReferencedAfter::of(&ctx, "m", a_ty, &[method]).is_none());
    let mut changes = ChangedSignatures::default();
    let overload = NewOverload {
        member: method,
        name: Some("m".into()),
        renamed_from: None,
        parameters: vec![],
        variadic: false,
        inherited: false,
        access_changes: false,
    };
    changes.overloads.push(overload);
    ctx.changed_signatures = Some(Arc::new(changes.clone()));
    assert!(ReferencedAfter::of(&ctx, "m", a_ty, &[method]).is_some());
    assert!(ReferencedAfter::of(&ctx, "m", b_ty, &[method]).is_none());
    changes.overloads[0].inherited = true;
    ctx.changed_signatures = Some(Arc::new(changes));
    assert!(ReferencedAfter::of(&ctx, "m", b_ty, &[method]).is_some());
    assert!(
        ReferencedAfter::of(
            &ctx,
            "m",
            Type::new_primitive(ctx.db, PrimitiveType::Int),
            &[method]
        )
        .is_none()
    );
    let mut changes = ChangedSignatures::default();
    changes.overloads.push(NewOverload {
        member: ctor,
        name: None,
        renamed_from: None,
        parameters: vec![],
        variadic: false,
        inherited: false,
        access_changes: false,
    });
    ctx.changed_signatures = Some(Arc::new(changes));
    assert!(ReferencedAfter::of(&ctx, "new", a_ty, &[ctor]).is_some());
    assert!(ReferencedAfter::of(&ctx, "new", a_ty, &[method]).is_none());
    assert!(
        ReferencedAfter::of(
            &ctx,
            "new",
            a_ty,
            &[MemberId {
                owner: a,
                index: 100
            }]
        )
        .is_none()
    );
}

#[test]
fn changed_reference_tracks_followed_renames_and_rejects_unrelated_classes() {
    use std::sync::Arc;
    use vlie_inference_context::state::ChangedSignatures;
    let (mut fixture, file) =
        TestDb::single_java("class A { void m() {} } class B {} class C { void f() {} }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let a_ty = applied(ctx.db, a, vec![]);
    let b_ty = applied(ctx.db, b, vec![]);
    let candidate = MemberId { owner: a, index: 0 };
    let new = NewOverload {
        member: candidate,
        name: Some("changed".into()),
        renamed_from: Some("m".into()),
        parameters: vec![],
        variadic: false,
        inherited: false,
        access_changes: false,
    };
    let mut changes = ChangedSignatures::default();
    changes.overloads.push(new);
    ctx.changed_signatures = Some(Arc::new(changes.clone()));
    assert!(ReferencedAfter::of(&ctx, "m", a_ty, &[candidate]).is_none());
    let current = ReferencedAfter::of(&ctx, "changed", a_ty, &[candidate]).expect("new name");
    assert_eq!(current.overloads.len(), 1);
    assert!(current.renamed.is_none());
    changes.followed.insert(candidate);
    ctx.changed_signatures = Some(Arc::new(changes));
    let followed = ReferencedAfter::of(&ctx, "m", a_ty, &[candidate]).expect("followed change");
    assert_eq!(followed.renamed, Some("changed"));
    assert_eq!(followed.overloads[0].member, candidate);
    assert!(ReferencedAfter::of(&ctx, "m", b_ty, &[candidate]).is_none());
}

#[test]
fn constructor_overload_only_changes_references_to_constructors_of_its_owner() {
    use std::sync::Arc;
    use vlie_inference_context::state::ChangedSignatures;
    let (mut fixture, file) = TestDb::single_java(
        "class A { A() {} void m() {} } class B extends A { B() {} } class C { void f() {} }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let a_ty = applied(ctx.db, a, vec![]);
    let b_ty = applied(ctx.db, b, vec![]);
    let constructor = MemberId { owner: a, index: 0 };
    let method = MemberId { owner: a, index: 1 };
    let other_constructor = MemberId { owner: b, index: 0 };
    let mut changes = ChangedSignatures::default();
    changes.overloads.push(NewOverload {
        member: constructor,
        name: None,
        renamed_from: None,
        parameters: vec![Type::new_primitive(ctx.db, PrimitiveType::Int)],
        variadic: false,
        inherited: false,
        access_changes: false,
    });
    changes.followed.insert(constructor);
    ctx.changed_signatures = Some(Arc::new(changes));
    let after =
        ReferencedAfter::of(&ctx, "new", a_ty, &[constructor]).expect("owner's constructor");
    assert_eq!(after.overloads.len(), 1);
    assert_eq!(after.overloads[0].member, constructor);
    assert_eq!(after.renamed, None);
    assert!(ReferencedAfter::of(&ctx, "m", a_ty, &[method]).is_none());
    assert!(ReferencedAfter::of(&ctx, "new", b_ty, &[other_constructor]).is_none());
    assert!(ReferencedAfter::of(&ctx, "new", a_ty, &[]).is_none());
}
