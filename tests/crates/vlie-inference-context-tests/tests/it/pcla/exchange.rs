// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The body's variables and constraints in a candidate's own system, and the
//! candidate's constraints and solutions in the body's terms.

use rustc_hash::FxHashSet;
use vlie_inference_constraints::{Bound, BoundKind, BoundSource, InferenceSession};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::pcla::{
    candidate_var, export_bounds, import_bounds, substitutions, translate_type,
};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind,
};
use vlie_type_views::kotlin_view::builtin;

use super::{
    applied, boxed, class, equal, in_body, local, lower, not_null, open, platform, record,
    unresolved, upper, variable,
};
use crate::support::{call_of, context, java};

fn session<'db>(ctx: &InferenceContext<'db>) -> InferenceSession<'db> {
    let mut session = InferenceSession::new(ctx.view);
    session.nullable_occurrences = true;
    session
}

/// The bounds queued for the candidate's variable `id`, without sources.
fn queued<'db>(session: &InferenceSession<'db>, id: InferVarId) -> Vec<(BoundKind, Type<'db>)> {
    session
        .queued_bounds_for(id)
        .map(|bound| (bound.kind, bound.ty))
        .collect()
}

/// A body variable with its variable in `session`.
fn aliased<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    name: &str,
) -> (InferVarId, InferVarId) {
    let external = variable(ctx, name);
    (external, session.postponed_alias(external))
}

#[test]
fn a_candidate_has_one_variable_for_each_parameter_of_a_call() {
    in_body(|ctx| {
        let mut session = session(ctx);
        let call = call_of(ctx, "first");
        let a = candidate_var(ctx, &mut session, Some(call), 0);
        let b = candidate_var(ctx, &mut session, Some(call), 255);
        assert_ne!(a, b);
        assert_eq!(candidate_var(ctx, &mut session, Some(call), 0), a);
        for (slot, id) in [(0, a), (255, b)] {
            let external = ctx.pcla.variable(call, slot);
            assert_eq!(session.known_postponed_alias(external), Some(id), "{slot}");
        }
        for id in [a, b] {
            let flavour = session.var(id).map(|var| var.flavour);
            assert_eq!(flavour, Some(InferVarFlavour::Invocation));
        }
    });
}

#[test]
fn a_parameter_without_a_stable_identity_gets_a_fresh_variable_each_time() {
    in_body(|ctx| {
        let mut session = session(ctx);
        let call = call_of(ctx, "first");
        let cases = [(None, 0), (None, 0), (Some(call), 256), (Some(call), 256)];
        let ids = cases.map(|(call, index)| candidate_var(ctx, &mut session, call, index));
        assert_eq!(ids.iter().collect::<FxHashSet<_>>().len(), 4);
        assert_eq!(session.postponed_aliases().count(), 0);
        assert_eq!(session.vars().len(), 4);
    });
}

#[test]
fn a_translated_type_brings_the_constraints_connected_to_its_variables() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let (named, related, apart) = (
            variable(ctx, "first"),
            variable(ctx, "second"),
            variable(ctx, "sibling"),
        );
        record(ctx, named, lower(boxed(ctx, open(ctx, related))));
        record(ctx, related, upper(left));
        record(ctx, apart, lower(left));

        let mut session = session(ctx);
        let ty = boxed(ctx, open(ctx, named));
        let translated = translate_type(ctx, &mut session, ty);
        let alias = |id| session.known_postponed_alias(id);
        let (named, related) = (
            alias(named).expect("the named variable"),
            alias(related).expect("the related variable"),
        );
        assert_eq!(alias(apart), None);
        assert_eq!(translated, boxed(ctx, local(ctx, named)));
        assert_eq!(
            queued(&session, named),
            [(BoundKind::Lower, boxed(ctx, local(ctx, related)))]
        );
        assert_eq!(queued(&session, related), [(BoundKind::Upper, left)]);

        // Everything is there now, so nothing comes again.
        assert_eq!(translate_type(ctx, &mut session, ty), translated);
        assert_eq!(session.vars().len(), 2);
        assert_eq!(session.pending_bounds().count(), 2);
    });
}

#[test]
fn an_occurrence_keeps_its_nullability_in_the_candidate() {
    in_body(|ctx| {
        let mut session = session(ctx);
        let (external, id) = aliased(ctx, &mut session, "first");
        let (outside, inside) = (open(ctx, external), local(ctx, id));
        for (ty, expected) in [
            (outside, inside),
            (outside.or_null(ctx.db), inside.or_null(ctx.db)),
            (platform(ctx, outside), platform(ctx, inside)),
            (class(ctx, "Left"), class(ctx, "Left")),
            // A variable of the candidate itself.
            (inside, inside),
        ] {
            assert_eq!(translate_type(ctx, &mut session, ty), expected, "{ty:?}");
        }
    });
}

/// A joined call's own system holds its variable and its constraints already.
#[test]
fn a_variable_the_candidate_has_brings_no_constraint_again() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let (known, related) = (variable(ctx, "first"), variable(ctx, "second"));
        record(ctx, known, lower(left));
        record(ctx, related, lower(open(ctx, known)));
        let mut session = session(ctx);
        let (_, known) = aliased(ctx, &mut session, "first");
        translate_type(ctx, &mut session, open(ctx, variable(ctx, "first")));
        assert_eq!(session.pending_bounds().count(), 0);
        // One that is new brings its own, though not those of the other.
        let translated = translate_type(ctx, &mut session, open(ctx, related));
        let related = session
            .known_postponed_alias(related)
            .expect("the related variable");
        assert_eq!(translated, local(ctx, related));
        assert_eq!(
            queued(&session, related),
            [(BoundKind::Lower, local(ctx, known))]
        );
        assert_eq!(queued(&session, known), []);
    });
}

#[test]
fn an_unresolved_bound_of_the_body_stays_out_of_the_candidate() {
    in_body(|ctx| {
        let id = variable(ctx, "first");
        let left = class(ctx, "Left");
        let bounds = [(id, lower(unresolved(ctx))), (id, lower(left))];
        let call = call_of(ctx, "first");
        ctx.pcla.commit_candidate(ctx.db, call, &[], 1, &bounds);
        let mut session = session(ctx);
        translate_type(ctx, &mut session, open(ctx, id));
        let id = session.known_postponed_alias(id).expect("the variable");
        assert_eq!(queued(&session, id), [(BoundKind::Lower, left)]);
    });
}

/// The order of the variables decides which is solved first: a class type's
/// arguments come before its enclosing type, a warning last.
#[test]
fn the_variables_of_a_type_are_allocated_in_written_order() {
    in_body(|ctx| {
        let call = call_of(ctx, "outer");
        let ids = [0, 1, 2, 3, 4].map(|slot| ctx.pcla.variable(call, slot));
        let [a, b, c, d, e] = ids.map(|id| open(ctx, id));
        let TypeKind::Applied { base, .. } = class(ctx, "Box").kind(ctx.db) else {
            panic!("Box is a class");
        };
        let function = TypeKind::Function {
            receiver: Some(a),
            params: Box::new([boxed(ctx, b)]),
            ret: c,
            suspend: false,
        };
        let kind = TypeKind::Applied {
            base: *base,
            args: Box::new([TypeArg::Invariant(not_null(ctx, function))]),
            outer: Some(boxed(ctx, d)),
        };
        let origin = vlie_type_model::WarningEnhancementOrigin::JavaAnnotation;
        let ty = not_null(ctx, kind).with_warning_enhancement(ctx.db, e, origin);
        let mut session = session(ctx);
        translate_type(ctx, &mut session, ty);
        let locals = ids.map(|id| session.known_postponed_alias(id).map(|id| id.0));
        assert_eq!(locals, [0, 1, 2, 3, 4].map(Some));
    });
}

#[test]
fn a_recorded_bound_goes_to_the_variable_of_its_parameter() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let call = call_of(ctx, "first");
        let mut session = session(ctx);
        let ids = [0, 1].map(|_| session.new_var(InferVarFlavour::Invocation));
        let recorded = [
            (ctx.pcla.variable(call, 1), lower(left)),
            (ctx.pcla.variable(call, 0), upper(right)),
            // The candidate has no third parameter.
            (ctx.pcla.variable(call, 2), lower(left)),
        ];
        import_bounds(ctx, &mut session, &ids, &recorded, None);
        assert_eq!(queued(&session, ids[0]), [(BoundKind::Upper, right)]);
        assert_eq!(queued(&session, ids[1]), [(BoundKind::Lower, left)]);
        assert_eq!(session.pending_bounds().count(), 2);
    });
}

#[test]
fn a_recorded_bound_goes_to_the_variable_that_stands_for_it() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let mut session = session(ctx);
        let unused = session.new_var(InferVarFlavour::Invocation);
        let (known, known_local) = aliased(ctx, &mut session, "first");
        // A variable of the body brings what the body says of it.
        let body = variable(ctx, "second");
        record(ctx, body, upper(right));
        let recorded = [(known, lower(left)), (body, lower(left))];
        import_bounds(ctx, &mut session, &[unused], &recorded, None);
        let body = session.known_postponed_alias(body).expect("the variable");
        assert_eq!(queued(&session, unused), []);
        assert_eq!(queued(&session, known_local), [(BoundKind::Lower, left)]);
        assert_eq!(
            queued(&session, body),
            [(BoundKind::Upper, right), (BoundKind::Lower, left)]
        );
    });
}

#[test]
fn an_imported_bound_keeps_its_source_unless_the_enclosing_argument_is_given() {
    for (given, expected) in [
        (None, BoundSource::BuilderBody(4)),
        (Some(BoundSource::Argument(2)), BoundSource::Argument(2)),
    ] {
        in_body(|ctx| {
            let left = class(ctx, "Left");
            let mut session = session(ctx);
            let id = session.new_var(InferVarFlavour::Invocation);
            let bound = Bound::lower(left, BoundSource::BuilderBody(4));
            let array_of_error = not_null(ctx, TypeKind::Array(Type::new_error(ctx.db)));
            let recorded = [
                (InferVarId::new(0), lower(array_of_error)),
                (InferVarId::new(0), bound),
            ];
            import_bounds(ctx, &mut session, &[id], &recorded, given);
            assert_eq!(
                session.queued_bounds_for(id).collect::<Vec<_>>(),
                [Bound::lower(left, expected)]
            );
        });
    }
}

#[test]
fn an_imported_bound_names_the_candidates_own_variables() {
    in_body(|ctx| {
        let mut session = session(ctx);
        let (_, id) = aliased(ctx, &mut session, "first");
        let other = variable(ctx, "second");
        let recorded = [(variable(ctx, "first"), lower(boxed(ctx, open(ctx, other))))];
        import_bounds(ctx, &mut session, &[], &recorded, None);
        let other = session.known_postponed_alias(other).expect("the variable");
        assert_eq!(
            queued(&session, id),
            [(BoundKind::Lower, boxed(ctx, local(ctx, other)))]
        );
    });
}

/// Java has no builder inference: a bound that names an open variable of the
/// body says nothing to its call.
#[test]
fn a_java_call_imports_only_proper_bounds() {
    let (db, file) = java("class A { void f() { g(); } } class Box<T> {}");
    let ctx = context(db.db(), file, 0);
    let id = ctx.pcla.variable(call_of(&ctx, "g"), 0);
    let mut session = InferenceSession::new(ctx.view);
    let own = session.new_var(InferVarFlavour::Invocation);
    let proper = boxed(&ctx, class(&ctx, "A"));
    let recorded = [
        (id, lower(open(&ctx, id))),
        (id, lower(boxed(&ctx, open(&ctx, id)))),
        (id, lower(boxed(&ctx, unresolved(&ctx)))),
        (id, lower(proper)),
    ];
    import_bounds(&ctx, &mut session, &[own], &recorded, None);
    assert_eq!(queued(&session, own), [(BoundKind::Lower, proper)]);
}

/// The bounds `export_bounds` gives once `session` has reduced its own.
fn exported<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
) -> Vec<(InferVarId, Bound<'db>)> {
    session.incorporate(ctx.db, &KotlinPolicy);
    assert!(!session.inconsistent);
    export_bounds(ctx, session)
}

#[test]
fn a_candidate_exports_its_direct_bounds_with_their_sources() {
    in_body(|ctx| {
        let (left, base) = (class(ctx, "Left"), class(ctx, "Base"));
        let mut session = session(ctx);
        let (external, id) = aliased(ctx, &mut session, "first");
        let bounds = [
            Bound::lower(left, BoundSource::Argument(1)),
            Bound::upper(base, BoundSource::DeclaredBound),
        ];
        for bound in bounds {
            session.push_bound(id, bound);
        }
        // A bound that waits for incorporation isn't reduced yet.
        assert_eq!(export_bounds(ctx, &session), []);
        assert_eq!(
            exported(ctx, &mut session),
            bounds.map(|bound| (external, bound))
        );
    });
}

/// A bound the candidate derived from a declared one is as derived as any.
#[test]
fn the_source_of_a_bound_tells_whether_it_was_derived() {
    in_body(|ctx| {
        for (source, direct) in [
            (BoundSource::DeclaredBound, true),
            (BoundSource::Argument(0), true),
            (BoundSource::ExpectedType, true),
            (BoundSource::Receiver, true),
            (BoundSource::BuilderBody(3), true),
            (BoundSource::Explicit, true),
            (BoundSource::Incorporated, false),
            (BoundSource::IncorporatedFromDeclaredBound, false),
        ] {
            let mut session = session(ctx);
            let (external, id) = aliased(ctx, &mut session, "first");
            let bound = Bound::lower(class(ctx, "Left"), source);
            session.push_bound(id, bound);
            let expected: Vec<_> = direct.then_some((external, bound)).into_iter().collect();
            assert_eq!(exported(ctx, &mut session), expected, "{source:?}");
        }
    });
}

/// The enclosing body derives the consequences again from all its bounds.
#[test]
fn a_candidate_exports_no_bound_that_incorporation_derived() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let mut session = session(ctx);
        let (first, a) = aliased(ctx, &mut session, "first");
        let (second, b) = aliased(ctx, &mut session, "second");
        session.push_bound(a, lower(left));
        session.push_bound(a, upper(local(ctx, b)));
        let exported = exported(ctx, &mut session);
        let derived = session.var(b).is_some_and(|var| {
            var.bounds
                .lower
                .iter()
                .any(|bound| bound.ty == left && bound.source == BoundSource::Incorporated)
        });
        assert!(derived, "the candidate knows that Left is below the second");
        assert!(exported.contains(&(first, lower(left))));
        assert!(exported.contains(&(first, upper(open(ctx, second)))));
        assert!(
            !exported
                .iter()
                .any(|(id, bound)| *id == second && bound.ty == left)
        );
    });
}

#[test]
fn an_exported_bound_names_the_bodys_variables_at_their_nullability() {
    in_body(|ctx| {
        let mut session = session(ctx);
        let (first, a) = aliased(ctx, &mut session, "first");
        let (second, b) = aliased(ctx, &mut session, "second");
        let inside = local(ctx, b).or_null(ctx.db);
        session.push_bound(a, lower(boxed(ctx, inside)));
        let outside = open(ctx, second).or_null(ctx.db);
        assert_eq!(
            exported(ctx, &mut session),
            [(first, lower(boxed(ctx, outside)))]
        );
    });
}

/// What only the candidate knows, such as a variable of its own, is of no
/// use in the body.
#[test]
fn a_bound_that_only_the_candidate_can_read_is_not_exported() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let TypeKind::Applied { base, .. } = left.kind(ctx.db) else {
            panic!("Left is a class");
        };
        let capture = TypeKind::Captured {
            owner: *base,
            index: 0,
            upper: left,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        };
        let mut session = session(ctx);
        let (_, id) = aliased(ctx, &mut session, "first");
        let own = session.new_var(InferVarFlavour::Invocation);
        session.push_bound(own, lower(left));
        for ty in [
            boxed(ctx, local(ctx, own)),
            boxed(ctx, unresolved(ctx)),
            boxed(ctx, not_null(ctx, capture)),
        ] {
            let mut session = session.clone();
            session.push_bound(id, lower(ty));
            session.incorporate(ctx.db, &KotlinPolicy);
            let known = session.var(id).map(|var| var.bounds.lower.len());
            assert_eq!(known, Some(1), "{ty:?}");
            assert_eq!(export_bounds(ctx, &session), [], "{ty:?}");
        }
    });
}

#[test]
fn the_solutions_are_named_by_the_bodys_variables_in_their_order() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let mut session = session(ctx);
        // Allocated in the other order, and one that stays open.
        let (second, b) = aliased(ctx, &mut session, "sibling");
        aliased(ctx, &mut session, "second");
        let (first, a) = aliased(ctx, &mut session, "first");
        assert!(first < second);
        let own = session.new_var(InferVarFlavour::Invocation);
        for (id, ty) in [(b, right), (a, left), (own, left)] {
            session.fix(ctx.db, &KotlinPolicy, id, ty);
        }
        assert_eq!(
            substitutions(ctx, &session, None),
            [(first, left), (second, right)]
        );
        let evidence: FxHashSet<_> = [b, own].into_iter().collect();
        assert_eq!(
            substitutions(ctx, &session, Some(&evidence)),
            [(second, right)]
        );
        assert_eq!(
            substitutions(ctx, &session, Some(&FxHashSet::default())),
            []
        );
    });
}

#[test]
fn a_solution_is_published_once_it_is_proper_and_resolved() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let mut session = session(ctx);
        let (first, a) = aliased(ctx, &mut session, "first");
        let (second, b) = aliased(ctx, &mut session, "second");
        session.fix(ctx.db, &KotlinPolicy, a, boxed(ctx, local(ctx, b)));
        assert_eq!(substitutions(ctx, &session, None), []);
        session.fix(ctx.db, &KotlinPolicy, b, left);
        assert_eq!(
            substitutions(ctx, &session, None),
            [(first, boxed(ctx, left)), (second, left)]
        );
        for ty in [unresolved(ctx), Type::new_error(ctx.db)] {
            let mut session = self::session(ctx);
            let (_, id) = aliased(ctx, &mut session, "first");
            session.fix(ctx.db, &KotlinPolicy, id, ty);
            assert_eq!(substitutions(ctx, &session, None), [], "{ty:?}");
        }
    });
}

/// `kotlin.Any` has no declaration without the standard library, which is no
/// reason to lose it.
#[test]
fn the_builtin_any_is_exchanged_like_every_type() {
    in_body(|ctx| {
        let any = builtin(ctx.db, ctx.view, "Any");
        assert_eq!(any.nullability(ctx.db), Nullability::NotNull);
        let id = variable(ctx, "first");
        record(ctx, id, equal(any));
        let mut session = session(ctx);
        translate_type(ctx, &mut session, open(ctx, id));
        let local = session.known_postponed_alias(id).expect("the variable");
        assert_eq!(queued(&session, local), [(BoundKind::Equal, any)]);
        let bounds = exported(ctx, &mut session);
        assert_eq!(bounds.len(), 1);
        assert_eq!((bounds[0].0, bounds[0].1.ty), (id, any));
        session.fix(ctx.db, &KotlinPolicy, local, any);
        assert_eq!(substitutions(ctx, &session, None), [(id, any)]);
    });
}

#[test]
fn a_star_argument_crosses_unchanged() {
    in_body(|ctx| {
        let star = applied(ctx, "Box", Box::new([TypeArg::Star]));
        let mut session = session(ctx);
        let (external, id) = aliased(ctx, &mut session, "first");
        assert_eq!(translate_type(ctx, &mut session, star), star);
        session.push_bound(id, lower(star));
        assert_eq!(exported(ctx, &mut session), [(external, lower(star))]);
    });
}
