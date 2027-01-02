// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the context of an expression expects, and the facts a call reads its
//! callee under.

use vlie_hir_queries::{NarrowTarget, Narrowing};
use vlie_inference_context::context::Expected;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::support::{at, call_of, class_of, context, java, kotlin};

fn resolved(ty: Option<InferTy<'_>>) -> Option<Type<'_>> {
    ty.map(|ty| match ty {
        InferTy::Resolved(ty) => ty,
        other => panic!("{other:?} is no type"),
    })
}

/// The innermost context decides, also when it says that it expects nothing.
#[test]
fn the_innermost_context_says_what_is_expected() {
    let (db, file) = java("class A { void f() {} }");
    let mut ctx = context(&*db, file, 0);
    let int = Type::new_primitive(&*db, PrimitiveType::Int);
    assert!(matches!(ctx.expected(), Expected::Nothing));
    ctx.push_expected(Expected::Type(InferTy::Resolved(int)));
    assert_eq!(resolved(ctx.current_expected().cloned()), Some(int));
    ctx.push_expected(Expected::Nothing);
    assert_eq!(resolved(ctx.current_expected().cloned()), None);
    ctx.push_expected(Expected::Unknown);
    assert!(matches!(ctx.expected(), Expected::Unknown));
    ctx.pop_expected();
    ctx.pop_expected();
    assert_eq!(resolved(ctx.current_expected().cloned()), Some(int));
    ctx.pop_expected();
    assert!(matches!(ctx.expected(), Expected::Nothing));
}

/// A condition's Boolean inference hint is available to callable inference
/// without making the condition an assignment or invocation context.
#[test]
fn a_condition_hint_is_not_a_conversion_target() {
    let (db, file) = java("class A { void f() {} }");
    let mut ctx = context(&*db, file, 0);
    let int = InferTy::Resolved(Type::new_primitive(&*db, PrimitiveType::Int));
    let boolean = InferTy::Resolved(Type::new_primitive(&*db, PrimitiveType::Boolean));
    ctx.push_expected(Expected::Type(int.clone()));
    assert_eq!(ctx.expected().conversion_target(), Some(&int));
    ctx.push_expected(Expected::Hint(boolean.clone()));
    assert_eq!(ctx.current_expected(), Some(&boolean));
    assert_eq!(ctx.expected().conversion_target(), None);
    ctx.pop_expected();
    assert_eq!(ctx.expected().conversion_target(), Some(&int));
}

/// A `return` and a `yield` have targets of their own. Each is the innermost
/// one, which can be a body that returns no value.
#[test]
fn a_jump_has_the_target_of_its_innermost_body() {
    let (db, file) = java("class A { void f() {} }");
    let mut ctx = context(&*db, file, 0);
    let int = Type::new_primitive(&*db, PrimitiveType::Int);
    let long = Type::new_primitive(&*db, PrimitiveType::Long);
    ctx.push_return_target(Some(InferTy::Resolved(int)));
    ctx.push_yield_target(Some(InferTy::Resolved(long)));
    assert_eq!(resolved(ctx.return_target()), Some(int));
    assert_eq!(resolved(ctx.yield_target()), Some(long));
    assert!(
        matches!(ctx.expected(), Expected::Nothing),
        "a target is no expected type"
    );
    ctx.push_return_target(None);
    ctx.push_yield_target(None);
    assert_eq!(resolved(ctx.return_target()), None);
    assert_eq!(resolved(ctx.yield_target()), None);
    ctx.pop_return_target();
    assert_eq!(resolved(ctx.return_target()), Some(int));
    assert_eq!(
        resolved(ctx.yield_target()),
        None,
        "the yield is still inside"
    );
    ctx.pop_yield_target();
    assert_eq!(resolved(ctx.yield_target()), Some(long));
    ctx.pop_return_target();
    ctx.pop_yield_target();
    assert_eq!(
        (resolved(ctx.return_target()), resolved(ctx.yield_target())),
        (None, None)
    );
}

/// JLS 9.9: the target of a lambda is a class or interface type. A variable or
/// another kind of type is none.
#[test]
fn only_a_class_type_is_the_target_of_a_function() {
    let (db, file) = java("class A { void f() { g(() -> 1); } } interface I {}");
    let mut ctx = context(&*db, file, 0);
    let lambda = at(&ctx, "() -> 1");
    let interface = class_of(&ctx, "I", &[]);
    let function = TypeKind::Function {
        receiver: None,
        params: Box::new([]),
        ret: interface,
        suspend: false,
    };
    let function = Type::new(&*db, function, Nullability::NotNull);
    let open = ctx.table.fresh_var();
    for (name, expected, target) in [
        ("nothing", Expected::Nothing, None),
        ("unknown", Expected::Unknown, None),
        ("a variable", Expected::Type(open), None),
        ("a primitive", Expected::Type(InferTy::IntLiteral), None),
        (
            "a function type",
            Expected::Type(InferTy::Resolved(function)),
            None,
        ),
        (
            "an interface",
            Expected::Type(InferTy::Resolved(interface)),
            Some(interface),
        ),
        (
            "an inferred one",
            Expected::Inferred(InferTy::Resolved(interface)),
            Some(interface),
        ),
    ] {
        ctx.functional_targets.clear();
        ctx.push_expected(expected);
        ctx.record_functional_target(lambda);
        ctx.pop_expected();
        assert_eq!(
            ctx.functional_targets.get(&lambda).copied(),
            target,
            "{name}"
        );
    }
}

/// A later typing of the lambda without a target keeps the one found before.
#[test]
fn a_target_found_once_stays() {
    let (db, file) = java("class A { void f() { g(() -> 1); } } interface I {}");
    let mut ctx = context(&*db, file, 0);
    let lambda = at(&ctx, "() -> 1");
    let interface = class_of(&ctx, "I", &[]);
    ctx.push_expected(Expected::Type(InferTy::Resolved(interface)));
    ctx.record_functional_target(lambda);
    ctx.pop_expected();
    ctx.record_functional_target(lambda);
    assert_eq!(ctx.functional_targets[&lambda], interface);
}

/// The arguments of a call run after its callee is read, so a cast in one says
/// nothing of the callee.
#[test]
fn a_callee_is_read_under_the_facts_before_the_arguments() {
    let (db, file) = kotlin("fun f(g: G?) { g(g!!) }\nclass G");
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "g");
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name == "g").then_some(id))
        .expect("the parameter");
    let place = NarrowTarget::Local(binding);
    let plain = class_of(&ctx, "G", &[]);
    let nullable = plain.with_top_nullability(&*db, Nullability::Nullable);
    let before = ctx.refinements.freeze_point();
    ctx.refinements.narrow_target(&place, Narrowing::NotNull);

    let read = ctx.callee_type(call, &place, nullable);
    assert_eq!(read, plain, "without an entry the facts in force apply");
    ctx.callee_facts.insert(call, before);
    assert_eq!(ctx.callee_type(call, &place, nullable), nullable);
}
