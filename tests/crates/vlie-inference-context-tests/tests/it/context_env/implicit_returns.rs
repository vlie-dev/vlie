// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The implicit return types a body reads, of which only those its types use
//! count.

use vlie_hir_queries::{FunctionLoc, file_functions};
use vlie_inference_context::InferenceContext;
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::{Nullability, PrimitiveType, Type};

use crate::hooks::return_types_with;
use crate::support::{context, finished, kotlin};

const SOURCE: &str = "fun f() = 1\nfun a() = 1\nfun b() = 2\nfun c() = 3";

fn bodies(db: &dyn Db, file: SourceFile) -> [FunctionLoc<'_>; 3] {
    let functions = file_functions(db, file);
    [functions[1], functions[2], functions[3]]
}

/// The bodies that `walk` leaves as read, in the order of the file.
fn read_by(
    walk: impl for<'db> FnOnce(&mut InferenceContext<'db>, [FunctionLoc<'db>; 3]),
) -> Vec<char> {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let bodies = bodies(&*db, file);
    walk(&mut ctx, bodies);
    let result = finished(ctx);
    let names = bodies.into_iter().zip(['a', 'b', 'c']);
    let read = result.implicit_returns_read();
    assert!(read.iter().all(|body| bodies.contains(body)));
    names
        .filter(|(body, _)| read.contains(body))
        .map(|(_, name)| name)
        .collect()
}

#[test]
fn a_recorded_body_counts_once() {
    let (db, file) = kotlin(SOURCE);
    let ctx = context(&*db, file, 0);
    let [a, ..] = bodies(&*db, file);
    ctx.record_implicit_return(a);
    ctx.record_implicit_return(a);
    assert_eq!(finished(ctx).implicit_returns_read(), [a]);
}

/// A candidate that isn't taken adds no dependency, or a body could depend on
/// itself through a function it never calls.
#[test]
fn a_refused_candidate_reads_nothing() {
    let read = read_by(|ctx, [a, b, c]| {
        ctx.record_implicit_return(a);
        assert!(!ctx.reads_if(|| {
            ctx.record_implicit_return(b);
            false
        }));
        assert!(ctx.reads_if(|| {
            ctx.record_implicit_return(c);
            true
        }));
    });
    assert_eq!(read, ['a', 'c']);
}

#[test]
fn a_probe_reads_only_what_it_chooses() {
    let read = read_by(|ctx, [a, b, c]| {
        ctx.record_implicit_return(a);
        let none: Option<u8> = ctx.chosen(|| {
            ctx.record_implicit_return(b);
            None
        });
        assert_eq!(none, None);
        let some = ctx.chosen(|| {
            ctx.record_implicit_return(c);
            Some(7)
        });
        assert_eq!(some, Some(7));
    });
    assert_eq!(read, ['a', 'c']);
}

/// An attempt that types the body keeps what it did to the context, and only
/// its reads depend on the outcome.
#[test]
fn an_attempt_reads_only_what_it_types() {
    let read = read_by(|ctx, [a, b, c]| {
        ctx.record_implicit_return(a);
        let none: Option<u8> = ctx.typed_if_chosen(|ctx| {
            ctx.record_implicit_return(b);
            ctx.lambda_depth += 1;
            None
        });
        assert_eq!((none, ctx.lambda_depth), (None, 1));
        let some = ctx.typed_if_chosen(|ctx| {
            ctx.record_implicit_return(c);
            Some(ctx.lambda_depth)
        });
        assert_eq!(some, Some(1));
    });
    assert_eq!(read, ['a', 'c']);
}

/// A candidate inside a refused one counts for nothing, and one inside an
/// accepted one counts by its own outcome.
#[test]
fn a_nested_candidate_counts_when_all_around_it_are_taken() {
    for (outer, inner, expected) in [
        (true, true, &['a', 'b', 'c'][..]),
        (true, false, &['a', 'b']),
        (false, true, &['a']),
        (false, false, &['a']),
    ] {
        let read = read_by(|ctx, [a, b, c]| {
            ctx.record_implicit_return(a);
            ctx.reads_if(|| {
                ctx.record_implicit_return(b);
                ctx.reads_if(|| {
                    ctx.record_implicit_return(c);
                    inner
                });
                outer
            });
        });
        assert_eq!(read, expected, "{outer} around {inner}");
    }
}

/// A refused candidate leaves a body that was read before it.
#[test]
fn a_refused_candidate_forgets_no_earlier_read() {
    let read = read_by(|ctx, [a, ..]| {
        ctx.record_implicit_return(a);
        ctx.reads_if(|| {
            ctx.record_implicit_return(a);
            false
        });
    });
    assert_eq!(read, ['a']);
}

fn int_of_every_body<'db>(db: &'db dyn Db, _: FunctionLoc<'db>) -> Option<Type<'db>> {
    Some(Type::new_primitive(db, PrimitiveType::Int))
}

fn no_type<'db>(_: &'db dyn Db, _: FunctionLoc<'db>) -> Option<Type<'db>> {
    None
}

fn nullable_to_a_reader<'db>(db: &'db dyn Db, _: SourceFile, _: Type<'db>) -> Type<'db> {
    Type::new_never(db, Nullability::Nullable)
}

/// A body uses an inferred type as it is. What a reader of another compilation
/// sees is for a candidate, which may not be chosen.
#[test]
fn only_a_type_the_body_uses_is_a_read() {
    return_types_with(int_of_every_body, nullable_to_a_reader);
    let (db, file) = kotlin(SOURCE);
    let ctx = context(&*db, file, 0);
    let [a, b, _] = bodies(&*db, file);
    let int = Type::new_primitive(&*db, PrimitiveType::Int);
    assert_eq!(ctx.implicit_return_type(a), Some(int));
    let viewed = ctx.viewed_implicit_return_type(file, b);
    assert_eq!(viewed, Some(Type::new_never(&*db, Nullability::Nullable)));
    assert_eq!(finished(ctx).implicit_returns_read(), [a]);
}

/// A body that gives no type was still asked for it: a later type of that body
/// changes this one.
#[test]
fn a_body_without_a_type_is_read_too() {
    return_types_with(no_type, nullable_to_a_reader);
    let (db, file) = kotlin(SOURCE);
    let ctx = context(&*db, file, 0);
    let [a, b, _] = bodies(&*db, file);
    assert_eq!(ctx.implicit_return_type(a), None);
    assert_eq!(ctx.viewed_implicit_return_type(file, b), None);
    assert_eq!(finished(ctx).implicit_returns_read(), [a]);
}

/// The result lists the bodies in one order, whatever order the walk read
/// them in.
#[test]
fn the_order_of_the_reads_leaves_no_trace() {
    let (db, file) = kotlin(SOURCE);
    let listed = |order: [usize; 3]| {
        let ctx = context(&*db, file, 0);
        let bodies = bodies(&*db, file);
        for body in order {
            ctx.record_implicit_return(bodies[body]);
        }
        finished(ctx).implicit_returns_read().to_vec()
    };
    let expected = listed([0, 1, 2]);
    assert_eq!(expected.len(), 3);
    for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        assert_eq!(listed(order), expected, "{order:?}");
    }
}
