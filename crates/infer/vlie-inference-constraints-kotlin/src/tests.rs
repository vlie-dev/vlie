// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{InferVarFlavour, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::KotlinPolicy;
use vlie_inference_constraints::bounds::{Bound, BoundKind, BoundSource};
use vlie_inference_constraints::{Constraint, InferenceSession, Rel};

fn function<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
) -> Type<'db> {
    let kind = TypeKind::Function {
        receiver,
        params: params.into(),
        ret,
        suspend,
    };
    Type::new(db, kind, Nullability::NotNull)
}

/// `A.(B) -> C` and `(A, B) -> C` bound each other's variables part by
/// part, the inputs from above and the result from below, or both equal.
/// A ground first parameter still has to meet the receiver, and a
/// `suspend` function type a `suspend` one.
#[test]
fn a_receiver_reduces_as_the_first_parameter() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
        .map(|p| vlie_type_views::kotlin_view::value_type(db, view, p));
    // `first`, then `long`, as a receiver function type or a plain one.
    let shape = |extension: bool, first, ret, suspend| {
        if extension {
            function(db, Some(first), &[long], ret, suspend)
        } else {
            function(db, None, &[first, long], ret, suspend)
        }
    };
    let cases = [false, true].into_iter().flat_map(|suspend| {
        [(false, true), (true, false)].map(|(ground, open)| (suspend, ground, open))
    });
    for (suspend, ground_extension, open_extension) in cases {
        for rel in [Rel::Subtype, Rel::Equal] {
            let mut session = InferenceSession::new(view);
            let flavour = InferVarFlavour::Invocation;
            let [input, output] = [(); 2].map(|()| session.new_var(flavour));
            let [a, r] = [input, output]
                .map(|id| Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull));
            let constraint = Constraint {
                lhs: shape(ground_extension, int, char, suspend),
                rhs: shape(open_extension, a, r, suspend),
                rel,
                source: BoundSource::Argument(0),
            };
            assert!(session.add_constraint(db, &KotlinPolicy, constraint));
            let (input_bound, output_bound) = match rel {
                Rel::Equal => (BoundKind::Equal, BoundKind::Equal),
                _ => (BoundKind::Upper, BoundKind::Lower),
            };
            let bounds: Vec<_> = session
                .queue_for_test()
                .iter()
                .map(|(id, bound)| (*id, bound.kind, bound.ty))
                .collect();
            assert_eq!(
                bounds,
                [(input, input_bound, int), (output, output_bound, char)]
            );

            let mismatched_input = Constraint {
                rhs: function(db, None, &[a, char], r, suspend),
                lhs: shape(true, int, char, suspend),
                ..constraint
            };
            let mismatched_receiver = Constraint {
                rhs: function(db, Some(char), &[long], r, suspend),
                lhs: shape(false, int, char, suspend),
                ..constraint
            };
            let mismatched_suspend = Constraint {
                rhs: shape(open_extension, a, r, !suspend),
                ..constraint
            };
            for c in [mismatched_input, mismatched_receiver, mismatched_suspend] {
                assert!(!session.add_constraint(db, &KotlinPolicy, c));
            }
            assert_eq!(session.queue_for_test().len(), 2);
        }
    }
}

/// REQ-9766: `vlie-inference-constraints-kotlin` imports nothing from `vlie-inference-constraints::java`,
/// and the neutral module `vlie-inference-constraints::constraints` imports neither
/// language policy, so no Java-only rule is reachable from `KotlinPolicy`.
#[test]
fn no_java_only_rule_is_reachable_from_the_kotlin_policy() {
    let kotlin = include_str!("lib.rs");
    let (policy, _) = kotlin
        .split_once("#[cfg(test)]")
        .expect("the test module follows the policy");
    let readiness_src = include_str!("readiness.rs");
    let (readiness_impl, _) = readiness_src
        .split_once("#[cfg(test)]")
        .expect("the test module follows the readiness helper");
    let completion_src = include_str!("completion.rs");
    let completion_impl = completion_src
        .split_once("#[cfg(test)]")
        .map_or(completion_src, |(head, _)| head);
    let direction_src = include_str!("direction.rs");
    let direction_impl = direction_src
        .split_once("#[cfg(test)]")
        .map_or(direction_src, |(head, _)| head);
    let literal_src = include_str!("literal.rs");
    let literal_impl = literal_src
        .split_once("#[cfg(test)]")
        .map_or(literal_src, |(head, _)| head);
    let bounds_check_src = include_str!("bounds_check.rs");
    let bounds_check_impl = bounds_check_src
        .split_once("#[cfg(test)]")
        .map_or(bounds_check_src, |(head, _)| head);
    let capture_mod_src = include_str!("capture/mod.rs");
    let capture_mod_impl = capture_mod_src
        .split_once("#[cfg(test)]")
        .map_or(capture_mod_src, |(head, _)| head);
    let capture_contradiction_src = include_str!("capture/contradiction.rs");
    let capture_contradiction_impl = capture_contradiction_src
        .split_once("#[cfg(test)]")
        .map_or(capture_contradiction_src, |(head, _)| head);
    let capture_step_src = include_str!("capture/step.rs");
    let capture_step_impl = capture_step_src
        .split_once("#[cfg(test)]")
        .map_or(capture_step_src, |(head, _)| head);
    for (name, src) in [
        ("vlie-inference-constraints-kotlin/src/lib.rs", policy),
        ("vlie-inference-constraints-kotlin/src/readiness.rs", readiness_impl),
        ("vlie-inference-constraints-kotlin/src/completion.rs", completion_impl),
        ("vlie-inference-constraints-kotlin/src/direction.rs", direction_impl),
        ("vlie-inference-constraints-kotlin/src/literal.rs", literal_impl),
        (
            "vlie-inference-constraints-kotlin/src/bounds_check.rs",
            bounds_check_impl,
        ),
        ("vlie-inference-constraints-kotlin/src/capture/mod.rs", capture_mod_impl),
        (
            "vlie-inference-constraints-kotlin/src/capture/contradiction.rs",
            capture_contradiction_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/capture/step.rs",
            capture_step_impl,
        ),
    ] {
        for forbidden in [
            "crate::java",
            "infer::java",
            "java::",
            "JavaPolicy",
            "Lang::Java",
        ] {
            assert!(
                !src.contains(forbidden),
                "{name} must not reference `{forbidden}`"
            );
        }
    }

    for (name, neutral) in [
        (
            "vlie-inference-constraints/src/constraints/mod.rs",
            include_str!("../../vlie-inference-constraints/src/constraints/mod.rs"),
        ),
        (
            "vlie-inference-constraints/src/constraints/resolve.rs",
            include_str!("../../vlie-inference-constraints/src/constraints/resolve.rs"),
        ),
    ] {
        for forbidden in [
            "crate::java",
            "infer::java",
            "java::",
            "JavaPolicy",
            "crate::kotlin",
            "infer::kotlin",
            "kotlin::",
            "KotlinPolicy",
        ] {
            assert!(
                !neutral.contains(forbidden),
                "{name} must stay language-neutral and not reference `{forbidden}`"
            );
        }
    }
}

fn applied<'db>(
    db: &'db dyn Db,
    base: vlie_salsa::TypeId<'db>,
    args: Vec<vlie_type_model::TypeArg<'db>>,
    nullability: Nullability,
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

/// A proper lower bound can fix the outer call first and the fixation must
/// then constrain the variable in the nested call's compound result.
#[test]
fn kotlin_fixation_constrains_other_nested_variables() {
    let mut db = TestDb::new();
    db.add_kotlin("class Value\nclass Box<T>");
    db.seal_workspace();
    let db = db.db();
    let class_id = |name| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let value = applied(db, class_id("Value"), vec![], Nullability::NotNull);
    let box_of = |ty| {
        applied(
            db,
            class_id("Box"),
            vec![TypeArg::Invariant(ty)],
            Nullability::NotNull,
        )
    };
    let mut session = InferenceSession::new(ClassViewKey::POOL);
    session.nullable_occurrences = true;
    let [outer, nested] = [(); 2].map(|()| session.new_var(InferVarFlavour::Invocation));
    session.push_bound(outer, Bound::lower(box_of(value), BoundSource::Argument(0)));
    let variable_box = box_of(session.var_type(db, nested));
    session.push_bound(outer, Bound::lower(variable_box, BoundSource::Argument(1)));
    session.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(!session.inconsistent);
    assert_eq!(
        session.var(outer).and_then(|v| v.instantiation),
        Some(box_of(value))
    );
    assert_eq!(
        session.var(nested).and_then(|v| v.instantiation),
        Some(value)
    );
}

/// Complete incorporation under `KotlinPolicy` produces the same closed
/// bound set whatever order bounds arrive in, propagates inter-variable
/// bounds onto both variables, substitutes proper equalities into nested
/// bounds, drops self-bounds, and detects transitive contradictions.
#[test]
fn complete_incorporation_propagates_inter_variable_bounds_and_equalities_regardless_of_order() {
    let mut db = TestDb::new();
    db.add_kotlin("class Foo\nclass Bar\nclass Box<T>(var value: T)");
    db.seal_workspace();
    let db = db.db();
    let class_id = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("class declared in fixture")
    };
    let foo = applied(db, class_id("Foo"), vec![], Nullability::NotNull);
    let bar = applied(db, class_id("Bar"), vec![], Nullability::NotNull);
    let box_id = class_id("Box");

    let incorporate_in_order = |order: &[usize]| {
        let mut sess = InferenceSession::new(ClassViewKey::POOL);
        sess.nullable_occurrences = true;
        let vars: Vec<_> = (0..4)
            .map(|_| sess.new_var(InferVarFlavour::Invocation))
            .collect();
        let (a, b, g, d) = (vars[0], vars[1], vars[2], vars[3]);
        let (tb, tg) = (sess.var_type(db, b), sess.var_type(db, g));
        let source = BoundSource::Argument(0);
        let box_g = applied(
            db,
            box_id,
            vec![TypeArg::Invariant(tg)],
            Nullability::NotNull,
        );
        let initial = [
            (a, Bound::upper(tb, source)),
            (b, Bound::upper(tg, source)),
            (g, Bound::equal(foo, source)),
            (d, Bound::lower(box_g, source)),
            (a, Bound::lower(foo, source)),
        ];
        for &i in order {
            sess.push_bound(initial[i].0, initial[i].1);
        }
        sess.incorporate(db, &KotlinPolicy);
        assert!(!sess.inconsistent && !sess.unsettled, "order {order:?}");
        let sets: Vec<rustc_hash::FxHashSet<(BoundKind, Type<'_>)>> = vars
            .iter()
            .map(|v| {
                sess.var(*v)
                    .expect("var exists")
                    .bounds
                    .all()
                    .map(|bound| (bound.kind, bound.ty))
                    .collect()
            })
            .collect();
        (sets, vars)
    };

    let (forward, vars) = incorporate_in_order(&[0, 1, 2, 3, 4]);
    for order in [[4, 3, 2, 1, 0], [2, 4, 0, 3, 1], [3, 0, 4, 2, 1]] {
        let (other, _) = incorporate_in_order(&order);
        assert_eq!(forward, other, "order {order:?} diverged");
    }
    let ta = Type::new(
        db,
        TypeKind::InferVar {
            id: vars[0],
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let box_foo = applied(
        db,
        box_id,
        vec![TypeArg::Invariant(foo)],
        Nullability::NotNull,
    );
    assert!(forward[0].contains(&(BoundKind::Upper, foo)));
    assert!(forward[1].contains(&(BoundKind::Lower, ta)));
    assert!(forward[3].contains(&(BoundKind::Lower, box_foo)));

    // Transitive contradiction `Foo <: α <: β <: Bar` is caught in either
    // arrival order.
    for reverse in [false, true] {
        let mut sess = InferenceSession::new(ClassViewKey::POOL);
        sess.nullable_occurrences = true;
        let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        let tb = sess.var_type(db, b);
        let mut bounds = [
            (a, Bound::lower(foo, BoundSource::Argument(0))),
            (a, Bound::upper(tb, BoundSource::DeclaredBound)),
            (b, Bound::upper(bar, BoundSource::Argument(1))),
        ];
        if reverse {
            bounds.reverse();
        }
        for (v, bound) in bounds {
            sess.push_bound(v, bound);
        }
        sess.incorporate(db, &KotlinPolicy);
        assert!(
            sess.inconsistent,
            "contradiction missed (reverse={reverse})"
        );
    }

    // Pure declared-bound transitivity derives `Foo` immediately during
    // incorporation and keeps `DeclaredBound` even after an uninformed `fix`,
    // whereas crossing a concrete declared bound with call info derives
    // `IncorporatedFromDeclaredBound`, nullable `B : A?` derives
    // `Incorporated`, and an informed `fix` rewrites `U : T` to `Incorporated`
    // and `V : Box<T>` to `IncorporatedFromDeclaredBound`.
    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    sess.nullable_occurrences = true;
    let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let ta = sess.var_type(db, a);
    sess.push_bound(a, Bound::upper(foo, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::upper(ta, BoundSource::DeclaredBound));
    sess.incorporate(db, &KotlinPolicy);
    assert!(
        sess.var(b)
            .expect("b")
            .bounds
            .upper
            .iter()
            .any(|bound| bound.ty == foo && bound.source == BoundSource::DeclaredBound),
        "pure declared-bound transitivity must derive Foo with DeclaredBound before fix"
    );
    sess.fix(db, &KotlinPolicy, a, foo);
    let b_uppers = &sess.var(b).expect("b").bounds.upper;
    assert!(!b_uppers.is_empty(), "post-fix upper bounds must remain");
    assert!(
        b_uppers
            .iter()
            .all(|bound| bound.ty == foo && bound.source == BoundSource::DeclaredBound)
    );

    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    sess.nullable_occurrences = true;
    let [a, b, c] = [(); 3].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let box_a = applied(
        db,
        box_id,
        vec![TypeArg::Invariant(sess.var_type(db, a))],
        Nullability::NotNull,
    );
    sess.push_bound(b, Bound::upper(box_a, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::lower(box_foo, BoundSource::Argument(0)));
    sess.push_bound(c, Bound::upper(bar, BoundSource::ExpectedType));
    sess.incorporate(db, &KotlinPolicy);
    assert!(
        sess.var(a)
            .expect("a")
            .bounds
            .equal
            .iter()
            .any(|x| { x.ty == foo && x.source == BoundSource::IncorporatedFromDeclaredBound })
    );
    assert_eq!(
        vlie_inference_constraints::InferencePolicy::next_to_fix(&KotlinPolicy, db, &sess)
            .expect("open")
            .0,
        c
    );

    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    sess.nullable_occurrences = true;
    let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let ta_null = Type::new(
        db,
        sess.var_type(db, a).kind(db).clone(),
        Nullability::Nullable,
    );
    sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::upper(ta_null, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::lower(bar, BoundSource::Argument(1)));
    sess.incorporate(db, &KotlinPolicy);
    assert!(sess.inconsistent);
    assert_eq!(
        sess.failure.map(|f| f.source),
        Some(BoundSource::Incorporated)
    );

    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    sess.nullable_occurrences = true;
    let [t, u, v] = [(); 3].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let tt = sess.var_type(db, t);
    let box_t = applied(
        db,
        box_id,
        vec![TypeArg::Invariant(tt)],
        Nullability::NotNull,
    );
    sess.push_bound(t, Bound::lower(foo, BoundSource::Argument(0)));
    sess.push_bound(u, Bound::upper(tt, BoundSource::DeclaredBound));
    sess.push_bound(v, Bound::upper(box_t, BoundSource::DeclaredBound));
    sess.incorporate(db, &KotlinPolicy);
    sess.fix(db, &KotlinPolicy, t, foo);
    assert!(
        sess.var(u)
            .expect("u")
            .bounds
            .upper
            .iter()
            .any(|x| { x.ty == foo && x.source == BoundSource::Incorporated })
    );
    assert!(
        sess.var(v)
            .expect("v")
            .bounds
            .upper
            .iter()
            .any(|x| { x.ty == box_foo && x.source == BoundSource::IncorporatedFromDeclaredBound })
    );

    // Same-type rewrite collision: when `u` already holds `u <: Foo` with
    // `IncorporatedFromDeclaredBound` and fixing informed `t := Foo` rewrites
    // `u <: t` (`DeclaredBound`) to `u <: Foo` (`Incorporated`), both
    // attribution classes survive so `u` gains quality 5 (independent of
    // declared upper bounds) and beats a rival `w` with only an
    // `IncorporatedFromDeclaredBound` constraint.
    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    sess.nullable_occurrences = true;
    let [t, w, u] = [(); 3].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let tt = sess.var_type(db, t);
    sess.push_bound(t, Bound::lower(foo, BoundSource::Argument(0)));
    sess.push_bound(u, Bound::upper(tt, BoundSource::DeclaredBound));
    sess.push_bound(
        u,
        Bound::upper(foo, BoundSource::IncorporatedFromDeclaredBound),
    );
    sess.push_bound(
        w,
        Bound::upper(bar, BoundSource::IncorporatedFromDeclaredBound),
    );
    sess.incorporate(db, &KotlinPolicy);
    let mut group = sess.clone();
    assert!(group.try_fix_cycle_group_for_test(db, &KotlinPolicy, &[(t, foo)]));
    sess.fix(db, &KotlinPolicy, t, foo);
    for (mode, mut fixed) in [("single", sess), ("group", group)] {
        let u_uppers = &fixed.var(u).expect("u").bounds.upper;
        for source in [
            BoundSource::IncorporatedFromDeclaredBound,
            BoundSource::Incorporated,
        ] {
            assert!(
                u_uppers.iter().any(|x| x.ty == foo && x.source == source),
                "{mode}: rewritten upper bound must preserve {source:?}"
            );
        }
        assert_eq!(
            vlie_inference_constraints::InferencePolicy::next_to_fix(&KotlinPolicy, db, &fixed)
                .expect("open")
                .0,
            u,
            "{mode}: direct Incorporated rewrite elevates u above earlier w on quality 5"
        );
        fixed.push_bound(u, Bound::upper(foo, BoundSource::Incorporated));
        assert!(
            fixed.queue_for_test().is_empty(),
            "{mode}: rewritten bound was already incorporated"
        );
    }
}

/// `KotlinPolicy::initial_bounds` filters `kotlin.Any?` (and platform
/// `kotlin.Any!` / `java.lang.Object`) out of declared upper bounds while
/// preserving explicit non-null `kotlin.Any` and real upper bounds.
#[test]
fn initial_bounds_filters_nullable_any_and_keeps_non_null_any() {
    use vlie_inference_constraints::{InferencePolicy, Resolution, StepSet};

    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let any_non_null = vlie_type_views::kotlin_view::builtin(db, view, "Any");
    let any_nullable = Type::new(db, any_non_null.kind(db).clone(), Nullability::Nullable);
    let any_platform = Type::new(db, any_non_null.kind(db).clone(), Nullability::Unknown);
    let number = vlie_type_views::kotlin_view::builtin(db, view, "Number");
    let java_object = applied(
        db,
        vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::from_segments("java.lang", &["Object"]),
        ),
        vec![],
        Nullability::Unknown,
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let v = sess.new_var(InferVarFlavour::Invocation);
    let var = sess.var(v).expect("var exists");

    assert!(
        KotlinPolicy
            .initial_bounds(db, var, &[any_nullable])
            .is_empty()
    );
    assert!(
        KotlinPolicy
            .initial_bounds(db, var, &[any_platform, java_object])
            .is_empty()
    );
    assert_eq!(
        KotlinPolicy.initial_bounds(db, var, &[any_non_null]),
        vec![Bound::upper(any_non_null, BoundSource::DeclaredBound)]
    );
    assert_eq!(
        KotlinPolicy.initial_bounds(db, var, &[any_nullable, number]),
        vec![Bound::upper(number, BoundSource::DeclaredBound)]
    );

    // A variable initialized only from `kotlin.Any?` resolves to `NoBound`.
    for bound in KotlinPolicy.initial_bounds(db, var, &[any_nullable]) {
        sess.push_bound(v, bound);
    }
    sess.incorporate(db, &KotlinPolicy);
    assert!(matches!(
        KotlinPolicy.resolve(db, &sess, sess.var(v).expect("var exists"), StepSet::All),
        Resolution::NoBound
    ));
}

/// Shared structural reduction changes (`Rel::SubtypeUnchecked` and same-base
/// mismatched arity) preserve Kotlin semantics on both pure Kotlin and mixed
/// Java-declaration types: `Rel::SubtypeUnchecked` acts identically to
/// `Rel::Subtype`, `G<α> <: G` holds, and `G <: G<α>` / `G = G<α>` reduce to
/// `false` without setting any Java unchecked flag.
#[test]
fn kotlin_policy_handles_subtype_unchecked_and_mixed_java_raw_arity() {
    use vlie_inference_constraints::InferencePolicy;

    let mut db = TestDb::new();
    db.add_java(
        "public class JList<E> {}
         public class JArrayList<E> extends JList<E> {}
         public class JRawSub extends JArrayList {}
         public class JItem {}",
    );
    db.add_kotlin("class KtBox<T>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let id = |n: &str| vlie_declaration_index::resolve_type_id(db, "", n).expect("declared above");
    let jlist_id = id("JList");
    let jarr_id = id("JArrayList");
    let jitem = applied(db, id("JItem"), vec![], Nullability::NotNull);
    let raw_jlist = applied(db, jlist_id, vec![], Nullability::NotNull);
    let jarr_of_item = applied(
        db,
        jarr_id,
        vec![TypeArg::Invariant(jitem)],
        Nullability::NotNull,
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let v = sess.new_var(InferVarFlavour::Invocation);
    let var_ty = sess.var_type(db, v);
    let jlist_of_v = applied(
        db,
        jlist_id,
        vec![TypeArg::Invariant(var_ty)],
        Nullability::NotNull,
    );

    // `Rel::SubtypeUnchecked` matches `Rel::Subtype` for Kotlin on mixed Java types.
    for rel in [Rel::Subtype, Rel::SubtypeUnchecked] {
        let mut out = vlie_inference_constraints::Reduced::default();
        let mut unchecked = false;
        assert!(KotlinPolicy.reduce_with(
            db,
            &sess,
            Constraint {
                lhs: jarr_of_item,
                rhs: jlist_of_v,
                rel,
                source: BoundSource::Argument(0),
            },
            &mut out,
            &mut unchecked,
        ));
        assert!(!unchecked);
        assert_eq!(
            out.bounds,
            vec![(v, Bound::equal(jitem, BoundSource::Argument(0)))]
        );
    }

    // Parameterized-to-raw `JList<α> <: JList` holds under `Rel::Subtype`, while
    // raw-to-parameterized `JList <: JList<α>` and arity-mismatched equality
    // reduce to `false`.
    let mut out = vlie_inference_constraints::Reduced::default();
    let mut unchecked = false;
    assert!(KotlinPolicy.reduce_with(
        db,
        &sess,
        Constraint {
            lhs: jlist_of_v,
            rhs: raw_jlist,
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
        &mut out,
        &mut unchecked,
    ));
    assert!(!unchecked);
    assert!(out.bounds.is_empty());

    for (lhs, rhs, rel) in [
        (raw_jlist, jlist_of_v, Rel::Subtype),
        (raw_jlist, jlist_of_v, Rel::Equal),
        (jlist_of_v, raw_jlist, Rel::Equal),
    ] {
        let mut out = vlie_inference_constraints::Reduced::default();
        let mut unchecked = false;
        assert!(!KotlinPolicy.reduce_with(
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
        ));
        assert!(!unchecked);
    }
}

/// Constraining a captured projection whose upper bound can hold null against
/// a nullable inference variable (`Array<CAP(out String?)> <: Array<out α?>`
/// with `<T : Any>`) narrows `CAP` to `CAP & Any`, satisfies `<T : Any>`, and
/// approximates `α` to `String` (or `Any` for `Array<*>`, or `U & Any` for
/// unbounded `U`), whereas the non-nullable position `Array<out α>` still
/// contradicts `<T : Any>`.
#[test]
fn captured_nullable_projection_against_nullable_var_satisfies_non_null_bound() {
    use vlie_inference_constraints::{CompletionMode, KotlinCompletionMode};
    use vlie_type_model::CaptureSite;

    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Box<E>
         class Holder<U>
         class NonNullHolder<V : Any>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let box_id = lookup("Box");
    let holder_id = lookup("Holder");
    let non_null_holder_id = lookup("NonNullHolder");
    let string_ty = vlie_type_views::kotlin_view::builtin(db, view, "String");
    let string_n = Type::new(db, string_ty.kind(db).clone(), Nullability::Nullable);
    let any_ty = vlie_type_views::kotlin_view::builtin(db, view, "Any");
    let any_n = Type::new(db, any_ty.kind(db).clone(), Nullability::Nullable);
    let u_ty = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_n = Type::new(db, u_ty.kind(db).clone(), Nullability::Nullable);
    let v_ty = Type::new(
        db,
        TypeKind::TypeParam {
            owner: non_null_holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let v_n = Type::new(db, v_ty.kind(db).clone(), Nullability::Nullable);

    let solve_case = |upper, nullable_var: bool| {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let alpha = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(alpha, Bound::upper(any_ty, BoundSource::DeclaredBound));
        let var_ty = Type::new(
            db,
            TypeKind::InferVar {
                id: alpha,
                flavour: InferVarFlavour::Invocation,
            },
            if nullable_var {
                Nullability::Nullable
            } else {
                Nullability::NotNull
            },
        );
        let cap = Type::new(
            db,
            TypeKind::Captured {
                owner: box_id,
                index: 0,
                upper,
                lower: None,
                site: CaptureSite::Argument(0),
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        let lhs = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([TypeArg::Invariant(cap)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let rhs = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([TypeArg::Covariant(var_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs,
                rhs,
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
        );
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        (
            sess.inconsistent,
            sess.var(alpha).and_then(|v| v.instantiation),
        )
    };

    assert_eq!(solve_case(string_n, true), (false, Some(string_ty)));
    assert_eq!(solve_case(any_n, true), (false, Some(any_ty)));
    assert_eq!(
        solve_case(u_n, true),
        (
            false,
            Some(vlie_type_hierarchy::kotlin_nullability::definitely_non_null(
                db, view, u_ty
            ))
        )
    );
    assert_eq!(solve_case(v_n, true), (false, Some(v_ty)));

    // Without `?` on the formal type argument (`Box<out α>`), `CAP(out String?)`
    // must still violate `<T : Any>`.
    let (inconsistent, _) = solve_case(string_n, false);
    assert!(
        inconsistent,
        "Box<CAP(out String?)> <: Box<out α> must contradict <T : Any>"
    );
}

#[test]
fn kotlin_policy_approximates_top_level_and_nested_captures_and_checks_contradictions() {
    let mut db = TestDb::new();
    db.add_kotlin("interface Animal\nclass Cat : Animal\nclass Dog : Animal\nclass Box<T>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let lookup = |name| {
        vlie_declaration_index::resolve_type_id_in_view(db, view, "", name).expect("class declared in TestDb")
    };
    let animal = Type::new(
        db,
        TypeKind::Applied {
            base: lookup("Animal"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let dog = Type::new(
        db,
        TypeKind::Applied {
            base: lookup("Dog"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let box_id = lookup("Box");
    let cap_animal = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            lower: None,
            upper: animal,
            site: vlie_type_model::CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let box_cap = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([TypeArg::Invariant(cap_animal)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let box_out_animal = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([TypeArg::Covariant(animal)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let box_dog = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([TypeArg::Invariant(dog)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    // Top-level capture approximates to its upper bound (`Animal`).
    let mut sess = InferenceSession::new(view);
    let a = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(a, Bound::lower(cap_animal, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(a).and_then(|v| v.instantiation), Some(animal));

    // Nested invariant capture `Box<Captured(Animal)>` approximates to `Box<out Animal>`.
    let mut sess = InferenceSession::new(view);
    let b = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(b, Bound::lower(box_cap, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(
        sess.var(b).and_then(|v| v.instantiation),
        Some(box_out_animal)
    );

    // Approximating `Box<Captured(Animal)>` to `Box<out Animal>` contradicts
    // an upper bound `Box<Dog>`.
    let mut sess = InferenceSession::new(view);
    let c = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(c, Bound::lower(box_cap, BoundSource::Argument(0)));
    sess.push_bound(c, Bound::upper(box_dog, BoundSource::ExpectedType));
    sess.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);

    // Equality capture stays captured inside the constraint system.
    let mut sess = InferenceSession::new(view);
    let eq = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(eq, Bound::equal(cap_animal, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(eq).and_then(|v| v.instantiation), Some(cap_animal));

    // Upper-bound-only capture approximates contravariantly to its lower bound.
    let cap_in_dog = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            lower: Some(dog),
            upper: animal,
            site: vlie_type_model::CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let mut sess = InferenceSession::new(view);
    let up = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(up, Bound::upper(cap_in_dog, BoundSource::ExpectedType));
    sess.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(up).and_then(|v| v.instantiation), Some(dog));
}

#[test]
fn kotlin_only_input_types_rejects_widened_common_supertype() {
    let mut db = TestDb::new();
    db.add_kotlin("interface Animal\nclass Cat : Animal\nclass Dog : Animal");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let lookup = |name| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_in_view(db, view, "", name)
                    .expect("class declared in TestDb"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let (animal, cat, dog) = (lookup("Animal"), lookup("Cat"), lookup("Dog"));

    // Unrelated `Cat` and `Dog` widen to `Animal`, which is not an input type.
    let mut sess = InferenceSession::new(view);
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.mark_only_input_types(t);
    sess.push_bound(t, Bound::lower(cat, BoundSource::Argument(0)));
    sess.push_bound(t, Bound::lower(dog, BoundSource::Argument(1)));
    sess.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);

    // When `Animal` itself is an input type alongside `Dog`, `Animal` is valid.
    let mut sess = InferenceSession::new(view);
    let u = sess.new_var(InferVarFlavour::Invocation);
    sess.mark_only_input_types(u);
    sess.push_bound(u, Bound::lower(animal, BoundSource::Argument(0)));
    sess.push_bound(u, Bound::lower(dog, BoundSource::Argument(1)));
    sess.solve(
        db,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(u).and_then(|v| v.instantiation), Some(animal));

    // A smart-cast intersection input (`Animal & Marker`) accepts `Animal`
    // because `Animal` matches a component of the intersection.
    let mut db2 = TestDb::new();
    db2.add_kotlin("interface P\ninterface Q\nclass C1 : P\nclass C2 : P");
    db2.seal_workspace();
    let db2 = db2.db();
    let lookup2 = |name| {
        Type::new(
            db2,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_in_view(db2, view, "", name)
                    .expect("class declared in TestDb"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let (p, q, c1, c2) = (lookup2("P"), lookup2("Q"), lookup2("C1"), lookup2("C2"));
    let p_and_q = Type::new(
        db2,
        TypeKind::Intersection(Box::new([p, q])),
        Nullability::NotNull,
    );
    let c2_and_q = Type::new(
        db2,
        TypeKind::Intersection(Box::new([c2, q])),
        Nullability::NotNull,
    );

    let mut sess = InferenceSession::new(view);
    let ok = sess.new_var(InferVarFlavour::Invocation);
    sess.mark_only_input_types(ok);
    sess.push_bound(ok, Bound::lower(c1, BoundSource::Argument(0)));
    sess.push_bound(ok, Bound::lower(p_and_q, BoundSource::Argument(1)));
    sess.solve(
        db2,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(ok).and_then(|v| v.instantiation), Some(p));

    // When no component of the intersection matches the widened LUB (`P`),
    // `@OnlyInputTypes` still rejects the call.
    let mut sess = InferenceSession::new(view);
    let bad = sess.new_var(InferVarFlavour::Invocation);
    sess.mark_only_input_types(bad);
    sess.push_bound(bad, Bound::lower(c1, BoundSource::Argument(0)));
    sess.push_bound(bad, Bound::lower(c2_and_q, BoundSource::Argument(1)));
    sess.solve(
        db2,
        &KotlinPolicy,
        vlie_inference_constraints::CompletionMode::Kotlin(vlie_inference_constraints::KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
}

#[test]
fn kotlin_function_lub_intersects_incomparable_parameter_types() {
    let mut db = TestDb::new();
    db.add_kotlin("interface A\ninterface B\nclass Out");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let lookup = |name| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_in_view(db, view, "", name)
                    .expect("class declared in TestDb"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let (a, b, out) = (lookup("A"), lookup("B"), lookup("Out"));
    let fa = function(db, None, &[a], out, false);
    let fb = function(db, None, &[b], out, false);
    let lub = vlie_type_relations::SubtypeChecker::new(db, view).common_supertype(fa, fb);
    match lub.kind(db) {
        TypeKind::Function {
            receiver: None,
            params,
            ret,
            suspend: false,
        } => {
            assert_eq!(*ret, out);
            assert_eq!(params.len(), 1);
            match params[0].kind(db) {
                TypeKind::Intersection(parts) => {
                    assert!(parts.contains(&a) && parts.contains(&b), "got {parts:?}");
                }
                other => panic!("expected A & B intersection parameter, got {other:?}"),
            }
        }
        other => panic!("expected function LUB (A & B) -> Out, got {other:?}"),
    }
}

/// A session of `count` variables, as a Kotlin call solves them.
fn kotlin_session<'db>(
    db: &'db dyn Db,
    count: usize,
) -> (
    InferenceSession<'db>,
    Vec<(vlie_type_model::InferVarId, Type<'db>)>,
) {
    let mut session = InferenceSession::new(ClassViewKey::POOL);
    session.nullable_occurrences = true;
    let vars = (0..count)
        .map(|_| {
            let id = session.new_var(InferVarFlavour::Invocation);
            (id, session.var_type(db, id))
        })
        .collect();
    (session, vars)
}

fn bounds_of<'db>(
    session: &InferenceSession<'db>,
    id: vlie_type_model::InferVarId,
) -> Vec<(BoundKind, Type<'db>)> {
    let var = session.var(id).expect("var exists");
    var.bounds.all().map(|b| (b.kind, b.ty)).collect()
}

/// K2 drops an error type from an intersection with other types, so an
/// unknown upper bound leaves the known ones to decide, wherever it stands
/// among them, and decides nothing on its own.
#[test]
fn an_unknown_upper_bound_leaves_the_known_ones_to_decide() {
    use vlie_inference_constraints::{InferencePolicy, Resolution, StepSet};

    let mut db = TestDb::new();
    db.add_kotlin("open class Foo\nclass Bar : Foo()");
    db.seal_workspace();
    let db = db.db();
    let class = |name: &str| {
        let id = vlie_declaration_index::resolve_type_id(db, "", name).expect("declared above");
        applied(db, id, vec![], Nullability::NotNull)
    };
    let (foo, bar) = (class("Foo"), class("Bar"));
    let unknown = Type::new(db, TypeKind::Error, Nullability::NotNull);
    let source = BoundSource::Argument(0);
    let cases: [(&[Type<'_>], Option<Type<'_>>); 6] = [
        (&[unknown, foo], Some(foo)),
        (&[foo, unknown], Some(foo)),
        (&[foo, unknown, bar], Some(bar)),
        (&[unknown, bar, foo], Some(bar)),
        (&[unknown], None),
        (&[foo], Some(foo)),
    ];
    for (uppers, expected) in cases {
        let (mut session, vars) = kotlin_session(db, 1);
        for &upper in uppers {
            session.push_bound(vars[0].0, Bound::upper(upper, source));
        }
        session.incorporate(db, &KotlinPolicy);
        let var = session.var(vars[0].0).expect("var exists");
        let solved = match KotlinPolicy.resolve(db, &session, var, StepSet::All) {
            Resolution::Solved(ty) => Some(ty),
            Resolution::NoBound => None,
            Resolution::Failed => panic!("{uppers:?} contradict nothing"),
        };
        assert_eq!(solved, expected, "{uppers:?}");
    }
}

/// `T & Any` compares as `T` made non-null: below a type where `T` is below
/// that type made nullable, equal to a non-null type where `T` is that type
/// or its nullable form, and never equal to a nullable type.
#[test]
fn a_definitely_non_null_variable_reduces_to_bounds_of_its_variable() {
    let mut db = TestDb::new();
    db.add_kotlin("class Foo\nclass Bar");
    db.seal_workspace();
    let db = db.db();
    let foo_id = vlie_declaration_index::resolve_type_id(db, "", "Foo").expect("declared above");
    let foo = applied(db, foo_id, vec![], Nullability::NotNull);
    let nullable_foo = applied(db, foo_id, vec![], Nullability::Nullable);
    let any = vlie_type_views::kotlin_view::builtin(db, ClassViewKey::POOL, "Any");
    let non_null = |variable| {
        let parts = Box::new([variable, any]);
        Type::new(db, TypeKind::Intersection(parts), Nullability::NotNull)
    };
    let reduce = |rel, rhs| {
        let (mut session, vars) = kotlin_session(db, 1);
        let constraint = Constraint {
            lhs: non_null(vars[0].1),
            rhs,
            rel,
            source: BoundSource::Argument(0),
        };
        let holds = session.add_constraint(db, &KotlinPolicy, constraint);
        session.incorporate(db, &KotlinPolicy);
        let bounds = bounds_of(&session, vars[0].0);
        (holds && !session.inconsistent).then_some(bounds)
    };

    let upper = (BoundKind::Upper, nullable_foo);
    assert_eq!(reduce(Rel::Subtype, foo), Some(vec![upper]));
    assert_eq!(reduce(Rel::Subtype, nullable_foo), Some(vec![upper]));
    let equal = reduce(Rel::Equal, foo).expect("`T & Any` can be `Foo`");
    assert_eq!(equal.len(), 2, "{equal:?}");
    assert!(equal.contains(&upper) && equal.contains(&(BoundKind::Lower, foo)));
    assert_eq!(reduce(Rel::Equal, nullable_foo), None);

    // Two such variables relate as the variables do.
    let bar_id = vlie_declaration_index::resolve_type_id(db, "", "Bar").expect("declared above");
    let bar = applied(db, bar_id, vec![], Nullability::NotNull);
    for (lower, consistent) in [(foo, true), (bar, false)] {
        let (mut session, vars) = kotlin_session(db, 2);
        let constraint = Constraint {
            lhs: non_null(vars[0].1),
            rhs: non_null(vars[1].1),
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        };
        assert!(session.add_constraint(db, &KotlinPolicy, constraint));
        session.push_bound(vars[0].0, Bound::lower(lower, BoundSource::Argument(1)));
        session.push_bound(vars[1].0, Bound::equal(foo, BoundSource::Argument(2)));
        session.incorporate(db, &KotlinPolicy);
        assert_eq!(!session.inconsistent, consistent, "{lower:?}");
    }
}

/// An instantiation reaches the variable that a declared bound of the
/// instantiated one names, on the side the bound puts it: `S : T?` bounds
/// `T` from below by `S` besides null. An unknown one says nothing.
#[test]
fn an_instantiation_bounds_the_variable_that_a_declared_bound_names() {
    let mut db = TestDb::new();
    db.add_kotlin("class Foo");
    db.seal_workspace();
    let db = db.db();
    let foo_id = vlie_declaration_index::resolve_type_id(db, "", "Foo").expect("declared above");
    let foo = applied(db, foo_id, vec![], Nullability::NotNull);
    let nullable_foo = applied(db, foo_id, vec![], Nullability::Nullable);
    let unknown = Type::new(db, TypeKind::Error, Nullability::NotNull);
    let cases = [
        (foo, vec![(BoundKind::Lower, foo)]),
        (nullable_foo, vec![(BoundKind::Lower, foo)]),
        (unknown, vec![]),
    ];
    for (instantiation, expected) in cases {
        let (mut session, vars) = kotlin_session(db, 2);
        let [(s, _), (t, t_type)] = vars[..] else {
            unreachable!("two variables");
        };
        let bound = t_type.or_null(db);
        session.push_bound(s, Bound::upper(bound, BoundSource::DeclaredBound));
        session.incorporate(db, &KotlinPolicy);
        session.fix(db, &KotlinPolicy, s, instantiation);
        assert!(!session.inconsistent, "{instantiation:?}");
        let ground: Vec<_> = bounds_of(&session, t)
            .into_iter()
            .filter(|(_, ty)| session.is_ground(db, *ty))
            .collect();
        assert_eq!(ground, expected, "{instantiation:?}");
    }
}

#[test]
fn nullable_typealias_and_nullable_capture_respect_nullability() {
    use vlie_type_model::CaptureSite;

    let mut db = TestDb::new();
    let (file, file_id) = db.add_kotlin("class Box<T>\ntypealias MaybeStr = String?");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let box_id = vlie_declaration_index::workspace_type_index(db)
        .lookup("", "Box")
        .first()
        .copied()
        .expect("Box declared");
    let string_ty = vlie_type_views::kotlin_view::builtin(db, view, "String");
    let string_n = string_ty.or_null(db);

    let imports = vlie_name_resolution::file_import_map(db, file);
    let maybe_str = vlie_type_hierarchy::type_resolve::resolve_type_ref_impl(
        db,
        &imports,
        &vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("MaybeStr")),
    );
    assert_eq!(maybe_str, string_n);
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    assert!(
        sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: string_n,
                rhs: maybe_str,
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
        ),
        "String? <: MaybeStr (= String?) must hold"
    );
    let alpha = sess.new_var(InferVarFlavour::Invocation);
    let alpha_n = sess.var_type(db, alpha).or_null(db);
    assert!(
        sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: alpha_n,
                rhs: maybe_str,
                rel: Rel::Subtype,
                source: BoundSource::Argument(1),
            },
        ),
        "α? <: MaybeStr (= String?) must hold"
    );

    // Nullable capture `CAP(out String)? <: String` must be rejected.
    let cap_nullable = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: string_ty,
            lower: None,
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::Nullable,
    );
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    assert!(
        !sess.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs: cap_nullable,
                rhs: string_ty,
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
        ),
        "CAP(out String)? <: String must be rejected"
    );
}
