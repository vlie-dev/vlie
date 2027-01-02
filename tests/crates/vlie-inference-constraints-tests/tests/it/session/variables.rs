// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The variables of a session: how they are registered, marked, recognized in
//! a type and told apart.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::{
    Bound, BoundSource, CaptureOf, CompletionMode, InferenceSession, KotlinCompletionMode, Rel,
};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind,
};

use crate::scripted::{CALL, Scripted, array, class, fixed, nullable, related, session};

fn empty<'db>() -> InferenceSession<'db> {
    InferenceSession::new(ClassViewKey::POOL)
}

fn ids(sess: &InferenceSession<'_>) -> Vec<u32> {
    sess.vars().iter().map(|v| v.id.0).collect()
}

#[test]
fn a_new_session_has_decided_nothing() {
    let sess = empty();
    assert!(sess.vars().is_empty());
    assert_eq!(sess.var_count(), 0);
    assert!(!sess.inconsistent && !sess.unsettled && !sess.capture_failed);
    assert!(sess.failure.is_none() && sess.stuck_failure.is_none());
    assert!(sess.declared_bound_violations.is_empty());
    assert!(!sess.has_pending_work());
    assert!(!sess.unchecked_conversion());
    // Unchecked conversions count for the outer invocation until a caller
    // says otherwise, and no language's reading of `α?` or `?` is assumed.
    assert_eq!(sess.current_owner, 0);
    assert!(sess.track_unchecked);
    assert!(!sess.nullable_occurrences);
    assert!(!sess.capture_star_arguments && !sess.uncaptured_wildcards);
}

#[test]
fn a_new_variable_takes_the_next_identity_no_registered_one_holds() {
    let mut sess = empty();
    for taken in [1, 2, 4] {
        sess.register_var(InferVarId::new(taken), InferVarFlavour::BuilderReceiver);
    }
    let minted = [(); 3].map(|()| sess.new_var(InferVarFlavour::Invocation).0);
    assert_eq!(minted, [0, 3, 5]);
    assert_eq!(ids(&sess), [1, 2, 4, 0, 3, 5]);
    assert_eq!(sess.var_count(), 6);
}

#[test]
fn a_new_variable_has_no_bounds_and_no_marks() {
    let mut sess = empty();
    let id = sess.new_var(InferVarFlavour::BuilderReceiver);
    let var = sess.var(id).expect("registered");
    assert_eq!(var.id, id);
    assert_eq!(var.flavour, InferVarFlavour::BuilderReceiver);
    assert!(var.bounds.is_empty());
    assert!(var.instantiation.is_none() && var.capture.is_none());
    assert!(!var.throws && !var.reified && !var.only_input_types);
}

#[test]
fn registering_a_variable_again_keeps_what_is_known_of_it() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a], _) = session(db);
    let t = class(db, "T");
    sess.push_bound(a, Bound::lower(t, CALL));
    sess.incorporate(db, &Scripted::default());
    sess.register_var(a, InferVarFlavour::BuilderReceiver);
    assert_eq!(sess.var_count(), 1);
    let var = sess.var(a).expect("registered");
    assert_eq!(var.flavour, InferVarFlavour::Invocation);
    assert_eq!(var.bounds.lower, [Bound::lower(t, CALL)]);
}

#[test]
fn a_mark_is_set_on_its_variable_alone() {
    type Mark = fn(&mut InferenceSession<'_>, InferVarId);
    let marks: [(&str, Mark, [bool; 3]); 3] = [
        ("throws", |s, id| s.mark_throws(id), [true, false, false]),
        ("reified", |s, id| s.mark_reified(id), [false, true, false]),
        (
            "only input types",
            |s, id| s.mark_only_input_types(id),
            [false, false, true],
        ),
    ];
    let db = TestDb::new();
    for (name, mark, expected) in marks {
        let (mut sess, [a, b], _) = session(db.db());
        mark(&mut sess, a);
        // A variable the session doesn't hold takes no mark and gives no
        // error: a caller may have minimized it away.
        mark(&mut sess, InferVarId::new(9));
        let of = |id| {
            let v = sess.var(id).expect("registered");
            [v.throws, v.reified, v.only_input_types]
        };
        assert_eq!(of(a), expected, "{name}");
        assert_eq!(of(b), [false; 3], "{name}");
        assert_eq!(sess.var_count(), 2, "{name}");
    }
}

#[test]
fn a_capture_bound_is_kept_on_the_variable_it_names() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], _) = session(db);
    let upper = class(db, "Upper");
    let owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Box"]));
    let capture = CaptureOf {
        owner,
        index: 1,
        wildcard: TypeArg::Covariant(upper),
        declared: None,
        group: None,
    };
    sess.mark_captured(a, capture.clone());
    sess.mark_captured(InferVarId::new(9), capture);
    let kept = sess.var(a).and_then(|v| v.capture.as_ref()).expect("kept");
    assert_eq!((kept.owner, kept.index), (owner, 1));
    assert_eq!(kept.wildcard, TypeArg::Covariant(upper));
    assert_eq!(kept.declared, None);
    assert!(sess.var(b).expect("registered").capture.is_none());
}

#[test]
fn a_postponed_variable_has_one_alias_in_a_session() {
    let db = TestDb::new();
    let (mut sess, [_], _) = session(db.db());
    let [first, second] = [40, 41].map(InferVarId::new);
    assert_eq!(sess.known_postponed_alias(first), None);
    let alias = sess.postponed_alias(first);
    assert_eq!(alias, InferVarId::new(1));
    assert_eq!(
        sess.var(alias).map(|v| v.flavour),
        Some(InferVarFlavour::Invocation)
    );
    assert_eq!(sess.postponed_alias(first), alias);
    assert_eq!(sess.known_postponed_alias(first), Some(alias));
    assert_eq!(sess.known_postponed_alias(second), None);
    let other = sess.postponed_alias(second);
    let mut pairs: Vec<_> = sess.postponed_aliases().collect();
    pairs.sort_unstable();
    assert_eq!(pairs, [(first, alias), (second, other)]);
    assert_eq!(sess.var_count(), 3);
}

#[test]
fn each_joined_capture_site_of_a_session_is_its_own() {
    let mut sess = empty();
    let sites = [(); 3].map(|()| sess.next_joined_capture_site());
    assert_eq!(sites, [0, 1, 2].map(CaptureSite::JoinedArgument));
}

#[test]
fn a_violated_variable_is_recorded_once_in_the_order_found() {
    let db = TestDb::new();
    let (mut sess, [a, b], _) = session(db.db());
    for id in [b, a, b] {
        sess.record_declared_bound_violation(id);
    }
    assert_eq!(sess.declared_bound_violations, [b, a]);
}

#[test]
fn a_variable_type_has_the_flavour_it_was_registered_with() {
    let db = TestDb::new();
    let db = db.db();
    let mut sess = empty();
    let id = sess.new_var(InferVarFlavour::BuilderReceiver);
    let of = |id, flavour| Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull);
    assert_eq!(
        sess.var_type(db, id),
        of(id, InferVarFlavour::BuilderReceiver)
    );
    let foreign = InferVarId::new(9);
    assert_eq!(
        sess.var_type(db, foreign),
        of(foreign, InferVarFlavour::Invocation)
    );
}

/// Whether `α?` is `α` is the language's choice: Kotlin tells them apart
/// (K2's `T?` is the solution of `T`, made nullable) and Java doesn't.
#[test]
fn a_nullable_occurrence_is_its_variable_only_where_the_language_says_so() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a], [plain]) = session(db);
    let question = nullable(db, plain);
    let platform = Type::new(db, plain.kind(db).clone(), Nullability::Unknown);
    for (nullable_occurrences, t, var, nullable_var) in [
        (false, plain, Some(a), None),
        (false, platform, Some(a), None),
        (false, question, Some(a), None),
        (true, plain, Some(a), None),
        (true, platform, Some(a), None),
        (true, question, None, Some(a)),
    ] {
        let case = (nullable_occurrences, t.nullability(db));
        sess.nullable_occurrences = nullable_occurrences;
        assert_eq!(sess.var_of(db, t), var, "{case:?}");
        assert_eq!(sess.nullable_var_of(db, t), nullable_var, "{case:?}");
        assert_eq!(sess.any_var_of(db, t), Some(a), "{case:?}");
    }
}

#[test]
fn a_type_that_is_no_variable_of_the_session_denotes_none() {
    let db = TestDb::new();
    let db = db.db();
    let (_, _, [.., foreign]) = session::<3>(db);
    let (mut sess, _, [a]) = session(db);
    sess.nullable_occurrences = true;
    for t in [
        class(db, "T"),
        nullable(db, class(db, "T")),
        array(db, a),
        foreign,
        nullable(db, foreign),
    ] {
        assert_eq!(sess.var_of(db, t), None);
        assert_eq!(sess.nullable_var_of(db, t), None);
        assert_eq!(sess.any_var_of(db, t), None);
    }
}

#[test]
fn an_open_variable_is_neither_fixed_nor_left_to_the_enclosing_call() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b, c], _) = session(db);
    let policy = Scripted::default();
    let t = class(db, "T");
    sess.fix(db, &policy, b, t);
    let open = |sess: &InferenceSession<'_>| -> Vec<InferVarId> {
        sess.open_vars().map(|v| v.id).collect()
    };
    assert_eq!(open(&sess), [a, c]);
    sess.push_bound(c, Bound::lower(t, CALL));
    let mode = KotlinCompletionMode::PclaPostponedCall;
    sess.solve(db, &policy, CompletionMode::Kotlin(mode));
    // `a` has no bound at all, so the solve leaves it to the enclosing call.
    assert_eq!(fixed(&sess, a), None);
    assert_eq!(fixed(&sess, c), Some(t));
    assert!(open(&sess).is_empty());
}

#[test]
fn a_variable_outside_the_roots_is_looked_for_from_the_given_position_on() {
    let db = TestDb::new();
    let (sess, [a, b, c], _) = session(db.db());
    for (first, roots, outside) in [
        (0, vec![a, b, c], false),
        (0, vec![b, c], true),
        (1, vec![b, c], false),
        (1, vec![b], true),
        (1, vec![], true),
        (3, vec![], false),
        // A caller's count from before a minimization can be past the end.
        (4, vec![], false),
    ] {
        assert_eq!(
            sess.has_var_outside(first, &roots),
            outside,
            "from {first}, roots {roots:?}"
        );
    }
}

#[test]
fn an_unchecked_conversion_is_known_by_its_invocation() {
    let db = TestDb::new();
    let db = db.db();
    let [raw, list, other] = ["Raw", "List", "Other"].map(|n| class(db, n));
    let policy = Scripted {
        unchecked: vec![(raw, list)],
        subtypes: vec![(other, list)],
        ..Scripted::default()
    };
    for (owner, lhs, track, expected) in [
        (0, raw, true, [true, false]),
        (2, raw, true, [false, true]),
        (0, other, true, [false, false]),
        (2, raw, false, [false, false]),
    ] {
        let mut sess = empty();
        sess.current_owner = owner;
        sess.track_unchecked = track;
        for _ in 0..2 {
            let c = related(lhs, Rel::Compatible, list, BoundSource::Argument(3));
            assert!(sess.add_constraint(db, &policy, c));
        }
        let case = (owner, track);
        assert_eq!(
            [sess.is_unchecked(0), sess.is_unchecked(2)],
            expected,
            "{case:?}"
        );
        assert_eq!(sess.unchecked_conversion(), expected[0], "{case:?}");
        assert!(!sess.is_unchecked(1), "{case:?}");
    }
}
