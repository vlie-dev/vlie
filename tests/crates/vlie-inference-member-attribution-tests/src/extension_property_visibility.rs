// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context};
use vlie_declaration_index::KotlinApiUseSite;
use vlie_inference_member_attribution::extension_property_visibility::*;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;
use vlie_type_model::{PrimitiveType, Type};

#[test]
fn extension_property_search_filters_visibility_and_acceptance() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Value\nclass Owner { val Value.answer: Int get() = 1; private val Value.hidden: Int get() = 2; fun f() { answer } }\nfun f() {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let owner = applied(ctx.db, class(ctx.db, "Owner"), vec![]);
    let names = declared_by(&ctx, owner, "answer", KotlinApiUseSite::Read);
    assert_eq!(names.len(), 1);
    assert!(declared_by(&ctx, owner, "hidden", KotlinApiUseSite::Read).is_empty());
    assert!(
        declared_by(
            &ctx,
            Type::new_primitive(ctx.db, PrimitiveType::Int),
            "answer",
            KotlinApiUseSite::Read
        )
        .is_empty()
    );
    let body_ctx = context(fixture.db(), file, 1, 2);
    let expr = body_ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Path(_)).then_some(id))
        .expect("property name");
    let level = in_scope(
        &body_ctx,
        expr,
        "answer",
        KotlinApiUseSite::Read,
        &|_, _| true,
    )
    .expect("implicit dispatch");
    assert_eq!(level.names, names);
    assert_eq!(level.dispatch, Some(owner));
    assert!(
        in_scope(
            &body_ctx,
            expr,
            "answer",
            KotlinApiUseSite::Read,
            &|_, _| false
        )
        .is_none()
    );
}

#[test]
fn lexical_property_precedes_nullable_dispatch_and_nullable_dispatch_is_fallback() {
    use vlie_type_model::{Nullability, TypeKind};
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Value\nclass Owner { val Value.answer: Int get() = 1 }\nval Value.answer: Int get() = 2\nfun Owner?.f() { answer }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "Owner");
    let path = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Path(_)).then_some(id))
        .expect("name");
    let lexical = in_scope(&ctx, path, "answer", KotlinApiUseSite::Read, &|_, _| true)
        .expect("lexical property");
    assert!(lexical.dispatch.is_none());
    let fallback = in_scope(
        &ctx,
        path,
        "answer",
        KotlinApiUseSite::Read,
        &|_, dispatch| dispatch.is_some(),
    )
    .expect("nullable receiver fallback");
    let receiver = fallback.dispatch.expect("dispatch receiver");
    assert_eq!(receiver.nullability(ctx.db), Nullability::Nullable);
    assert!(matches!(receiver.kind(ctx.db),TypeKind::Applied{base,..} if *base==owner));
    assert_eq!(fallback.names.len(), 1);
    assert!(in_scope(&ctx, path, "absent", KotlinApiUseSite::Read, &|_, _| true).is_none());
}

#[test]
fn dispatch_lookup_reads_inherited_extension_property() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Value\nopen class Parent { val Value.answer: Int get() = 1 }\nclass Child : Parent() { fun f() { answer } }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let parent = class(ctx.db, "Parent");
    let child = applied(ctx.db, class(ctx.db, "Child"), vec![]);
    let names = declared_by(&ctx, child, "answer", KotlinApiUseSite::Read);
    assert_eq!(names.len(), 1);
    assert!(
        matches!(names[0],ResolvedName::Member{owner,..}|ResolvedName::Extension{receiver:owner,..} if owner==parent)
    );
    let path = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Path(_)).then_some(id))
        .unwrap();
    let found = in_scope(&ctx, path, "answer", KotlinApiUseSite::Read, &|_, _| true).unwrap();
    assert_eq!(found.names, names);
    assert_eq!(found.dispatch, Some(child));
}

#[test]
fn local_and_anonymous_dispatch_inherit_extension_properties_with_accessor_availability() {
    use vlie_hir_queries::{Expr, InnerClass, InnerMember, InnerStep};
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Value\nopen class Parent { @get:SinceKotlin(\"99.0\") var Value.getterNew: Int get() = 1; set(value) {}\n @set:SinceKotlin(\"99.0\") var Value.setterNew: Int get() = 2; set(value) {}\n var Value.both: Int get() = 3; set(value) {}\n @SinceKotlin(\"99.0\") val Value.unavailable: Int get() = 4 }\nfun use() { class Local: Parent() { fun f() { both } }; val a = object: Parent() { fun f() { both } } }",
    );
    fixture.seal_workspace();
    let outer = context(fixture.db(), file, 2, 0);
    let db = outer.db;
    let parent = class(db, "Parent");
    for inner in [InnerClass::Local(0), InnerClass::Anonymous(0)] {
        let func = outer.func.child(
            db,
            InnerStep {
                class: inner,
                member: InnerMember::Method(0),
            },
        );
        let ctx = vlie_inference_context::context::InferenceContext::new(
            db,
            func,
            vlie_hir_queries::function_body(db, func),
            vlie_name_resolution::file_import_map(db, file),
        );
        let path = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Path(_)).then_some(id))
            .unwrap();
        for (name, site, available) in [
            ("getterNew", KotlinApiUseSite::Read, false),
            ("getterNew", KotlinApiUseSite::Write, true),
            ("getterNew", KotlinApiUseSite::Reference, true),
            ("setterNew", KotlinApiUseSite::Read, true),
            ("setterNew", KotlinApiUseSite::Write, false),
            ("setterNew", KotlinApiUseSite::Reference, true),
            ("both", KotlinApiUseSite::Reference, true),
            ("unavailable", KotlinApiUseSite::Reference, false),
        ] {
            let found = in_scope(&ctx, path, name, site, &|_, _| true);
            assert_eq!(found.is_some(), available, "{inner:?} {name} {site:?}");
            if let Some(level) = found {
                assert!(level.dispatch.is_some());
                assert!(
                    matches!(level.names.as_slice(),[ResolvedName::Member{owner,..}|ResolvedName::Extension{receiver:owner,..}] if *owner==parent)
                );
            }
        }
    }
}
