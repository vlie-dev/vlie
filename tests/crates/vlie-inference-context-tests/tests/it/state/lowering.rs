// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts a body keeps for lowering, and the types no coercion may name.

use vlie_hir_queries::{DefId, DefKind, ExprId, SolvedTypeArgs, SparseMap};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::state::{
    BodyLoweringFacts, LoweringInvocation, LoweringReferenceSite, is_coercion_error,
};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{
    CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind, WarningEnhancementOrigin,
};
use vlie_type_views::kotlin_view::builtin;

use super::{class_id, class_type, undeclared};
use crate::support::{context, kotlin};

fn expr<'db>(raw: u32) -> ExprId<'db> {
    ExprId::from_raw(raw.into())
}

fn in_body(check: impl for<'db> FnOnce(&InferenceContext<'db>)) {
    let (db, file) = kotlin("class A\nclass Box<T>\nfun f() {}");
    check(&context(db.db(), file, 0));
}

#[test]
fn a_body_without_facts_answers_for_no_expression() {
    let facts = BodyLoweringFacts::empty();
    for expr in [expr(0), expr(7)] {
        assert!(facts.invocation(expr).is_none());
        assert!(facts.method_type_args(expr).is_none());
        assert_eq!(facts.assignment_target(expr), None);
        assert_eq!(facts.functional_target(expr), None);
        assert_eq!(facts.lambda_target(expr), None);
        assert!(facts.reference_site(expr).is_none());
    }
    assert!(facts.intrinsic_signatures.is_empty());
    assert!(facts.argument_targets.is_empty());
    assert!(facts.lambda_receiver_scopes.is_empty());
    assert!(facts.captured_mutable_locals.is_empty());
    assert!(facts.coercions.is_empty());
}

/// Each target is asked for by its own use of the expression.
#[test]
fn each_fact_is_found_by_its_expression_and_its_kind() {
    in_body(|ctx| {
        let class = class_id(ctx, "", "A");
        let [assigned, functional, lambda] = [
            PrimitiveType::Int,
            PrimitiveType::Long,
            PrimitiveType::Double,
        ]
        .map(|of| Type::new_primitive(ctx.db, of));
        let site = LoweringReferenceSite {
            qualifier_type: Some(assigned),
            bound: true,
            name: "m".into(),
            raw_qualifier: false,
            kotlin_adapted: false,
            kotlin_property_mutable: None,
        };
        let invocation = LoweringInvocation {
            member: DefId::new(DefKind::Type(class)),
            polymorphic_signature: false,
            vararg_element: Some(lambda),
            unchecked_args: Box::new([]),
            unchecked_bound: false,
            polymorphic_cast_target: None,
            signature_parameters: None,
            signature_result: None,
            extension_receiver: None,
            suspend: false,
        };
        let solved = SolvedTypeArgs {
            owner: class,
            args: Box::new([functional]),
        };
        let facts = BodyLoweringFacts {
            invocations: SparseMap::from_entries(vec![(expr(1), invocation)]),
            method_type_args: SparseMap::from_entries(vec![(expr(2), solved)]),
            assignment_targets: SparseMap::from_entries(vec![(expr(3), assigned)]),
            functional_targets: SparseMap::from_entries(vec![(expr(4), functional)]),
            lambda_targets: SparseMap::from_entries(vec![(expr(5), lambda)]),
            reference_sites: SparseMap::from_entries(vec![(expr(6), site.clone())]),
            ..BodyLoweringFacts::empty()
        };
        for raw in 0..8 {
            let id = expr(raw);
            let element = facts.invocation(id).map(|found| found.vararg_element);
            assert_eq!(element, (raw == 1).then_some(Some(lambda)), "{raw}");
            let args = facts.method_type_args(id).map(|found| &found.args[..]);
            assert_eq!(args, (raw == 2).then_some(&[functional][..]), "{raw}");
            let targets = [
                facts.assignment_target(id),
                facts.functional_target(id),
                facts.lambda_target(id),
            ];
            let expected = [(3, assigned), (4, functional), (5, lambda)]
                .map(|(at, ty)| (raw == at).then_some(ty));
            assert_eq!(targets, expected, "{raw}");
            assert_eq!(
                facts.reference_site(id),
                (raw == 6).then_some(&site),
                "{raw}"
            );
        }
    });
}

/// The type of `kind`, not null.
fn of<'db>(ctx: &InferenceContext<'db>, kind: TypeKind<'db>) -> Type<'db> {
    Type::new(ctx.db, kind, Nullability::NotNull)
}

/// Every type that holds `part` directly, and one that holds it deeper.
fn holders<'db>(ctx: &InferenceContext<'db>, part: Type<'db>) -> Vec<Type<'db>> {
    let (class, boxed) = (class_id(ctx, "", "A"), class_id(ctx, "", "Box"));
    let plain = class_type(ctx, class);
    let applied = |arg, outer| TypeKind::Applied {
        base: boxed,
        args: Box::new([arg]),
        outer,
    };
    let captured = |upper, lower| TypeKind::Captured {
        owner: boxed,
        index: 0,
        upper,
        lower,
        site: CaptureSite::Receiver,
        siblings: Box::new([]),
    };
    let function = |receiver, param, ret| TypeKind::Function {
        receiver,
        params: Box::new([param]),
        ret,
        suspend: false,
    };
    let deep = of(ctx, applied(TypeArg::Covariant(part), None));
    let flexible = |lower, upper| TypeKind::Flexible { lower, upper };
    vec![
        part,
        of(ctx, applied(TypeArg::Invariant(part), None)),
        of(ctx, applied(TypeArg::Contravariant(part), None)),
        of(ctx, applied(TypeArg::Star, Some(part))),
        of(ctx, applied(TypeArg::Invariant(deep), None)),
        of(ctx, TypeKind::Array(part)),
        of(ctx, function(Some(part), plain, plain)),
        of(ctx, function(None, part, plain)),
        of(ctx, function(None, plain, part)),
        of(ctx, TypeKind::Intersection(Box::new([plain, part]))),
        of(ctx, flexible(part, plain)),
        of(ctx, flexible(plain, part)),
        of(ctx, captured(part, None)),
        of(ctx, captured(plain, Some(part))),
    ]
}

#[test]
fn a_type_with_an_unresolved_part_is_no_coercion_target() {
    in_body(|ctx| {
        let missing = class_type(ctx, undeclared(ctx, DeclOrigin::Error, "Missing"));
        for part in [Type::new_error(ctx.db), missing] {
            for ty in holders(ctx, part) {
                assert!(is_coercion_error(ctx.db, ty), "{ty:?}");
            }
        }
    });
}

/// Without the standard library its builtins have no declaration, and yet
/// each is the type it names.
#[test]
fn a_builtin_of_a_missing_standard_library_is_a_coercion_target() {
    in_body(|ctx| {
        let list = TypeId::new(
            ctx.db,
            DeclOrigin::Error,
            FqName::from_segments("kotlin.collections", &["List"]),
        );
        let any = builtin(ctx.db, ctx.view, "Any");
        assert!(any.has_error(ctx.db), "no library declares it here");
        for part in [
            any,
            builtin(ctx.db, ctx.view, "String"),
            class_type(ctx, list),
            class_type(ctx, class_id(ctx, "", "A")),
            Type::new_primitive(ctx.db, PrimitiveType::Int),
            Type::null_type(ctx.db),
        ] {
            for ty in holders(ctx, part) {
                assert!(!is_coercion_error(ctx.db, ty), "{ty:?}");
            }
        }
        // Its argument still counts.
        let of_missing = TypeKind::Applied {
            base: list,
            args: Box::new([TypeArg::Invariant(Type::new_error(ctx.db))]),
            outer: None,
        };
        assert!(is_coercion_error(ctx.db, of(ctx, of_missing)));
    });
}

/// A coercion is between the types themselves; a warning about one is none of
/// its parts.
#[test]
fn an_unresolved_warning_leaves_the_type_a_coercion_target() {
    in_body(|ctx| {
        let origin = WarningEnhancementOrigin::JavaAnnotation;
        let missing = class_type(ctx, undeclared(ctx, DeclOrigin::Error, "Missing"));
        let ty = class_type(ctx, class_id(ctx, "", "A"))
            .with_warning_enhancement(ctx.db, missing, origin);
        assert!(!is_coercion_error(ctx.db, ty));
    });
}

/// A type shared by many parts is searched once.
#[test]
fn a_type_with_many_shared_parts_is_searched_once() {
    in_body(|ctx| {
        let mut ty = builtin(ctx.db, ctx.view, "Any");
        for _ in 0..64 {
            let kind = TypeKind::Function {
                receiver: Some(ty),
                params: Box::new([ty]),
                ret: ty,
                suspend: false,
            };
            ty = of(ctx, kind);
        }
        assert!(!is_coercion_error(ctx.db, ty));
    });
}
