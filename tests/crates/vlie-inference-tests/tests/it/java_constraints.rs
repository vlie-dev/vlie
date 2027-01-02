// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java constraint policy tests.

use vlie_inference_constraints::constraints::raw;
use vlie_inference_constraints::{
    Bound, BoundSource, Constraint, InferencePolicy, InferenceSession, Reduced, Rel, Resolution,
    StepSet,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, Type, TypeArg, TypeKind};
use vlie_type_relations::override_return::raw_unchecked_conversion;

fn tid<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &[name]))
}

#[test]
fn a_constraint_with_a_variable_on_the_left_becomes_an_upper_bound() {
    // `α <: Foo` is an upper bound on α; the orientation is what makes
    // §18.4's LOWER/UPPER steps pick the right side, and reversing it
    // would make every declared bound behave as a lower bound.
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let foo = raw(db, tid(db, "Foo"));
    let mut out = Reduced::default();
    assert!(JavaPolicy.reduce(
        db,
        &sess,
        Constraint {
            lhs: sess.var_type(db, a),
            rhs: foo,
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert_eq!(out.bounds.len(), 1);
    assert_eq!(out.bounds[0].0, a);
    assert_eq!(
        out.bounds[0].1.kind,
        vlie_inference_constraints::BoundKind::Upper
    );
    assert_eq!(out.bounds[0].1.ty, foo);
}

#[test]
fn a_constraint_with_a_variable_on_the_right_becomes_a_lower_bound() {
    // `Foo <: α` is a *lower* bound. Together with the test above this
    // pins both directions of §18.2's variable case.
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let foo = raw(db, tid(db, "Foo"));
    let mut out = Reduced::default();
    assert!(JavaPolicy.reduce(
        db,
        &sess,
        Constraint {
            lhs: foo,
            rhs: sess.var_type(db, a),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert_eq!(
        out.bounds[0].1.kind,
        vlie_inference_constraints::BoundKind::Lower
    );
}

#[test]
fn matching_parameterizations_reduce_their_arguments_invariantly() {
    // §18.2.3: `Box<α>` vs `Box<Foo>` gives `α = Foo`, not `α <: Foo`.
    // Reducing type arguments by subtyping instead would accept
    // `Box<Dog>` where `Box<Animal>` is required.
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let foo = raw(db, tid(db, "Foo"));
    let boxid = tid(db, "Box");
    fn boxed<'db>(db: &'db dyn Db, boxid: TypeId<'db>, arg: Type<'db>) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base: boxid,
                args: Box::new([TypeArg::Invariant(arg)]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        )
    }
    let var_ty = sess.var_type(db, a);
    let mut out = Reduced::default();
    assert!(JavaPolicy.reduce(
        db,
        &sess,
        Constraint {
            lhs: boxed(db, boxid, var_ty),
            rhs: boxed(db, boxid, foo),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert_eq!(out.bounds.len(), 1);
    assert_eq!(
        out.bounds[0].1.kind,
        vlie_inference_constraints::BoundKind::Equal
    );
}

#[test]
fn an_error_operand_contributes_no_bound() {
    // `Error` means "missing fact". Recording a bound from it would let an
    // unresolved expression pin a type parameter, which is exactly how the
    // structural matcher produced confident wrong answers.
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let mut out = Reduced::default();
    assert!(JavaPolicy.reduce(
        db,
        &sess,
        Constraint {
            lhs: sess.var_type(db, a),
            rhs: Type::new_error(db),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert!(out.bounds.is_empty());
}

#[test]
fn an_equality_bound_wins_over_a_lower_bound() {
    // §18.4 order: EQ before LOWER before UPPER. A variable with both an
    // equality and a lower bound must take the equality.
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let foo = raw(db, tid(db, "Foo"));
    let bar = raw(db, tid(db, "Bar"));
    sess.push_bound(a, Bound::lower(bar, BoundSource::Argument(0)));
    sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(1)));
    sess.incorporate(db, &JavaPolicy);
    match JavaPolicy.resolve(db, &sess, sess.var(a).unwrap(), StepSet::All) {
        Resolution::Solved(t) => assert_eq!(t, foo.with_nullability_stripped(db)),
        other => panic!("expected the equality bound to win, got {other:?}"),
    }
}

#[test]
fn a_variable_with_no_bounds_reports_no_bound_not_a_default() {
    // The whole point of invariant 1: an uninformed variable must not
    // silently become `Object`. The engine reports `NoBound` and lets the
    // caller decide, rather than fabricating a type.
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    assert!(matches!(
        JavaPolicy.resolve(db, &sess, sess.var(a).unwrap(), StepSet::All),
        Resolution::NoBound
    ));
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    nullability: vlie_type_model::Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer: None,
        },
        nullability,
    )
}

#[test]
fn a_subclass_argument_reduces_against_its_parameterization_of_the_parameter_class() {
    // §18.2.3: `Crate<Foo> <: Box<α>` projects `Crate<Foo>` onto its own
    // supertype `Box<Foo>`, then gives `α = Foo`. Without the projection
    // the two bases never matched, and the commonest constraint a generic
    // call produces — a subclass argument for a generic parameter class —
    // yielded no bound at all.
    let (mut db, _) =
        TestDb::single_java("class Foo {} class Box<T> {} class Crate<U> extends Box<U> {}");
    db.seal_workspace();
    let db = db.db();
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let nn = vlie_type_model::Nullability::NotNull;
    let foo = applied(db, id("Foo"), vec![], nn);
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let var_ty = sess.var_type(db, a);
    let mut out = Reduced::default();
    assert!(JavaPolicy.reduce(
        db,
        &sess,
        Constraint {
            lhs: applied(db, id("Crate"), vec![TypeArg::Invariant(foo)], nn),
            rhs: applied(db, id("Box"), vec![TypeArg::Invariant(var_ty)], nn),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert_eq!(
        out.bounds.len(),
        1,
        "expected exactly `α = Foo`, got {out:?}"
    );
    assert_eq!(out.bounds[0].0, a);
    assert_eq!(
        out.bounds[0].1.kind,
        vlie_inference_constraints::BoundKind::Equal
    );
    assert_eq!(out.bounds[0].1.ty, foo);
}

/// The bounds `α <: β`, `β <: γ`, `γ = Foo`, `Box<γ> <: δ` and
/// `Foo <: α`, pushed in `order` and incorporated by the Java policy.
fn incorporated<'db>(
    db: &'db dyn Db,
    foo: Type<'db>,
    boxid: TypeId<'db>,
    order: &[usize],
) -> (InferenceSession<'db>, Vec<vlie_type_model::InferVarId>) {
    let nn = vlie_type_model::Nullability::NotNull;
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let vars: Vec<vlie_type_model::InferVarId> = (0..4)
        .map(|_| sess.new_var(InferVarFlavour::Invocation))
        .collect();
    let (a, b, g, d) = (vars[0], vars[1], vars[2], vars[3]);
    let (tb, tg) = (sess.var_type(db, b), sess.var_type(db, g));
    let source = BoundSource::Argument(0);
    let initial = [
        (a, Bound::upper(tb, source)),
        (b, Bound::upper(tg, source)),
        (g, Bound::equal(foo, source)),
        (
            d,
            Bound::lower(applied(db, boxid, vec![TypeArg::Invariant(tg)], nn), source),
        ),
        (a, Bound::lower(foo, source)),
    ];
    for &i in order {
        sess.push_bound(initial[i].0, initial[i].1);
    }
    sess.incorporate(db, &JavaPolicy);
    (sess, vars)
}

#[test]
fn incorporation_gives_one_bound_set_whatever_order_the_bounds_arrive_in() {
    // JLS 18.3: incorporation runs to a fixpoint, so the bound set it
    // leaves can't depend on the order its bounds arrived in. Kept on one
    // variable only, `α <: β` gave `β` no lower bound, and the
    // transitive `α <: γ` appeared only when `β` happened to carry `γ`
    // first; substituted only at fixing, `γ = Foo` never reached
    // `Box<γ> <: δ` before resolution.
    let (mut db, _) = TestDb::single_java("class Foo {} class Box<T> {}");
    db.seal_workspace();
    let db = db.db();
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let nn = vlie_type_model::Nullability::NotNull;
    let foo = applied(db, id("Foo"), vec![], nn);
    let boxid = id("Box");
    let bound_sets = |order: &[usize]| {
        let (sess, vars) = incorporated(db, foo, boxid, order);
        assert!(
            !sess.inconsistent && !sess.unsettled,
            "the bounds are consistent in order {order:?}"
        );
        let sets: Vec<rustc_hash::FxHashSet<(vlie_inference_constraints::BoundKind, Type<'_>)>> =
            vars.iter()
                .map(|v| {
                    sess.var(*v)
                        .expect("declared above")
                        .bounds
                        .all()
                        .map(|b| (b.kind, b.ty))
                        .collect()
                })
                .collect();
        (sets, vars)
    };
    let (forward, vars) = bound_sets(&[0, 1, 2, 3, 4]);
    for order in [[4, 3, 2, 1, 0], [2, 4, 0, 3, 1], [3, 0, 4, 2, 1]] {
        let (other, _) = bound_sets(&order);
        assert_eq!(forward, other, "order {order:?} gives another bound set");
    }
    let ta = Type::new(
        db,
        TypeKind::InferVar {
            id: vars[0],
            flavour: InferVarFlavour::Invocation,
        },
        nn,
    );
    use vlie_inference_constraints::BoundKind::{Lower, Upper};
    assert!(
        forward[0].contains(&(Upper, foo)),
        "`α <: β <: γ = Foo` gives `α <: Foo`: {:?}",
        forward[0]
    );
    assert!(
        forward[1].contains(&(Lower, ta)),
        "`α <: β` is kept on `β` as `β :> α`: {:?}",
        forward[1]
    );
    let box_foo = applied(db, boxid, vec![TypeArg::Invariant(foo)], nn);
    assert!(
        forward[3].contains(&(Lower, box_foo)),
        "`γ = Foo` is substituted into `Box<γ> <: δ`: {:?}",
        forward[3]
    );
}

#[test]
fn a_covariant_wildcard_parameter_gives_a_lower_bound_not_an_equality() {
    // §18.2.3: `Box<Foo>` for `Box<? extends α>` gives `Foo <: α`.
    // Treating the wildcard as invariant pins `α = Foo`, which then
    // contradicts any wider type another argument or the target demands.
    let db = TestDb::new();
    let db = db.db();
    let nn = vlie_type_model::Nullability::NotNull;
    let foo = raw(db, tid(db, "Foo"));
    let boxid = tid(db, "Box");
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let var_ty = sess.var_type(db, a);
    let mut out = Reduced::default();
    assert!(JavaPolicy.reduce(
        db,
        &sess,
        Constraint {
            lhs: applied(db, boxid, vec![TypeArg::Invariant(foo)], nn),
            rhs: applied(db, boxid, vec![TypeArg::Covariant(var_ty)], nn),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert_eq!(
        out.bounds.len(),
        1,
        "expected exactly `Foo <: α`, got {out:?}"
    );
    assert_eq!(out.bounds[0].0, a);
    assert_eq!(
        out.bounds[0].1.kind,
        vlie_inference_constraints::BoundKind::Lower
    );
    assert_eq!(out.bounds[0].1.ty, foo);
}

#[test]
fn ground_equality_ignores_a_nullability_only_difference() {
    // `Foo` and `Foo!` are the same Java type; only Kotlin gives
    // nullability meaning in an equality. Ground pairs are decided by the
    // subtype checker, whose nullability rule rejects `Foo! <: Foo`, so
    // without removing both sides' nullness first this equality would be
    // unsatisfiable — and one unsatisfiable constraint marks the whole
    // system inconsistent.
    let db = TestDb::new();
    let db = db.db();
    let sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let foo = raw(db, tid(db, "Foo"));
    let foo_platform = Type::new(
        db,
        foo.kind(db).clone(),
        vlie_type_model::Nullability::Unknown,
    );
    let mut out = Reduced::default();
    assert!(
        JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: foo,
                rhs: foo_platform,
                rel: Rel::Equal,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ),
        "`Foo = Foo!` must hold"
    );
    assert!(out.bounds.is_empty());
}

#[test]
fn ground_checks_ignore_nullness_below_the_top_level() {
    // REQ-5850: a `Foo!` array element against a not-null one, and a
    // `@Nullable Foo` type argument against a not-null one, are the same
    // Java types; the top-level-only normalization this replaced failed
    // both (RES-1076, Part 7 N1).
    let db = TestDb::new();
    let db = db.db();
    let sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let foo = raw(db, tid(db, "Foo"));
    let with = |n| Type::new(db, foo.kind(db).clone(), n);
    let array = |n| {
        Type::new(
            db,
            TypeKind::Array(with(n)),
            vlie_type_model::Nullability::NotNull,
        )
    };
    let boxed = |n| {
        applied(
            db,
            tid(db, "Box"),
            vec![TypeArg::Invariant(with(n))],
            vlie_type_model::Nullability::NotNull,
        )
    };
    for (lhs, rhs, rel) in [
        (
            array(vlie_type_model::Nullability::Unknown),
            array(vlie_type_model::Nullability::NotNull),
            Rel::Subtype,
        ),
        (
            boxed(vlie_type_model::Nullability::NotNull),
            boxed(vlie_type_model::Nullability::Nullable),
            Rel::Equal,
        ),
    ] {
        let mut out = Reduced::default();
        assert!(
            JavaPolicy.reduce(
                db,
                &sess,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source: BoundSource::Argument(0),
                },
                &mut out,
            ),
            "{lhs:?} {rel:?} {rhs:?} must hold"
        );
        assert!(out.bounds.is_empty());
    }
}

#[test]
fn a_primitive_argument_is_boxed_before_it_bounds_a_variable() {
    // §18.2.2: `‹int → α›` reduces to `‹Integer <: α›`. Treating
    // compatibility as plain subtyping records `int` as a lower bound, and
    // §18.4's LOWER step then fails on a primitive lub — so a generic call
    // passing a primitive (`f(1)` against `<T> f(T)`) came out unresolved.
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let var_ty = sess.var_type(db, a);
    let mut out = Reduced::default();
    assert!(JavaPolicy.reduce(
        db,
        &sess,
        Constraint {
            lhs: Type::new_primitive(db, vlie_type_model::PrimitiveType::Int),
            rhs: var_ty,
            rel: Rel::Compatible,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert_eq!(
        out.bounds.len(),
        1,
        "expected exactly `Integer <: α`, got {out:?}"
    );
    assert_eq!(out.bounds[0].0, a);
    assert_eq!(
        out.bounds[0].1.kind,
        vlie_inference_constraints::BoundKind::Lower
    );
    let TypeKind::Applied { base, .. } = out.bounds[0].1.ty.kind(db) else {
        panic!(
            "the lower bound must be the boxed class, got {:?}",
            out.bounds[0].1.ty
        );
    };
    assert_eq!(
        base.fqn(db).class_path.last().map(|s| s.as_str()),
        Some("Integer")
    );
}

#[test]
fn raw_type_unchecked_conversion_applies_to_compatibility_not_subtyping_or_equality() {
    // JLS 18.2.2 vs 18.2.3/18.2.4: a raw type (or a class whose supertype
    // is raw) converts to a parameterization `G<T1..Tn>` or array
    // `G<T1..Tn>[]k` by unchecked conversion under compatibility
    // (`Rel::Compatible`), yielding true with no bounds; subtyping
    // (`Rel::Subtype`, e.g. type-argument containment or §18.5.4
    // most-specific checks) and equality (`Rel::Equal`) must reject it.
    let (mut db, _) = TestDb::single_java(
        "class Box<E> {}
         class List<E> {}
         class ArrayList<E> extends List<E> {}
         class RawSub extends ArrayList {}",
    );
    db.seal_workspace();
    let db = db.db();
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let nn = vlie_type_model::Nullability::NotNull;
    let box_id = id("Box");
    let list_id = id("List");
    let raw_list = raw(db, list_id);
    let raw_array_list = raw(db, id("ArrayList"));
    let raw_sub = raw(db, id("RawSub"));
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let var_ty = sess.var_type(db, a);
    let list_of_a = applied(db, list_id, vec![TypeArg::Invariant(var_ty)], nn);
    let arr = |t| Type::new(db, TypeKind::Array(t), nn);

    for (label, lhs, rhs) in [
        ("List -> List<α>", raw_list, list_of_a),
        ("ArrayList -> List<α>", raw_array_list, list_of_a),
        ("RawSub -> List<α>", raw_sub, list_of_a),
        ("List[] -> List<α>[]", arr(raw_list), arr(list_of_a)),
        ("RawSub[] -> List<α>[]", arr(raw_sub), arr(list_of_a)),
    ] {
        let mut out = Reduced::default();
        assert!(
            JavaPolicy.reduce(
                db,
                &sess,
                Constraint {
                    lhs,
                    rhs,
                    rel: Rel::Compatible,
                    source: BoundSource::Argument(0),
                },
                &mut out,
            ),
            "compatibility {label} must hold by unchecked conversion"
        );
        assert!(
            out.bounds.is_empty(),
            "unchecked conversion {label} must emit no bounds, got {:?}",
            out.bounds
        );
    }

    for (label, lhs, rhs, rel) in [
        ("List <: List<α>", raw_list, list_of_a, Rel::Subtype),
        (
            "ArrayList <: List<α>",
            raw_array_list,
            list_of_a,
            Rel::Subtype,
        ),
        ("RawSub <: List<α>", raw_sub, list_of_a, Rel::Subtype),
        (
            "List[] <: List<α>[]",
            arr(raw_list),
            arr(list_of_a),
            Rel::Subtype,
        ),
        ("List = List<α>", raw_list, list_of_a, Rel::Equal),
        (
            "Box<List> -> Box<List<α>>",
            applied(db, box_id, vec![TypeArg::Invariant(raw_list)], nn),
            applied(db, box_id, vec![TypeArg::Invariant(list_of_a)], nn),
            Rel::Compatible,
        ),
        (
            "Box<List> -> Box<? extends List<α>>",
            applied(db, box_id, vec![TypeArg::Invariant(raw_list)], nn),
            applied(db, box_id, vec![TypeArg::Covariant(list_of_a)], nn),
            Rel::Compatible,
        ),
        (
            "Box<RawSub> -> Box<? extends List<α>>",
            applied(db, box_id, vec![TypeArg::Invariant(raw_sub)], nn),
            applied(db, box_id, vec![TypeArg::Covariant(list_of_a)], nn),
            Rel::Compatible,
        ),
        (
            "Box<List[]> -> Box<? extends List<α>[]>",
            applied(db, box_id, vec![TypeArg::Invariant(arr(raw_list))], nn),
            applied(db, box_id, vec![TypeArg::Covariant(arr(list_of_a))], nn),
            Rel::Compatible,
        ),
    ] {
        let mut out = Reduced::default();
        assert!(
            !JavaPolicy.reduce(
                db,
                &sess,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source: BoundSource::Argument(0),
                },
                &mut out,
            ),
            "{label} must reduce to false"
        );
    }
}

#[test]
fn unchecked_flag_distinguishes_reifiable_and_incorporation_raw_conversions() {
    let (mut db, _) = TestDb::single_java(
        "class Box<E> {}
         class List<E> {}
         class ArrayList<E> extends List<E> {}
         class RawSub extends ArrayList {}
         class Item {}",
    );
    db.seal_workspace();
    let db = db.db();
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let nn = vlie_type_model::Nullability::NotNull;
    let box_id = id("Box");
    let list_id = id("List");
    let array_list_id = id("ArrayList");
    let item = raw(db, id("Item"));
    let raw_list = raw(db, list_id);
    let raw_sub = raw(db, id("RawSub"));
    let list_star = applied(db, list_id, vec![TypeArg::Star], nn);
    let arr = |t| Type::new(db, TypeKind::Array(t), nn);

    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let var_a = sess.var_type(db, a);
    let list_of_a = applied(db, list_id, vec![TypeArg::Invariant(var_a)], nn);
    let list_of_item = applied(db, list_id, vec![TypeArg::Invariant(item)], nn);
    let array_list_of_item = applied(db, array_list_id, vec![TypeArg::Invariant(item)], nn);

    // Non-reifiable targets flag unchecked conversion under Compatible and SubtypeUnchecked.
    for (label, lhs, rhs, rel) in [
        ("List -> List<α>", raw_list, list_of_a, Rel::Compatible),
        ("RawSub -> List<α>", raw_sub, list_of_a, Rel::Compatible),
        (
            "List[] -> List<α>[]",
            arr(raw_list),
            arr(list_of_a),
            Rel::Compatible,
        ),
        (
            "List -> List<Item>",
            raw_list,
            list_of_item,
            Rel::Compatible,
        ),
        (
            "List <:u List<α>",
            raw_list,
            list_of_a,
            Rel::SubtypeUnchecked,
        ),
        (
            "List <:u List<Item>",
            raw_list,
            list_of_item,
            Rel::SubtypeUnchecked,
        ),
    ] {
        let mut out = Reduced::default();
        let mut unchecked = false;
        assert!(
            JavaPolicy.reduce_with(
                db,
                &sess,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source: BoundSource::Argument(0),
                },
                &mut out,
                &mut unchecked,
            ),
            "{label} must hold"
        );
        assert!(unchecked, "{label} must flag unchecked conversion");
    }

    // Reifiable targets (`List<?>`, `List<?>[]`) and parameterized sources must NOT flag unchecked.
    for (label, lhs, rhs, rel) in [
        ("List -> List<?>", raw_list, list_star, Rel::Compatible),
        (
            "List[] -> List<?>[]",
            arr(raw_list),
            arr(list_star),
            Rel::Compatible,
        ),
        (
            "ArrayList<Item> -> List<α>",
            array_list_of_item,
            list_of_a,
            Rel::Compatible,
        ),
        ("List<α> <: List", list_of_a, raw_list, Rel::Subtype),
    ] {
        let mut out = Reduced::default();
        let mut unchecked = false;
        assert!(
            JavaPolicy.reduce_with(
                db,
                &sess,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source: BoundSource::Argument(0),
                },
                &mut out,
                &mut unchecked,
            ),
            "{label} must hold"
        );
        assert!(!unchecked, "{label} must not flag unchecked conversion");
    }

    // Incorporation (`IS_SUBTYPE`) accepts `<T, W extends List<T>>` with `W = List`
    // and marks the session unchecked, while rejecting `W = Box<List>` against
    // `W extends Box<? extends List<T>>`.
    let mut inc_ok = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let t = inc_ok.new_var(InferVarFlavour::Invocation);
    let w = inc_ok.new_var(InferVarFlavour::Invocation);
    let list_of_t = applied(
        db,
        list_id,
        vec![TypeArg::Invariant(inc_ok.var_type(db, t))],
        nn,
    );
    inc_ok.push_bound(w, Bound::upper(list_of_t, BoundSource::DeclaredBound));
    inc_ok.push_bound(w, Bound::equal(raw_list, BoundSource::Argument(0)));
    inc_ok.incorporate(db, &JavaPolicy);
    assert!(!inc_ok.inconsistent);
    assert!(inc_ok.unchecked_conversion());

    let mut inc_fail = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let t2 = inc_fail.new_var(InferVarFlavour::Invocation);
    let w2 = inc_fail.new_var(InferVarFlavour::Invocation);
    let box_ext_list_t = applied(
        db,
        box_id,
        vec![TypeArg::Covariant(applied(
            db,
            list_id,
            vec![TypeArg::Invariant(inc_fail.var_type(db, t2))],
            nn,
        ))],
        nn,
    );
    let box_raw_list = applied(db, box_id, vec![TypeArg::Invariant(raw_list)], nn);
    inc_fail.push_bound(w2, Bound::upper(box_ext_list_t, BoundSource::DeclaredBound));
    inc_fail.push_bound(w2, Bound::equal(box_raw_list, BoundSource::Argument(0)));
    inc_fail.incorporate(db, &JavaPolicy);
    assert!(inc_fail.inconsistent);
}

#[test]
fn function_reduction_keeps_strict_subtyping_and_equality() {
    let (mut db, _) = TestDb::single_java(
        "class List<E> {}
         class Item {}",
    );
    db.seal_workspace();
    let db = db.db();
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let nn = vlie_type_model::Nullability::NotNull;
    let list_id = id("List");
    let raw_list = raw(db, list_id);
    let item = raw(db, id("Item"));
    let list_of_item = applied(db, list_id, vec![TypeArg::Invariant(item)], nn);
    let list_star = applied(db, list_id, vec![TypeArg::Star], nn);

    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let list_of_a = applied(
        db,
        list_id,
        vec![TypeArg::Invariant(sess.var_type(db, a))],
        nn,
    );
    let fn_ret = |ret| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret,
                suspend: false,
            },
            nn,
        )
    };

    // Ground and open function types returning raw `List`:
    // - Under `Rel::Compatible`: holds, sets `unchecked` for non-reifiable
    //   targets (`List<Item>`, `List<α>`), and keeps `unchecked == false`
    //   for reifiable `List<?>`.
    // - Under `Rel::Subtype` and `Rel::Equal`: strictly rejected, never
    //   setting `unchecked`.
    for (label, rhs_ret, expect_unchecked) in [
        ("ground () -> List<Item>", list_of_item, true),
        ("open () -> List<α>", list_of_a, true),
        ("reifiable () -> List<?>", list_star, false),
    ] {
        let lhs = fn_ret(raw_list);
        let rhs = fn_ret(rhs_ret);

        let mut out = Reduced::default();
        let mut unchecked = false;
        assert!(
            JavaPolicy.reduce_with(
                db,
                &sess,
                Constraint {
                    lhs,
                    rhs,
                    rel: Rel::Compatible,
                    source: BoundSource::Argument(0),
                },
                &mut out,
                &mut unchecked,
            ),
            "Compatible {label} must hold"
        );
        assert_eq!(
            unchecked, expect_unchecked,
            "Compatible {label} unchecked flag mismatch"
        );
        assert!(
            out.bounds.is_empty(),
            "Compatible {label} must emit no bounds"
        );

        for rel in [Rel::Subtype, Rel::Equal] {
            let mut out = Reduced::default();
            let mut unchecked = false;
            assert!(
                !JavaPolicy.reduce_with(
                    db,
                    &sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source: BoundSource::Argument(0),
                    },
                    &mut out,
                    &mut unchecked,
                ),
                "{rel:?} {label} must be strictly rejected"
            );
            assert!(!unchecked, "{rel:?} {label} must never set unchecked flag");
        }
    }
}

#[test]
fn raw_unchecked_conversion_handles_deep_arrays_and_cyclic_bounds() {
    let (mut db, _) = TestDb::single_java(
        "class List<E> {}
         class Item {}
         class Cyclic<T extends U, U extends T> {}
         class Bounded<T extends List> {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let nn = vlie_type_model::Nullability::NotNull;
    let list_id = id("List");
    let raw_list = raw(db, list_id);
    let list_of_item = applied(
        db,
        list_id,
        vec![TypeArg::Invariant(raw(db, id("Item")))],
        nn,
    );

    // Deeply nested arrays (depth 64) are processed iteratively without stack recursion.
    let mut deep_raw = raw_list;
    let mut deep_param = list_of_item;
    for _ in 0..64 {
        deep_raw = Type::new(db, TypeKind::Array(deep_raw), nn);
        deep_param = Type::new(db, TypeKind::Array(deep_param), nn);
    }
    assert!(raw_unchecked_conversion(db, view, deep_raw, deep_param));
    assert!(!raw_unchecked_conversion(db, view, deep_param, deep_param));

    // Cyclic type-parameter bounds (`T extends U, U extends T`) terminate cleanly.
    let cyclic_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: id("Cyclic"),
            index: 0,
        },
        nn,
    );
    assert!(!raw_unchecked_conversion(db, view, cyclic_t, list_of_item));

    // Raw-bounded type parameter (`T extends List`) converts to `List<Item>` unchecked.
    let bounded_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: id("Bounded"),
            index: 0,
        },
        nn,
    );
    assert!(raw_unchecked_conversion(db, view, bounded_t, list_of_item));
}

#[test]
fn release_stuck_incorporates_under_enclosing_owner() {
    let (mut db, _) = TestDb::single_java(
        "class List<E> {}
         class Item {}
         class Obj {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let nn = vlie_type_model::Nullability::NotNull;
    let raw_list = raw(db, id("List"));
    let list_of_item = applied(
        db,
        id("List"),
        vec![TypeArg::Invariant(raw(db, id("Item")))],
        nn,
    );
    let obj = raw(db, id("Obj"));

    let mut sess = InferenceSession::new(view);
    let v = sess.new_var(InferVarFlavour::Invocation);
    let v_ty = sess.var_type(db, v);
    sess.push_bound(v, Bound::upper(list_of_item, BoundSource::DeclaredBound));
    sess.incorporate(db, &JavaPolicy);

    // Nested call (owner 1): `<A, T> T lateT(Function<A, T> f)` with `A = Obj`
    // and stuck callback `raw -> T`.
    sess.current_owner = 1;
    let a = sess.new_var(InferVarFlavour::Invocation);
    let t = sess.new_var(InferVarFlavour::Invocation);
    let t_ty = sess.var_type(db, t);
    sess.push_bound(a, Bound::equal(obj, BoundSource::Explicit));
    sess.add_stuck(
        db,
        &JavaPolicy,
        vec![a],
        vec![t],
        vec![Constraint {
            lhs: raw_list,
            rhs: t_ty,
            rel: Rel::Compatible,
            source: BoundSource::Argument(0),
        }],
    );
    sess.incorporate(db, &JavaPolicy);
    assert!(!sess.is_unchecked(1));

    // Enclosing call (owner 0): `T -> V`.
    sess.current_owner = 0;
    assert!(sess.add_constraint(
        db,
        &JavaPolicy,
        Constraint {
            lhs: t_ty,
            rhs: v_ty,
            rel: Rel::Compatible,
            source: BoundSource::Argument(0),
        },
    ));
    sess.solve(
        db,
        &JavaPolicy,
        vlie_inference_constraints::CompletionMode::Full,
    );
    assert!(
        sess.is_unchecked(0),
        "enclosing bound `V extends List<Item>` must charge owner 0, got owners {:?}",
        sess.unchecked_owners
    );
    assert!(
        !sess.is_unchecked(1),
        "nested owner 1 must stay clean, got owners {:?}",
        sess.unchecked_owners
    );
}

#[test]
fn reduce_with_ignores_java_null_type_against_infer_var() {
    let db = TestDb::new();
    let db = db.db();
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let mut out = Reduced::default();
    let mut unchecked = false;
    assert!(JavaPolicy.reduce_with(
        db,
        &sess,
        Constraint {
            lhs: Type::java_null_type(db),
            rhs: sess.var_type(db, a),
            rel: Rel::Compatible,
            source: BoundSource::Argument(0),
        },
        &mut out,
        &mut unchecked,
    ));
    assert!(out.bounds.is_empty());
    assert!(!unchecked);
}
