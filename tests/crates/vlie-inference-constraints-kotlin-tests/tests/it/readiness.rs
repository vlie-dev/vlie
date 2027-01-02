// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The order in which the variables of a call are fixed.

use crate::capture::{Call, Types, declared, equal, kotlin, lower, upper};
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{InferencePolicy, StepSet};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{CaptureSite, InferVarId, IntegerConstant, Type, TypeArg, TypeKind};

const CLASSES: &str = "
    class Foo
    class Bar
    class Box<T>
    class Pair<A, B>
    interface Self<S : Self<S>>
    interface Second<A, S : Second<A, S>>
    interface Comp<T>
    class Holder<U : Self<U>>
";

/// The next variable of `call`, which is tried with its equality bounds first.
fn next<'db>(call: &Call<'db>, types: Types<'db>) -> InferVarId {
    let (var, steps) = KotlinPolicy
        .next_to_fix(types.db, &call.session)
        .expect("an open variable");
    assert_eq!(steps, StepSet::Eq);
    var
}

/// Whether the second of two variables with these bounds goes first. The
/// first one does where nothing tells them apart.
fn second_goes_first<'db>(
    types: Types<'db>,
    reified: [bool; 2],
    bounds: [&[Bound<'db>]; 2],
) -> bool {
    let mut call = Call::new(types);
    let vars = [(); 2].map(|()| call.var());
    for ((var, bounds), reified) in vars.into_iter().zip(bounds).zip(reified) {
        if reified {
            call.session.mark_reified(var);
        }
        for bound in bounds {
            call.bound(var, [*bound]);
        }
    }
    next(&call, types) == vars[1]
}

fn constant(types: Types<'_>) -> Type<'_> {
    types.non_null(TypeKind::IntegerLiteral(IntegerConstant {
        value: Some(1),
        unsigned: false,
    }))
}

fn incorporated<'db>(bound: Bound<'db>) -> Bound<'db> {
    Bound {
        source: BoundSource::IncorporatedFromDeclaredBound,
        ..bound
    }
}

#[test]
fn a_call_without_an_open_variable_has_no_next_one() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    assert!(KotlinPolicy.next_to_fix(types.db, &call.session).is_none());
    let var = call.var();
    assert_eq!(next(&call, types), var);
    call.session
        .fix(types.db, &KotlinPolicy, var, types.class("Foo"));
    assert!(KotlinPolicy.next_to_fix(types.db, &call.session).is_none());
}

/// K2's qualities from the third to the last. In each pair the second
/// variable has the quality, the first one doesn't and is the better one by
/// the next quality down where it can be, so only the order of the qualities
/// puts the second one first. With the roles changed the first one goes.
#[test]
fn each_quality_goes_before_the_ones_below_it() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (foo, bar) = (types.class("Foo"), types.class("Bar"));
    let foo_platform = types.platform(foo);
    let flexible = types.flexible(foo, types.nullable(foo));
    let null = Type::null_type(types.db);
    let any = types.any_nullable();
    let one = constant(types);
    let plain = [false, false];
    let first_reified = [true, false];
    type Case<'a, 'db> = (&'a str, [bool; 2], [&'a [Bound<'db>]; 2]);
    let cases: [Case<'_, '_>; 15] = [
        (
            "a constraint besides `null`",
            first_reified,
            [&[lower(null)], &[incorporated(upper(bar))]],
        ),
        (
            "a constraint that no declared bound implies",
            first_reified,
            [&[incorporated(equal(foo))], &[upper(bar)]],
        ),
        (
            "`null` beside an implied constraint is none",
            first_reified,
            [&[incorporated(equal(null)), lower(null)], &[upper(bar)]],
        ),
        (
            "`Any?` from above is none",
            first_reified,
            [&[upper(any)], &[upper(bar)]],
        ),
        (
            "reified",
            [false, true],
            [&[lower(foo_platform)], &[upper(bar)]],
        ),
        (
            "a platform type from below",
            plain,
            [&[equal(foo)], &[lower(foo_platform), lower(null)]],
        ),
        (
            "a flexible type from below",
            plain,
            [&[equal(foo)], &[lower(flexible), lower(null)]],
        ),
        (
            "a platform type from above is none from below",
            plain,
            [&[upper(foo_platform)], &[equal(bar)]],
        ),
        (
            "a type without an untyped constant",
            plain,
            [&[equal(one)], &[upper(bar)]],
        ),
        (
            "a constant deep in a type counts",
            plain,
            [&[equal(types.bare("Box", one))], &[upper(bar)]],
        ),
        (
            "no `null` from below",
            plain,
            [&[equal(types.nullable(foo)), lower(null)], &[upper(bar)]],
        ),
        (
            "an equality",
            plain,
            [&[lower(foo)], &[equal(types.nothing())]],
        ),
        (
            "an equality with a class",
            plain,
            [&[equal(types.nothing())], &[equal(bar)]],
        ),
        ("a type from below", plain, [&[upper(foo)], &[lower(bar)]]),
        (
            "one constraint without a constant is enough",
            plain,
            [&[upper(foo), upper(any)], &[lower(one), lower(bar)]],
        ),
    ];
    for (name, reified, [worse, better]) in cases {
        assert!(
            second_goes_first(types, reified, [worse, better]),
            "{name}: {worse:?} before {better:?}"
        );
        let [first, second] = reified;
        assert!(
            !second_goes_first(types, [second, first], [better, worse]),
            "{name}, in the other order"
        );
    }
}

#[test]
fn the_variable_declared_first_goes_first_between_equals() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (foo, bar) = (types.class("Foo"), types.class("Bar"));
    let cases: [[&[Bound<'_>]; 2]; 5] = [
        [&[], &[]],
        [&[lower(foo)], &[lower(bar)]],
        [&[declared(foo)], &[declared(bar)]],
        // A declared bound is a last resort, no advantage beside arguments.
        [&[lower(foo)], &[declared(bar), lower(bar)]],
        [&[declared(foo), lower(foo)], &[lower(bar)]],
    ];
    for bounds in cases {
        assert!(!second_goes_first(types, [false; 2], bounds), "{bounds:?}");
    }
}

/// A variable that only its declaration bounds goes before one that nothing
/// does, and after one that the call says something of.
#[test]
fn a_declared_bound_goes_between_an_argument_and_nothing() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (foo, bar) = (types.class("Foo"), types.class("Bar"));
    let null = Type::null_type(types.db);
    assert!(second_goes_first(
        types,
        [false; 2],
        [&[], &[declared(bar)]]
    ));
    let cases: [[&[Bound<'_>]; 2]; 2] = [
        [&[declared(foo)], &[upper(bar)]],
        // `null` is the least that an argument can say.
        [&[declared(foo)], &[lower(null)]],
    ];
    for [worse, better] in cases {
        assert!(
            second_goes_first(types, [true, false], [worse, better]),
            "{worse:?} before {better:?}"
        );
        assert!(
            !second_goes_first(types, [false, true], [better, worse]),
            "{better:?} after {worse:?}"
        );
    }
}

/// Whether `T` goes before an earlier variable with a proper declared bound
/// when `T` itself has only the declared bound that `bound` makes of it.
fn self_type<'db>(types: Types<'db>, bound: impl Fn(Type<'db>, Type<'db>) -> Type<'db>) -> bool {
    let mut call = Call::new(types);
    let [first, var] = [(); 2].map(|()| call.var());
    call.bound(first, [declared(types.class("Foo"))]);
    let bound = bound(call.ty(var), call.ty(first));
    call.bound(var, [declared(bound)]);
    next(&call, types) == var
}

/// `T : Self<T>` is enough to fix `T` by, as `Self` promises a type of its
/// own. `T : Comp<T>` isn't.
#[test]
fn a_self_typed_bound_is_a_proper_constraint() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let foo = types.class("Foo");
    let second = |first, last| {
        let args = [first, last].map(TypeArg::Invariant);
        types.applied(types.id("Second"), args)
    };
    let owner = types.id("Self");
    let itself = Type::capture_self_placeholder(types.db, owner, 0);
    let capture = types.non_null(TypeKind::Captured {
        owner,
        index: 0,
        upper: types.bare("Self", itself),
        lower: None,
        site: CaptureSite::Receiver,
        siblings: Box::default(),
    });
    assert!(self_type(types, |t, _| types.bare("Self", t)), "Self<T>");
    assert!(self_type(types, |_, _| types.star("Self")), "Self<*>");
    assert!(self_type(types, |t, _| second(foo, t)), "Second<Foo, T>");
    assert!(self_type(types, |_, _| capture), "a receiver's own type");
    assert!(
        self_type(types, |_, _| types.both(foo, types.star("Self"))),
        "Foo & Self<*>"
    );
    assert!(
        self_type(types, |_, _| types.parameter("Holder", 0)),
        "a type parameter with such a bound"
    );
    assert!(!self_type(types, |t, _| types.bare("Comp", t)), "Comp<T>");
    assert!(
        !self_type(types, |_, _| types.bare("Comp", types.star("Self"))),
        "Comp<Self<*>>"
    );
    assert!(
        !self_type(types, |_, first| types.bare("Self", first)),
        "`Self` of another open variable"
    );
    assert!(
        !self_type(types, |_, _| types.parameter("Box", 0)),
        "a type parameter without a bound"
    );

    // What an argument says goes first, `null` even before a reified one.
    let mut call = Call::new(types);
    let [bounded, informed] = [(); 2].map(|()| call.var());
    call.session.mark_reified(bounded);
    call.bound(bounded, [declared(types.bare("Self", call.ty(bounded)))]);
    call.bound(informed, [lower(Type::null_type(types.db))]);
    assert_eq!(next(&call, types), informed);
}

/// Whether `T` waits for another variable, given what its one open bound
/// makes of the two: it has the better bounds otherwise.
fn waits<'db>(types: Types<'db>, open: impl Fn(Type<'db>, Type<'db>) -> Type<'db>) -> bool {
    let mut call = Call::new(types);
    let [var, other, fixed] = [(); 3].map(|()| call.var());
    let bound = declared(open(call.ty(var), call.ty(other)));
    call.session
        .fix(types.db, &KotlinPolicy, fixed, types.class("Bar"));
    call.bound(var, [bound, equal(types.class("Foo"))]);
    call.session.inconsistent = false;
    call.bound(other, [lower(Type::null_type(types.db))]);
    next(&call, types) == other
}

/// A type with arguments that name another open variable can become a better
/// type once that one is fixed. K2 looks for such variables among the type
/// arguments alone, which `S`, `S & Any` and a captured type don't have.
#[test]
fn a_variable_waits_for_those_its_bounds_have_as_arguments() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let foo = types.class("Foo");
    let boxed = |ty| types.bare("Box", ty);
    type Shape<'a, 'db> = &'a dyn Fn(Type<'db>, Type<'db>) -> Type<'db>;
    let waiting: [(Shape<'_, '_>, &str); 8] = [
        (&|_, s| boxed(s), "Box<S>"),
        (&|_, s| boxed(boxed(s)), "Box<Box<S>>"),
        (&|_, s| types.nullable(boxed(s)), "Box<S>?"),
        (&|_, s| boxed(types.nullable(s)), "Box<S?>"),
        (&|_, s| types.array(s), "S[]"),
        (&|_, s| types.function(s, foo), "(S) -> Foo"),
        (&|_, s| types.function(foo, s), "(Foo) -> S"),
        (
            &|_, s| types.flexible(boxed(s), types.nullable(boxed(s))),
            "(Box<S>..Box<S>?)",
        ),
    ];
    for (shape, name) in waiting {
        assert!(waits(types, shape), "{name}");
    }
    let ready: [(Shape<'_, '_>, &str); 6] = [
        (&|_, s| s, "S"),
        (&|_, s| types.nullable(s), "S?"),
        (&|_, s| types.definitely_non_null(s), "S & Any"),
        (&|_, s| types.both(boxed(s), foo), "Box<S> & Foo"),
        (
            &|_, s| types.capture(types.id("Box"), 0, boxed(s), None),
            "a capture of `out Box<S>`",
        ),
        (&|t, _| boxed(t), "Box<T>"),
    ];
    for (shape, name) in ready {
        assert!(!waits(types, shape), "{name}");
    }
}

/// A bound that names a variable which has its type already waits for
/// nothing.
#[test]
fn a_variable_does_not_wait_for_a_fixed_one() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let [var, other, fixed] = [(); 3].map(|()| call.var());
    call.bound(var, [lower(types.bare("Box", call.ty(fixed)))]);
    call.bound(other, [lower(Type::null_type(types.db))]);
    assert_eq!(next(&call, types), other, "`Box<S>` with `S` open");
    call.session
        .fix(types.db, &KotlinPolicy, fixed, types.class("Bar"));
    assert_eq!(next(&call, types), var, "`Box<Bar>`");
}

/// Each level of the type names the one below it twice, and is looked at
/// once.
#[test]
fn a_constant_is_looked_for_once_in_a_shared_part() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let pair = types.id("Pair");
    for (leaf, second) in [(types.class("Foo"), false), (constant(types), true)] {
        let mut shared = leaf;
        for _ in 0..28 {
            shared = types.applied(pair, [shared; 2].map(TypeArg::Invariant));
        }
        assert_eq!(
            second_goes_first(
                types,
                [false; 2],
                [&[lower(shared)], &[upper(types.class("Bar"))]]
            ),
            second,
            "{leaf:?}"
        );
    }
}
