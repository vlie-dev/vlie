// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The records the walk keeps of calls, reads and expected types.

use rowan::{TextRange, TextSize};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{NarrowTarget, Narrowing, TypeName};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::{
    CallContractNarrowings, CallbackInputs, Expected, InProgressResult, Invocation,
    PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast, UnstableTypeTest,
};
use vlie_inference_context::refinements::LocalRead;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

use crate::support::{at, class_id, class_of, context, kotlin};

/// Only a written and an inferred type are types the context expects. What a
/// callback takes says nothing of the callback's own type.
#[test]
fn an_expectation_has_a_type_only_when_one_is_known() {
    let (db, _) = kotlin("class A");
    let int = Type::new_primitive(&*db, PrimitiveType::Int);
    let inputs = CallbackInputs {
        receiver: None,
        params: Box::new([int]),
        suspend: false,
    };
    let known = || InferTy::Resolved(int);
    for (name, expected, ty) in [
        ("nothing", Expected::Nothing, None),
        ("unknown", Expected::Unknown, None),
        ("inputs", Expected::CallbackInputs(inputs.into()), None),
        ("inferred", Expected::Inferred(known()), Some(int)),
        ("written", Expected::Type(known()), Some(int)),
        ("hint", Expected::Hint(known()), Some(int)),
        ("default", Expected::default(), None),
    ] {
        let given = expected.ty().map(|ty| match ty {
            InferTy::Resolved(ty) => *ty,
            other => panic!("{name}: {other:?}"),
        });
        assert_eq!(given, ty, "{name}");
    }
}

/// A parameter whose type isn't known is unknown, which is not the same as a
/// declaration that writes no type.
#[test]
fn a_missing_type_is_unknown_for_an_argument_and_nothing_for_a_declaration() {
    let (db, _) = kotlin("class A");
    let int = || {
        Some(InferTy::Resolved(Type::new_primitive(
            &*db,
            PrimitiveType::Int,
        )))
    };
    assert!(matches!(Expected::of_argument(None), Expected::Unknown));
    assert!(matches!(Expected::from(None), Expected::Nothing));
    assert!(matches!(Expected::of_argument(int()), Expected::Type(_)));
    assert!(matches!(Expected::from(int()), Expected::Type(_)));
}

/// A contract that says something of one outcome alone is still a contract.
#[test]
fn a_contract_says_nothing_only_when_no_outcome_does() {
    let (db, file) = kotlin("fun f(a: Any?) { a }");
    let ctx = context(&*db, file, 0);
    let binding = ctx.resolve_local(at(&ctx, "a")).expect("the parameter");
    let fact = || vec![(NarrowTarget::Local(binding), Narrowing::NotNull)];
    assert!(CallContractNarrowings::default().is_empty());
    let empty = CallContractNarrowings::default;
    for (name, contract) in [
        (
            "true",
            CallContractNarrowings {
                on_true: fact(),
                ..empty()
            },
        ),
        (
            "false",
            CallContractNarrowings {
                on_false: fact(),
                ..empty()
            },
        ),
        (
            "null",
            CallContractNarrowings {
                on_null: fact(),
                ..empty()
            },
        ),
        (
            "not null",
            CallContractNarrowings {
                on_not_null: fact(),
                ..empty()
            },
        ),
    ] {
        assert!(!contract.is_empty(), "{name}");
    }
}

/// JLS 15.12.2.6: an unchecked conversion of an argument, or one that the
/// reduction of a bound needed, makes the invocation unchecked.
#[test]
fn an_invocation_is_unchecked_by_an_argument_or_a_bound() {
    let (db, file) = kotlin("class A\nfun f() { f() }");
    let index = usize::from(vlie_hir_queries::file_functions(&*db, file).len() > 1);
    let ctx = (0..=index)
        .map(|index| context(&*db, file, index))
        .find(|ctx| ctx.bwsm.body.exprs.iter().count() > 1)
        .expect("the body of f");
    let call = crate::support::call_of(&ctx, "f");
    let target = class_of(&ctx, "A", &[]);
    for (arguments, unchecked_bound, unchecked) in [
        (vec![], false, false),
        (vec![], true, true),
        (vec![(call, target)], false, true),
        (vec![(call, target)], true, true),
    ] {
        let invocation = Invocation {
            polymorphic_signature: false,
            member: (class_id(&*db, file, "A"), 0),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: arguments.clone(),
            unchecked_bound,
        };
        assert_eq!(
            invocation.is_unchecked(),
            unchecked,
            "{} arguments and {unchecked_bound}",
            arguments.len()
        );
    }
}

fn report(at: u32) -> Diagnostic {
    let range = TextRange::at(TextSize::new(at), TextSize::new(1));
    Diagnostic::new(DiagnosticKind::KMutablePropertySmartcastImpossible, range)
}

/// A read of the parameter `a` of `ctx`'s body, narrowed to `narrowed`.
fn local_read<'db>(
    ctx: &InferenceContext<'db>,
    declared: Type<'db>,
    narrowed: Type<'db>,
) -> PendingLocalSmartcast<'db> {
    let expr = at(ctx, "a");
    PendingLocalSmartcast {
        read_expr: expr,
        owner: ctx.func,
        binding: ctx.resolve_local(expr).expect("the parameter"),
        read: LocalRead {
            body: ctx.func,
            expr,
            scope: ctx.bwsm.scopes.scope_of(expr),
            at: TextSize::new(0),
            narrowed: Some(narrowed),
        },
        kind: DiagnosticKind::KMutablePropertySmartcastImpossible,
        declared,
        narrowed,
        recorded_smart_cast: false,
        suppress_diagnostic: false,
    }
}

/// A demand for a value without `null` takes it from the declared type and,
/// for a local, from the narrowed one.
#[test]
fn a_demand_without_null_drops_it_from_both_types() {
    let (db, file) = kotlin("fun f(a: A?) { a }\nclass A");
    let ctx = context(&*db, file, 0);
    let plain = class_of(&ctx, "A", &[]);
    let nullable = plain.with_top_nullability(&*db, Nullability::Nullable);

    let member = SmartcastDemand::Member(UnstableSmartcast {
        declared: nullable,
        report: report(1),
    });
    assert_eq!(member.declared(), nullable);
    let member = member.non_null(&*db, ctx.view);
    assert_eq!(member.declared(), plain);
    let SmartcastDemand::Member(cast) = member else {
        panic!("a member stays a member")
    };
    assert_eq!(cast.report, report(1));

    let local = SmartcastDemand::Local(local_read(&ctx, nullable, nullable));
    assert_eq!(local.declared(), nullable);
    let SmartcastDemand::Local(local) = local.non_null(&*db, ctx.view) else {
        panic!("a local stays a local")
    };
    assert_eq!((local.declared, local.narrowed), (plain, plain));
}

/// A member read is reported at once. Whether a local is stable is known only
/// after the whole body, so its demand waits, once for each read.
#[test]
fn a_member_is_reported_at_once_and_a_local_waits() {
    let (db, file) = kotlin("fun f(a: A?) { a }\nclass A");
    let ctx = context(&*db, file, 0);
    let plain = class_of(&ctx, "A", &[]);
    let nullable = plain.with_top_nullability(&*db, Nullability::Nullable);
    let member = |at| {
        SmartcastDemand::Member(UnstableSmartcast {
            declared: nullable,
            report: report(at),
        })
    };
    let first = local_read(&ctx, nullable, nullable);
    let second = local_read(&ctx, nullable, plain);
    let read = first.read_expr;

    let mut found = InProgressResult::default();
    found.require_smartcasts([member(2), SmartcastDemand::Local(first), member(1)]);
    assert_eq!(found.diagnostics, [report(2), report(1)]);
    assert_eq!(found.pending_local_smartcasts.len(), 1);
    assert_eq!(found.pending_local_smartcasts[&read].narrowed, nullable);

    found.require_type_test(UnstableTypeTest {
        narrowed: plain,
        demands: [SmartcastDemand::Local(second)].into_iter().collect(),
    });
    assert_eq!(found.diagnostics.len(), 2, "a local adds no report");
    assert_eq!(
        found.pending_local_smartcasts.len(),
        1,
        "one demand for each read"
    );
    assert_eq!(found.pending_local_smartcasts[&read].narrowed, plain);
}

/// `A` alone names a type. `A::class` has a value, so it is no type name.
#[test]
fn only_a_plain_type_name_names_a_type() {
    let (db, file) = kotlin("fun f(a: A?) { a; f(a) }\nclass A");
    let ctx = context(&*db, file, 0);
    let class = class_id(&*db, file, "A");
    let (name, literal, other) = (at(&ctx, "a"), at(&ctx, "f(a)"), at(&ctx, "{ a; f(a) }"));
    let mut found = InProgressResult::default();
    found.record_type_name(name, class);
    found
        .type_names
        .insert(literal, TypeName::ClassLiteral(class));
    for (expr, named) in [(name, Some(class)), (literal, None), (other, None)] {
        assert_eq!(found.type_name(expr), named);
        assert_eq!(found.is_type_name(expr), named.is_some());
    }
}

/// An expression typed again has its last type.
#[test]
fn the_last_type_recorded_for_an_expression_stands() {
    let (db, file) = kotlin("fun f(a: A?) { a }\nclass A");
    let mut ctx = context(&*db, file, 0);
    let expr = at(&ctx, "a");
    let plain = class_of(&ctx, "A", &[]);
    for ty in [
        plain.with_top_nullability(&*db, Nullability::Nullable),
        plain,
    ] {
        ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
        assert!(matches!(ctx.recorded_ty(expr), InferTy::Resolved(given) if given == ty));
    }
}
