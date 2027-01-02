// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts of data flow that the members of inner classes read: smart
//! casts, aliases, excluded values and the implicit parameter.

use smallvec::smallvec;
use vlie_hir_queries::{
    BindingId, CapturedIt, ClassImplicitParams, ImplicitParam, InferenceResult, InnerClass,
    MemberId, NarrowTarget, Narrowing, WhenCase,
};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::refinements::LocalRead;
use vlie_type_model::{Nullability, TypeArg};

use super::{argument, boolean, boxed, int, java, kotlin, local, solve};
use crate::support::{
    at, call_of, class_id, class_of, context, finished, open_variable, receiver_capture,
};

const KOTLIN: &str = "fun f(a: Any?, b: Any?) { open(); use(a) }
class Box<T>
enum class Color { RED, GREEN }";

const CLASS: InnerClass = InnerClass::Anonymous(0);

fn binding<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    local(ctx.db, ctx.func, name)
}

/// The facts by place, and for one place what is known of `null`, then the
/// types, the excluded types and the excluded values.
#[test]
fn facts_stand_by_place_and_kind() {
    let (db, file) = kotlin(KOTLIN);
    let ctx = context(&*db, file, 0);
    let (a, b) = (binding(&ctx, "a"), binding(&ctx, "b"));
    let color = class_id(&*db, file, "Color");
    let boxes = boxed(&ctx, TypeArg::Star);
    let ordered = [
        (NarrowTarget::Local(a), Narrowing::NotNull),
        (NarrowTarget::Local(a), Narrowing::Null),
        (NarrowTarget::Local(a), Narrowing::IsType(boxes)),
        (NarrowTarget::Local(a), Narrowing::IsNotType(boxes)),
        (
            NarrowTarget::Local(a),
            Narrowing::NotEqualTo(WhenCase::Boolean(false)),
        ),
        (
            NarrowTarget::Local(a),
            Narrowing::NotEqualTo(WhenCase::Boolean(true)),
        ),
        (
            NarrowTarget::Local(a),
            Narrowing::NotEqualTo(WhenCase::Class(color)),
        ),
        (
            NarrowTarget::Local(a),
            Narrowing::NotEqualTo(WhenCase::Enum(MemberId::new(color, 0))),
        ),
        (
            NarrowTarget::Local(a),
            Narrowing::NotEqualTo(WhenCase::Enum(MemberId::new(color, 1))),
        ),
        (
            NarrowTarget::Local(a),
            Narrowing::NotEqualTo(WhenCase::Null),
        ),
        (NarrowTarget::Local(b), Narrowing::NotNull),
    ];
    let length = ordered.len();
    for start in 0..length {
        let mut ctx = context(&*db, file, 0);
        // A stride with no common factor visits each fact once.
        let walked: Vec<_> = (0..length)
            .map(|step| ordered[(start + step * 7) % length].clone())
            .collect();
        ctx.class_facts.insert(CLASS, walked.into_boxed_slice());
        assert_eq!(finished(ctx).class_facts(CLASS), ordered, "from {start}");
    }
}

/// Two facts of one kind stand in an order of their types, so a second walk
/// that finds them the other way gives an equal result.
#[test]
fn the_order_in_which_types_were_found_does_not_show() {
    let (db, file) = kotlin(KOTLIN);
    let results = [false, true].map(|reversed| {
        let mut ctx = context(&*db, file, 0);
        let a = binding(&ctx, "a");
        let types = [int(&*db), boolean(&*db), boxed(&ctx, TypeArg::Star)];
        let of_type = |ty| {
            [Narrowing::IsType(ty), Narrowing::IsNotType(ty)]
                .map(|fact| (NarrowTarget::Local(a), fact))
        };
        let mut facts: Vec<_> = types.into_iter().flat_map(of_type).collect();
        if reversed {
            facts.reverse();
        }
        ctx.class_facts.insert(CLASS, facts.into_boxed_slice());
        finished(ctx)
    });
    assert_eq!(results[0].class_facts(CLASS).len(), 6);
    assert_eq!(results[0].class_facts(CLASS), results[1].class_facts(CLASS));
}

#[test]
fn a_fact_names_the_solution_of_a_variable() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let place = NarrowTarget::Local(binding(&ctx, "a"));
    let call = call_of(&ctx, "open");
    solve(&mut ctx, call, int(&*db));
    let open = open_variable(&ctx, call);
    let (is, is_not) = (
        boxed(&ctx, TypeArg::Invariant(open)),
        boxed(&ctx, TypeArg::Covariant(open)),
    );
    let facts = Box::new([
        (place.clone(), Narrowing::IsType(is)),
        (place.clone(), Narrowing::IsNotType(is_not)),
    ]);
    ctx.class_facts.insert(CLASS, facts);
    let expected = [
        Narrowing::IsType(boxed(&ctx, TypeArg::Invariant(int(&*db)))),
        Narrowing::IsNotType(boxed(&ctx, TypeArg::Covariant(int(&*db)))),
    ]
    .map(|fact| (place.clone(), fact));
    assert_eq!(finished(ctx).class_facts(CLASS), expected);
}

/// A smart cast to the type of a projected receiver's member names the
/// projection once the invocation is over.
#[test]
fn a_fact_names_the_projection_of_a_captured_receiver() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let place = NarrowTarget::Local(binding(&ctx, "a"));
    let color = class_of(&ctx, "Color", &[]);
    let capture = receiver_capture(&*db, class_id(&*db, file, "Box"), color);
    let open = boxed(&ctx, TypeArg::Invariant(capture));
    let typed = ImplicitParam::Typed(open);
    let params = ClassImplicitParams {
        read: typed,
        calls: Box::new([]),
    };
    ctx.class_facts
        .insert(CLASS, Box::new([(place.clone(), Narrowing::IsType(open))]));
    ctx.class_implicit_params.insert(CLASS, params);
    let projected = boxed(&ctx, TypeArg::Covariant(color));
    let result = finished(ctx);
    assert_eq!(
        result.class_facts(CLASS),
        [(place, Narrowing::IsType(projected))]
    );
    let params = result.class_implicit_params(CLASS).expect("the parameter");
    assert_eq!(params.read, ImplicitParam::Typed(projected));
}

fn class_names() -> [InnerClass; 4] {
    [
        InnerClass::Anonymous(0),
        InnerClass::Anonymous(1),
        InnerClass::Local(0),
        InnerClass::Local(1),
    ]
}

/// Record something for each class, the last of `classes` first.
fn with_classes<'db>(
    mut ctx: InferenceContext<'db>,
    classes: &[InnerClass],
) -> InferenceResult<'db> {
    let (a, b) = (binding(&ctx, "a"), binding(&ctx, "b"));
    for &class in classes {
        let (index, place) = match class {
            InnerClass::Anonymous(index) => (index, NarrowTarget::Local(a)),
            InnerClass::Local(index) => (index, NarrowTarget::Local(b)),
        };
        let case = Narrowing::NotEqualTo(WhenCase::Boolean(index == 0));
        ctx.class_facts
            .insert(class, Box::new([(place.clone(), case)]));
        let alias = (place.clone(), NarrowTarget::Local(a));
        ctx.class_aliases.insert(class, Box::new([alias]));
        let owner = ctx.func;
        let binding = if matches!(class, InnerClass::Anonymous(_)) {
            a
        } else {
            b
        };
        let params = ClassImplicitParams {
            read: ImplicitParam::Unknown,
            calls: Box::new([CapturedIt::Binding { owner, binding }]),
        };
        ctx.class_implicit_params.insert(class, params);
    }
    finished(ctx)
}

/// Each class of the body has facts, aliases and an implicit parameter of its
/// own, and the order of the walk isn't part of the result.
#[test]
fn each_inner_class_has_its_own_facts() {
    let (db, file) = kotlin(KOTLIN);
    let mut classes = class_names();
    let result = with_classes(context(&*db, file, 0), &classes);
    classes.reverse();
    assert!(result == with_classes(context(&*db, file, 0), &classes));
    let ctx = context(&*db, file, 0);
    let (a, b) = (binding(&ctx, "a"), binding(&ctx, "b"));
    for (class, binding, first) in [
        (InnerClass::Anonymous(0), a, true),
        (InnerClass::Anonymous(1), a, false),
        (InnerClass::Local(0), b, true),
        (InnerClass::Local(1), b, false),
    ] {
        let place = NarrowTarget::Local(binding);
        let case = Narrowing::NotEqualTo(WhenCase::Boolean(first));
        assert_eq!(
            result.class_facts(class),
            [(place.clone(), case)],
            "{class:?}"
        );
        let alias = (place, NarrowTarget::Local(a));
        assert_eq!(result.class_aliases(class), [alias], "{class:?}");
        let params = result.class_implicit_params(class).expect("the parameter");
        let owner = ctx.func;
        assert_eq!(
            params.calls[..],
            [CapturedIt::Binding { owner, binding }],
            "{class:?}"
        );
    }
    assert!(result.class_facts(InnerClass::Local(2)).is_empty());
}

/// `it` is published with the same rule as a type. One the walk couldn't
/// know, or that isn't there, stays so.
#[test]
fn an_implicit_parameter_names_the_solution_of_a_variable() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "open");
    solve(&mut ctx, call, int(&*db));
    let open = ImplicitParam::Typed(open_variable(&ctx, call));
    let binding = CapturedIt::Binding {
        owner: ctx.func,
        binding: binding(&ctx, "a"),
    };
    let parameter = |param, read| CapturedIt::Parameter { param, read };
    let params = ClassImplicitParams {
        read: open,
        calls: Box::new([
            parameter(open, true),
            binding,
            parameter(ImplicitParam::Absent, false),
            parameter(ImplicitParam::Unknown, false),
        ]),
    };
    ctx.class_implicit_params.insert(CLASS, params);
    let solved = ImplicitParam::Typed(int(&*db));
    let expected = ClassImplicitParams {
        read: solved,
        calls: Box::new([
            parameter(solved, true),
            binding,
            parameter(ImplicitParam::Absent, false),
            parameter(ImplicitParam::Unknown, false),
        ]),
    };
    assert_eq!(finished(ctx).class_implicit_params(CLASS), Some(&expected));
}

const JAVA: &str = "class Box<T> { void f(Object a) { open(); } }";

/// A type that no result can hold says nothing: a fact or an exclusion of it
/// is left out, a parameter of it is unknown, and a lambda has no receiver.
/// Outside Kotlin such a type is the capture of one invocation.
#[test]
fn a_fact_about_an_undecided_type_is_left_out() {
    let (db, file) = java(JAVA);
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "open");
    let place = NarrowTarget::Local(binding(&ctx, "a"));
    let class = class_of(&ctx, "Box", &[]);
    let capture = receiver_capture(&*db, class_id(&*db, file, "Box"), class);
    let facts = [
        Narrowing::IsType(capture),
        Narrowing::IsNotType(capture),
        Narrowing::NotNull,
        Narrowing::IsNotType(class),
    ];
    let of_class = facts.clone().map(|fact| (place.clone(), fact));
    ctx.class_facts.insert(CLASS, Box::new(of_class));
    ctx.ruled_out.insert(call, Box::new(facts));
    let typed = ImplicitParam::Typed(capture);
    let params = ClassImplicitParams {
        read: typed,
        calls: Box::new([CapturedIt::Parameter {
            param: typed,
            read: true,
        }]),
    };
    ctx.class_implicit_params.insert(CLASS, params);
    let result = finished(ctx);
    let decided = [Narrowing::NotNull, Narrowing::IsNotType(class)];
    assert_eq!(result.ruled_out(call), decided);
    assert_eq!(
        result.class_facts(CLASS),
        decided.map(|fact| (place.clone(), fact))
    );
    let params = result.class_implicit_params(CLASS).expect("the parameter");
    assert_eq!(params.read, ImplicitParam::Unknown);
    let unknown = CapturedIt::Parameter {
        param: ImplicitParam::Unknown,
        read: true,
    };
    assert_eq!(params.calls[..], [unknown]);
}

/// Most bodies have no rare fact, and a result without any is small.
#[test]
fn an_exclusion_of_nothing_is_no_fact() {
    let (db, file) = java(JAVA);
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "open");
    let class = class_of(&ctx, "Box", &[]);
    let capture = receiver_capture(&*db, class_id(&*db, file, "Box"), class);
    ctx.ruled_out
        .insert(call, Box::new([Narrowing::IsNotType(capture)]));
    assert!(!finished(ctx).has_extras());
}

/// A `when` excludes the types that an earlier test of its subject found
/// false, each with its variables solved.
#[test]
fn an_excluded_type_names_the_solution_of_a_variable() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let (call, when) = (call_of(&ctx, "open"), call_of(&ctx, "use"));
    solve(&mut ctx, call, int(&*db));
    let open = boxed(&ctx, TypeArg::Invariant(open_variable(&ctx, call)));
    let facts = [
        Narrowing::IsNotType(open),
        Narrowing::NotEqualTo(WhenCase::Null),
    ];
    ctx.ruled_out.insert(when, Box::new(facts));
    let expected = [
        Narrowing::IsNotType(boxed(&ctx, TypeArg::Invariant(int(&*db)))),
        Narrowing::NotEqualTo(WhenCase::Null),
    ];
    let result = finished(ctx);
    assert_eq!(result.ruled_out(when), expected);
    assert!(result.ruled_out(call).is_empty());
}

/// What was ruled out of a local holds at the `when` only while no closure can
/// write the local in between. Whether one runs in place is known at the end
/// of the body, and every local that the subject reads counts.
#[test]
fn a_write_in_between_gives_an_excluded_value_back() {
    let source = "fun f(y: Any?) { var x: Any? = 1; run { x = 2 }; use(x, y) }";
    for (reads, in_place, kept) in [
        (&["x"][..], true, true),
        (&["x"], false, false),
        (&["y"], false, true),
        (&["y", "x"], false, false),
        (&["y", "x"], true, true),
    ] {
        let (db, file) = kotlin(source);
        let mut ctx = context(&*db, file, 0);
        let (when, read) = (call_of(&ctx, "use"), argument(&ctx, "use"));
        let lambda = at(&ctx, "{ x = 2 }");
        if in_place {
            ctx.in_place_closures.insert(lambda);
        }
        let read = LocalRead {
            body: ctx.func,
            expr: read,
            scope: ctx.bwsm.scopes.scope_of(read),
            at: ctx.expr_range(read).start(),
            narrowed: None,
        };
        ctx.ruled_out.insert(when, Box::new([Narrowing::NotNull]));
        let mut locals = smallvec![];
        for name in reads {
            locals.push((ctx.func, binding(&ctx, name), read));
        }
        ctx.ruled_out_locals.insert(when, locals);
        let facts = finished(ctx).ruled_out(when).to_vec();
        let expected: &[Narrowing<'_>] = if kept { &[Narrowing::NotNull] } else { &[] };
        assert_eq!(facts, expected, "{reads:?}, in place: {in_place}");
    }
}

/// An excluded type keeps what is said of `null` in it.
#[test]
fn an_excluded_type_keeps_its_nullability() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let when = call_of(&ctx, "use");
    let nullable = int(&*db).with_top_nullability(&*db, Nullability::Nullable);
    ctx.ruled_out
        .insert(when, Box::new([Narrowing::IsNotType(nullable)]));
    assert_eq!(
        finished(ctx).ruled_out(when),
        [Narrowing::IsNotType(nullable)]
    );
}
