// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds a constraint on `T?` puts on `T`, and on the variable across
//! from it.

use super::{CLASSES, SOURCE, above, below, bounds, constraint, same};
use crate::capture::{Call, Types, declared, kotlin};
use vlie_inference_constraints::bounds::{Bound, BoundKind};
use vlie_inference_constraints::{InferenceSession, Rel};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_salsa::TestDb;
use vlie_type_model::{InferVarId, Nullability, Type, TypeKind};

/// Every relation that isn't equality bounds a variable as subtyping does.
const SUBTYPING: [Rel; 3] = [Rel::Subtype, Rel::SubtypeUnchecked, Rel::Compatible];

#[test]
fn a_type_below_a_nullable_variable_bounds_it_by_its_non_null_part() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let nullable = types.nullable(call.ty(var));
    let dog = types.class("Dog");
    let u = types.parameter("Holder", 0);
    let v = types.parameter("Holder", 1);
    let cases = [
        (dog, dog),
        (types.nullable(dog), dog),
        (types.platform(dog), dog),
        (Type::null_type(types.db), types.nothing()),
        // `U` holds null, `V : Any` doesn't.
        (u, types.definitely_non_null(u)),
        (types.nullable(u), types.definitely_non_null(u)),
        (v, v),
        (types.nullable(v), v),
        (types.flexible(dog, types.nullable(dog)), dog),
    ];
    for (ty, expected) in cases {
        for rel in SUBTYPING {
            assert_eq!(
                bounds(&call, types, ty, rel, nullable),
                Some(vec![(var, above(expected))]),
                "{ty:?} {rel:?} T?"
            );
        }
    }
}

#[test]
fn a_nullable_variable_is_only_below_a_type_that_takes_null() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let nullable = types.nullable(call.ty(var));
    let dog = types.class("Dog");
    let box_id = types.id("Box");
    let u = types.parameter("Holder", 0);
    let v = types.parameter("Holder", 1);
    let any = types.builtin("Any");
    let cases = [
        (types.nullable(dog), true),
        (types.platform(dog), true),
        (Type::null_type(types.db), true),
        (types.nullable(u), true),
        (types.nullable(v), true),
        (types.flexible(dog, types.nullable(dog)), true),
        (dog, false),
        (any, false),
        (types.both(types.nullable(dog), any), false),
        // `U` and the capture of `out Dog?` can hold null, and can also be a
        // type that doesn't.
        (u, false),
        (v, false),
        (types.capture(box_id, 0, dog, None), false),
        (types.capture(box_id, 0, types.nullable(dog), None), false),
    ];
    for (ty, takes_null) in cases {
        for rel in SUBTYPING {
            assert_eq!(
                bounds(&call, types, nullable, rel, ty),
                takes_null.then(|| vec![(var, below(ty))]),
                "T? {rel:?} {ty:?}"
            );
        }
    }
}

/// The capture of `in S` is above every type below `S`, so `S` is what bounds
/// the variable.
#[test]
fn a_nullable_variable_below_a_capture_is_below_its_lower_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (var, other) = (call.var(), call.var());
    let (t, s) = (call.ty(var), call.ty(other));
    let nullable = types.nullable(t);
    let dog = types.class("Dog");
    let box_id = types.id("Box");
    let any = types.any_nullable();
    let captured = |lower| types.capture(box_id, 0, any, Some(lower));
    let nullable_dog = Some(vec![(var, below(types.nullable(dog)))]);
    let cases = [
        (captured(types.nullable(dog)), nullable_dog.clone()),
        (captured(dog), None),
        // `null` of `CAP?` is beside what the capture takes.
        (types.nullable(captured(dog)), nullable_dog.clone()),
        (
            captured(captured(types.nullable(dog))),
            nullable_dog.clone(),
        ),
        (types.nullable(captured(captured(dog))), nullable_dog),
        (captured(types.nullable(s)), Some(vec![(var, below(s))])),
        (types.nullable(captured(s)), Some(vec![(var, below(s))])),
        (
            captured(s),
            Some(vec![
                (other, above(nullable)),
                (other, above(Type::null_type(types.db))),
            ]),
        ),
    ];
    for (ty, expected) in cases {
        assert_eq!(
            bounds(&call, types, nullable, Rel::Subtype, ty),
            expected,
            "T? <: {ty:?}"
        );
    }
    // Equality asks for the capture itself, which then has to take null.
    let takes_null = captured(types.nullable(dog));
    let non_null = types.definitely_non_null(takes_null);
    assert_eq!(
        bounds(&call, types, nullable, Rel::Equal, takes_null),
        Some(vec![(var, below(takes_null)), (var, above(non_null))])
    );
    assert_eq!(
        bounds(&call, types, nullable, Rel::Equal, captured(dog)),
        None
    );
}

#[test]
fn a_nullable_variable_equal_to_a_type_is_it_with_or_without_null() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let nullable = types.nullable(call.ty(var));
    let dog = types.class("Dog");
    let u = types.parameter("Holder", 0);
    let cases = [
        (types.nullable(dog), Some(dog)),
        (types.platform(dog), Some(dog)),
        (types.nullable(u), Some(types.definitely_non_null(u))),
        (dog, None),
        (u, None),
        (types.parameter("Holder", 1), None),
    ];
    for (ty, non_null) in cases {
        let expected = non_null.map(|lower| vec![(var, below(ty)), (var, above(lower))]);
        for (lhs, rhs) in [(nullable, ty), (ty, nullable)] {
            assert_eq!(
                bounds(&call, types, lhs, Rel::Equal, rhs),
                expected,
                "{lhs:?} = {rhs:?}"
            );
        }
    }
}

#[test]
fn two_variables_bound_each_other_as_they_are_written() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (var, other) = (call.var(), call.var());
    let (t, s) = (call.ty(var), call.ty(other));
    let (t_null, s_null) = (types.nullable(t), types.nullable(s));
    let null = Type::null_type(types.db);
    for rel in SUBTYPING {
        let cases = [
            // Both can be null, which says nothing of either.
            (t_null, s_null, vec![(var, below(s))]),
            // `null` is a value of `S` whatever `T` is.
            (
                t_null,
                s,
                vec![(other, above(t_null)), (other, above(null))],
            ),
            // `T` keeps the `?`: it may itself be nullable.
            (t, s_null, vec![(var, below(s_null))]),
        ];
        for (lhs, rhs, expected) in cases {
            assert_eq!(
                bounds(&call, types, lhs, rel, rhs),
                Some(expected),
                "{lhs:?} {rel:?} {rhs:?}"
            );
        }
    }
    assert_eq!(
        bounds(&call, types, t_null, Rel::Equal, s_null),
        Some(vec![(var, same(s))])
    );
    let equal = vec![
        (other, above(t_null)),
        (other, above(null)),
        (other, below(t_null)),
    ];
    for (lhs, rhs) in [(t_null, s), (s, t_null)] {
        assert_eq!(
            bounds(&call, types, lhs, Rel::Equal, rhs),
            Some(equal.clone()),
            "{lhs:?} = {rhs:?}"
        );
    }
}

/// In a system that doesn't tell `T?` from `T`, as Java's, both are `T`.
#[test]
fn a_system_without_nullable_occurrences_reads_a_nullable_variable_as_the_variable() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    call.session.nullable_occurrences = false;
    let dog = types.class("Dog");
    assert_eq!(
        bounds(
            &call,
            types,
            types.nullable(call.ty(var)),
            Rel::Subtype,
            dog
        ),
        Some(vec![(var, below(dog))])
    );
}

fn ground_bounds<'db>(
    session: &InferenceSession<'db>,
    types: Types<'db>,
    var: InferVarId,
) -> Vec<(BoundKind, Type<'db>)> {
    let var = session.var(var).expect("a variable of the session");
    var.bounds
        .all()
        .filter(|bound| session.is_ground(types.db, bound.ty))
        .map(|bound| (bound.kind, bound.ty))
        .collect()
}

/// An instantiation reaches the variable that a declared bound of the
/// instantiated one names, on the side the bound puts it: `S : T?` bounds
/// `T` from below by `S` besides null. An unknown one says nothing.
#[test]
fn an_instantiation_bounds_the_variable_that_a_declared_bound_names() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let cases = [
        (dog, vec![(BoundKind::Lower, dog)]),
        (types.nullable(dog), vec![(BoundKind::Lower, dog)]),
        (Type::new_error(types.db), vec![]),
    ];
    for (instantiation, expected) in cases {
        let mut call = Call::new(types);
        let (s, t) = (call.var(), call.var());
        call.bound(s, [declared(types.nullable(call.ty(t)))]);
        call.session.fix(types.db, &KotlinPolicy, s, instantiation);
        assert!(!call.session.inconsistent, "{instantiation:?}");
        assert_eq!(
            ground_bounds(&call.session, types, t),
            expected,
            "{instantiation:?}"
        );
    }
}

/// `String?` names a type as `typealias MaybeStr = String?` does.
#[test]
fn a_nullable_alias_takes_null_and_a_nullable_capture_is_not_below_a_non_null_type() {
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin("class Box<T>\ntypealias MaybeStr = String?");
    db.seal_workspace();
    let fixture = (db, id);
    let types = Types::of(&fixture);
    let imports = vlie_name_resolution::file_import_map(types.db, file);
    let maybe_str = vlie_type_hierarchy::type_resolve::resolve_type_ref_impl(
        types.db,
        &imports,
        &vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("MaybeStr")),
    );
    let string = types.builtin("String");
    assert_eq!(maybe_str, types.nullable(string));
    let mut call = Call::new(types);
    let var = call.var();
    let nullable = types.nullable(call.ty(var));
    assert_eq!(
        bounds(&call, types, nullable, Rel::Subtype, maybe_str),
        Some(vec![(var, below(maybe_str))])
    );
    let capture = types.capture(types.id("Box"), 0, string, None);
    for (lhs, holds) in [(capture, true), (types.nullable(capture), false)] {
        assert_eq!(
            bounds(&call, types, lhs, Rel::Subtype, string),
            holds.then(Vec::new),
            "{lhs:?} <: String"
        );
    }
}

/// `Box<CAP(out S)> <: Box<out T?>` with `T : Any` narrows the capture to its
/// non-null part, where `Box<out T>` takes it as it is.
#[test]
fn a_captured_projection_that_holds_null_meets_a_nullable_variable_as_non_null() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let string = types.builtin("String");
    let any = types.builtin("Any");
    let u = types.parameter("Holder", 0);
    let v = types.parameter("Holder", 1);
    let solve = |upper, in_nullable: bool| {
        let mut call = Call::new(types);
        let var = call.var();
        call.bound(var, [declared(any)]);
        let t = call.ty(var);
        let target = if in_nullable { types.nullable(t) } else { t };
        let capture = types.capture(types.id("Box"), 0, upper, None);
        let c = constraint(
            types.bare("Box", capture),
            Rel::Subtype,
            types.out("Box", target),
        );
        call.session.add_constraint(types.db, &KotlinPolicy, c);
        let solved = call.solve(var);
        (!call.session.inconsistent).then_some(solved).flatten()
    };
    let cases = [
        (types.nullable(string), string),
        (types.nullable(any), any),
        (types.nullable(u), types.definitely_non_null(u)),
        (types.nullable(v), v),
    ];
    for (upper, expected) in cases {
        assert_eq!(solve(upper, true), Some(expected), "{upper:?}");
    }
    assert_eq!(
        solve(types.nullable(string), false),
        None,
        "`T : Any` can't be a type that holds null"
    );
}

/// A lower bound keeps its source, which says where a contradiction is
/// reported.
#[test]
fn a_bound_of_a_nullable_variable_keeps_where_it_came_from() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (var, other) = (call.var(), call.var());
    let nullable = types.nullable(call.ty(var));
    let dog = types.class("Dog");
    let sides = [
        (nullable, types.nullable(dog)),
        (dog, nullable),
        (nullable, call.ty(other)),
        (call.ty(other), nullable),
        (nullable, types.nullable(call.ty(other))),
    ];
    for (lhs, rhs) in sides {
        for rel in [Rel::Subtype, Rel::Equal] {
            let found: Vec<(InferVarId, Bound<'_>)> =
                bounds(&call, types, lhs, rel, rhs).unwrap_or_default();
            assert!(
                found.iter().all(|(_, bound)| bound.source == SOURCE),
                "{lhs:?} {rel:?} {rhs:?}: {found:?}"
            );
        }
    }
    // An open variable of another system isn't known to take no null.
    let foreign = Type::new(
        types.db,
        TypeKind::InferVar {
            id: InferVarId::new(900),
            flavour: vlie_type_model::InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        bounds(&call, types, nullable, Rel::Subtype, foreign),
        Some(vec![(var, below(foreign))])
    );
}

#[test]
fn null_acceptance_walks_deep_and_shared_bounds() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let id = call.var();
    let nullable = types.nullable(call.ty(id));
    let any = types.any_nullable();
    let dog = types.class("Dog");
    let owner = types.id("Box");
    for (leaf, accepts) in [(types.nullable(dog), true), (dog, false)] {
        let deep = (0..20_000).fold(leaf, |lower, _| types.capture(owner, 0, any, Some(lower)));
        let shared = (0..32).fold(deep, |part, _| types.both(part, part));
        assert_eq!(
            bounds(&call, types, nullable, Rel::Subtype, shared),
            accepts.then(|| vec![(id, below(shared))])
        );
    }
}
