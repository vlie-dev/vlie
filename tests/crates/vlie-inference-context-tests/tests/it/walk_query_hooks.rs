// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The link-time hooks of the walk. This binary links the hooks of body-scope
//! resolution and none of the others, which answer as if nothing were inferred.

use rowan::TextSize;
use vlie_hir_queries::Expr;
use vlie_hir_queries::file_functions;
use vlie_inference_context::walk_query_hooks::body_inference_with_facts;
use vlie_inference_context::walk_query_hooks::callback_thrown;
use vlie_inference_context::walk_query_hooks::kotlin_member_hidden;
use vlie_inference_context::walk_query_hooks::resolve_narrow_target;
use vlie_inference_context::walk_query_hooks::resolve_type_ref_in_body_scope;
use vlie_inference_context::walk_query_hooks::sam_function_shape;
use vlie_inference_flow_facts::NarrowTarget;
use vlie_item_tree::Name;
use vlie_item_tree::TypeRef;
use vlie_salsa::DeclOrigin;
use vlie_salsa::FqName;
use vlie_salsa::TypeId;
use vlie_type_model::Nullability;
use vlie_type_model::Type;

use crate::hooks::resolve_with;
use crate::support::context;
use crate::support::expr_where;
use crate::support::java;
use crate::support::kotlin;

#[test]
fn a_body_has_no_inference_without_the_crate_that_infers_it() {
    let (db, file) = java("class A { int m() { return 1; } }");
    let db = db.db();
    let inferred = body_inference_with_facts(db, file_functions(db, file)[0]);
    assert_eq!(inferred.result.expr_types.iter().count(), 0);
    assert!(inferred.result.diagnostics.is_empty());
    assert!(inferred.facts.coercions.is_empty());
    assert!(inferred.facts.captured_mutable_locals.is_empty());
}

#[test]
fn nothing_is_known_of_a_callback_without_the_crate_that_types_it() {
    let (db, file) = java("class A { void m() { run(() -> { }); } }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let lambda = expr_where(&ctx, |expr| matches!(expr, Expr::Lambda { .. }));
    assert_eq!(callback_thrown(&ctx, lambda), None);
    assert_eq!(sam_function_shape(Type::new_unit(db), &ctx), None);
}

#[test]
fn the_linked_resolver_gets_the_written_type_and_its_offset() {
    let (db, file) = java("class A { void m() {} }");
    let db = db.db();
    let ctx = context(db, file, 0);
    resolve_with(
        |ctx, written, at| {
            let wanted = TypeRef::named([], Name::new("Wanted"));
            match at {
                Some(offset) if *written == wanted && offset == TextSize::new(7) => {
                    Type::new_unit(ctx.db)
                }
                None if *written == wanted => Type::new_never(ctx.db, Nullability::NotNull),
                _ => Type::new_error(ctx.db),
            }
        },
        |_, _, _, _| false,
    );
    let wanted = TypeRef::named([], Name::new("Wanted"));
    let other = TypeRef::named([], Name::new("Other"));
    for (written, at, expected) in [
        (&wanted, Some(TextSize::new(7)), Type::new_unit(db)),
        (&wanted, None, Type::new_never(db, Nullability::NotNull)),
        (&other, None, Type::new_error(db)),
    ] {
        let given = resolve_type_ref_in_body_scope(&ctx, written, at);
        assert_eq!(given, expected, "{written:?} at {at:?}");
    }
}

#[test]
fn the_linked_visibility_gets_the_site_the_owner_and_the_index() {
    let (db, file) = kotlin("fun f() {}");
    let db = db.db();
    let ctx = context(db, file, 0);
    resolve_with(
        |ctx, _, _| Type::new_error(ctx.db),
        |ctx, site, owner, index| {
            let name = |class: TypeId<'_>| class.fqn(ctx.db).display();
            (name(site).as_str(), name(owner).as_str(), index) == ("Site", "Owner", 3)
        },
    );
    let class = |name| TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &[name]));
    let (site, owner) = (class("Site"), class("Owner"));
    assert!(kotlin_member_hidden(&ctx, site, owner, 3));
    assert!(!kotlin_member_hidden(&ctx, site, owner, 2));
    assert!(!kotlin_member_hidden(&ctx, owner, site, 3));
}

#[test]
fn the_linked_places_tell_a_local_from_an_expression_that_names_none() {
    let (db, file) = kotlin("fun f(x: Any?) { g(x) }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let read = expr_where(&ctx, |expr| matches!(expr, Expr::Path(_)));
    assert!(matches!(
        resolve_narrow_target(&ctx, read),
        Some(NarrowTarget::Local(_))
    ));
    let call = expr_where(&ctx, |expr| matches!(expr, Expr::Call { .. }));
    assert_eq!(resolve_narrow_target(&ctx, call), None);
}
