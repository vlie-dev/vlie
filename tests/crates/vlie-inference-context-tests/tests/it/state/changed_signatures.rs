// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types a refactoring gives a method, as its own body and its callers
//! read them.

use std::sync::Arc;

use vlie_hir_queries::{MemberId, file_functions};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::state::{ChangedMethod, ChangedSignatures};
use vlie_salsa::{DeclOrigin, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type};
use vlie_type_views::kotlin_view::{builtin, unit_type};

use super::{class_id, class_type, undeclared};
use crate::support::{context, java, kotlin};

/// Gives the body of `ctx` the signature `changed`.
fn change_body<'db>(ctx: &mut InferenceContext<'db>, changed: ChangedMethod<'db>) {
    let mut signatures = ChangedSignatures::default();
    signatures.bodies.insert(ctx.func, changed);
    ctx.changed_signatures = Some(Arc::new(signatures));
}

#[test]
fn a_body_reads_the_changed_type_of_a_parameter_and_every_other_as_declared() {
    let (db, file) = kotlin("class A\nclass B\nfun f() {}");
    let mut ctx = context(db.db(), file, 0);
    let declared = class_type(&ctx, class_id(&ctx, "", "A"));
    let changed = class_type(&ctx, class_id(&ctx, "", "B"));
    let read = |ctx: &InferenceContext<'_>| {
        let declared = class_type(ctx, class_id(ctx, "", "A"));
        [0, 1, 2]
            .map(|position| ChangedSignatures::body_parameter(ctx, position, declared) != declared)
    };
    assert_eq!(read(&ctx), [false; 3], "no refactoring");
    assert_eq!(ChangedSignatures::body_result(&ctx), None);

    ctx.changed_signatures = Some(Arc::new(ChangedSignatures::default()));
    assert_eq!(read(&ctx), [false; 3], "one of other methods");
    assert_eq!(ChangedSignatures::body_result(&ctx), None);

    let parameters = vec![None, Some(changed)];
    change_body(
        &mut ctx,
        ChangedMethod {
            parameters,
            ..ChangedMethod::default()
        },
    );
    assert_eq!(read(&ctx), [false, true, false]);
    assert_eq!(
        ChangedSignatures::body_parameter(&ctx, 1, declared),
        changed
    );
    assert_eq!(ChangedSignatures::body_result(&ctx), None, "as declared");
}

/// The types a body of a Kotlin and of a Java file read for a parameter and a
/// result of type `of`.
fn read_by<'db>(ctx: &mut InferenceContext<'db>, of: Type<'db>) -> [Type<'db>; 2] {
    change_body(
        ctx,
        ChangedMethod {
            parameters: vec![Some(of)],
            result: Some(of),
            ..ChangedMethod::default()
        },
    );
    [
        ChangedSignatures::body_parameter(ctx, 0, Type::new_error(ctx.db)),
        ChangedSignatures::body_result(ctx).expect("the changed result"),
    ]
}

/// Kotlin reads `int` as `kotlin.Int` and writes no platform type.
#[test]
fn a_kotlin_body_reads_kotlin_types() {
    let (db, file) = kotlin("class A\nfun f() {}");
    let mut ctx = context(db.db(), file, 0);
    let class = class_type(&ctx, class_id(&ctx, "", "A"));
    for (given, expected) in [
        (
            Type::new_primitive(ctx.db, PrimitiveType::Int),
            builtin(ctx.db, ctx.view, "Int"),
        ),
        (Type::new_unit(ctx.db), unit_type(ctx.db, ctx.view)),
        (class, class),
        (class.or_null(ctx.db), class.or_null(ctx.db)),
        (
            class.with_top_nullability(ctx.db, Nullability::Unknown),
            class,
        ),
    ] {
        assert_eq!(read_by(&mut ctx, given), [expected; 2], "{given:?}");
    }
}

#[test]
fn a_java_body_reads_the_types_as_they_are() {
    let (db, file) = java("class A { void f() {} }");
    let mut ctx = context(db.db(), file, 0);
    let class = class_type(&ctx, class_id(&ctx, "", "A"));
    for given in [
        Type::new_primitive(ctx.db, PrimitiveType::Int),
        Type::new_unit(ctx.db),
        class,
        class.with_top_nullability(ctx.db, Nullability::Unknown),
    ] {
        assert_eq!(read_by(&mut ctx, given), [given; 2], "{given:?}");
    }
}

#[test]
fn a_change_of_one_body_leaves_the_others_alone() {
    let (db, file) = kotlin("class A\nfun f() {}\nfun g() {}");
    let mut ctx = context(db.db(), file, 0);
    let class = class_type(&ctx, class_id(&ctx, "", "A"));
    let mut signatures = ChangedSignatures::default();
    signatures.bodies.insert(
        file_functions(db.db(), file)[1],
        ChangedMethod {
            parameters: vec![Some(class)],
            result: Some(class),
            ..ChangedMethod::default()
        },
    );
    ctx.changed_signatures = Some(Arc::new(signatures));
    let declared = Type::new_unit(ctx.db);
    assert_eq!(
        ChangedSignatures::body_parameter(&ctx, 0, declared),
        declared
    );
    assert_eq!(ChangedSignatures::body_result(&ctx), None);
}

#[test]
fn a_caller_finds_the_change_of_the_method_it_calls() {
    let (db, file) = kotlin("class A { fun m() {}\nfun n() {} }\nfun f() {}");
    let mut ctx = context(db.db(), file, 2);
    let owner = class_id(&ctx, "", "A");
    let (changed, other) = (MemberId::new(owner, 0), MemberId::new(owner, 1));
    assert!(ChangedSignatures::of_method(&ctx, changed).is_none());
    let mut signatures = ChangedSignatures::default();
    signatures.methods.insert(
        changed,
        ChangedMethod {
            variadic: Some(true),
            ..ChangedMethod::default()
        },
    );
    ctx.changed_signatures = Some(Arc::new(signatures));
    let found = ChangedSignatures::of_method(&ctx, changed).expect("the change");
    assert_eq!(found.variadic, Some(true));
    assert!(ChangedSignatures::of_method(&ctx, other).is_none());
}

/// What decides is the language that writes the declaration: Kotlin has no
/// type of unknown nullability, whoever calls it, and a Java one keeps it.
#[test]
fn a_caller_reads_a_changed_type_as_the_declaring_language_writes_it() {
    let mut db = TestDb::new();
    let (kotlin, _) = db.add_kotlin("class K { fun m() {} }\nfun f() {}");
    let (java, _) = db.add_java("class J { void m() {} }");
    db.seal_workspace();
    for (reader, index) in [(kotlin, 1), (java, 0)] {
        let ctx = context(db.db(), reader, index);
        let class = class_type(&ctx, class_id(&ctx, "", "K"));
        let platform = class.with_top_nullability(ctx.db, Nullability::Unknown);
        let missing = undeclared(&ctx, DeclOrigin::Error, "Missing");
        for (owner, expected) in [
            (class_id(&ctx, "", "K"), class),
            (class_id(&ctx, "", "J"), platform),
            (missing, platform),
        ] {
            let member = MemberId::new(owner, 0);
            let read = ChangedSignatures::seen_by_caller(&ctx, member, platform);
            assert_eq!(read, expected, "{owner:?}");
            let nullable = class.or_null(ctx.db);
            assert_eq!(
                ChangedSignatures::seen_by_caller(&ctx, member, nullable),
                nullable
            );
        }
        // The caller's own language decides how it reads a Java type.
        let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
        let expected = if reader == kotlin {
            builtin(ctx.db, ctx.view, "Int")
        } else {
            int
        };
        let member = MemberId::new(class_id(&ctx, "", "J"), 0);
        assert_eq!(
            ChangedSignatures::seen_by_caller(&ctx, member, int),
            expected
        );
    }
}
