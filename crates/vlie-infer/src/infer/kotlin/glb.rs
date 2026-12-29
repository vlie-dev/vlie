// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Order-independent greatest lower bound (intersection) for Kotlin upper
//! bounds.
//!
//! Computes a canonical meet over proper upper bounds: flattens nested
//! intersections (keeping definitely non-null `T & Any` intact), normalizes
//! component nullabilities to the meet nullability (`NotNull < Unknown <
//! Nullable`) so `I1?` intersected with `I2` yields non-null `I1 & I2` (a
//! subtype of non-null `I1`), and sorts candidates by a deterministic
//! structural key before minimizing so both equivalent-bound selection and
//! intersection component order are independent of arrival order (`REQ-2403`).

use std::fmt::Write as _;

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::kotlin_view;
use crate::subtype_checker::SubtypeChecker;

use super::super::constraints::collect_type_variable_owners;

/// Greatest lower bound (canonical minimal intersection) of Kotlin upper
/// bounds.
pub(super) fn resolve_upper_glb<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    uppers: &[Type<'db>],
) -> Type<'db> {
    if uppers.len() == 1 {
        return uppers[0];
    }

    let flattened = flatten_upper_bounds(db, uppers);
    let meet_null = meet_nullability(db, view, &flattened);

    let mut candidates: Vec<Type<'db>> = flattened
        .into_iter()
        .map(|ty| normalize_component_nullability(db, view, ty, meet_null))
        .collect();
    // Sort by a stable structural key before minimizing so equivalent bounds
    // always keep the same canonical representative and incomparable bounds
    // form identically ordered intersections regardless of arrival order.
    let mut keyed: Vec<(String, Type<'db>)> = candidates
        .drain(..)
        .map(|ty| (canonical_type_key(db, ty), ty))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.1 == b.1);

    let mut owners = FxHashSet::default();
    for &(_, ty) in &keyed {
        collect_type_variable_owners(db, ty, &mut owners);
    }
    let mut checker = SubtypeChecker::with_distinct_rigid(db, view, owners);
    let mut minimal: Vec<Type<'db>> = Vec::new();
    for (_, candidate) in keyed {
        if minimal
            .iter()
            .any(|&kept| checker.is_subtype(kept, candidate))
        {
            continue;
        }
        minimal.retain(|&kept| !checker.is_subtype(candidate, kept));
        minimal.push(candidate);
    }

    match minimal.as_slice() {
        [] => uppers[0],
        [only] => *only,
        _ => Type::new(
            db,
            TypeKind::Intersection(minimal.into_boxed_slice()),
            meet_null,
        ),
    }
}

/// Whether `ty` is Kotlin's definitely non-null intersection `T & Any`.
fn is_definitely_non_null<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let TypeKind::Intersection(parts) = ty.kind(db) else {
        return false;
    };
    matches!(
        &**parts,
        [inner, any]
            if any.is_bare(db, WellKnownType::KotlinAny)
                && matches!(inner.kind(db), TypeKind::TypeParam { .. })
    )
}

/// Flattens nested intersection upper bounds iteratively while preserving
/// definitely non-null `T & Any` intersections intact.
fn flatten_upper_bounds<'db>(db: &'db dyn Db, uppers: &[Type<'db>]) -> Vec<Type<'db>> {
    let mut out = Vec::with_capacity(uppers.len());
    let mut work: Vec<Type<'db>> = uppers.iter().rev().copied().collect();
    while let Some(cur) = work.pop() {
        db.unwind_if_revision_cancelled();
        if let TypeKind::Intersection(parts) = cur.kind(db)
            && !is_definitely_non_null(db, cur)
        {
            let outer_null = cur.nullability(db);
            for &part in parts.iter().rev() {
                let lifted = match outer_null {
                    Nullability::Nullable => part.or_null(db),
                    Nullability::Unknown if part.nullability(db) == Nullability::NotNull => {
                        part.with_top_nullability(db, Nullability::Unknown)
                    }
                    _ => part,
                };
                work.push(lifted);
            }
        } else {
            out.push(cur);
        }
    }
    out
}

/// Meet nullability of upper bounds: `NotNull < Unknown < Nullable`.
/// A non-null upper bound that cannot hold `null` makes the intersection
/// non-null; otherwise any platform bound yields `Unknown`; only when every
/// upper bound allows `null` does the meet remain `Nullable`.
fn meet_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    components: &[Type<'db>],
) -> Nullability {
    let mut has_unknown = false;
    for &ty in components {
        match ty.nullability(db) {
            Nullability::NotNull if !kotlin_view::holds_null(db, view, ty) => {
                return Nullability::NotNull;
            }
            Nullability::Unknown => has_unknown = true,
            Nullability::NotNull | Nullability::Nullable => {}
        }
    }
    if has_unknown {
        Nullability::Unknown
    } else {
        Nullability::Nullable
    }
}

/// Tightens `ty`'s nullability to `meet_null` so every component of a non-null
/// or platform intersection proves the corresponding non-null/platform
/// supertype in `SubtypeChecker`.
fn normalize_component_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    meet_null: Nullability,
) -> Type<'db> {
    match meet_null {
        Nullability::NotNull => {
            if ty.nullability(db) != Nullability::NotNull || kotlin_view::holds_null(db, view, ty) {
                kotlin_view::non_null(db, view, ty)
            } else {
                ty
            }
        }
        Nullability::Unknown => {
            if ty.nullability(db) == Nullability::Nullable {
                ty.with_top_nullability(db, Nullability::Unknown)
            } else {
                ty
            }
        }
        Nullability::Nullable => ty,
    }
}

/// Deterministic, stack-safe structural sort key for `Type<'db>` that never
/// depends on Salsa interning IDs or hash iteration order (`REQ-2403`).
fn canonical_type_key<'db>(db: &'db dyn Db, root: Type<'db>) -> String {
    enum Step<'db> {
        Ty(Type<'db>),
        Leave(Type<'db>),
        Lit(&'static str),
        Null(Nullability),
    }

    let mut out = String::new();
    let mut stack = vec![Step::Ty(root)];
    let mut visiting = FxHashSet::default();

    while let Some(step) = stack.pop() {
        db.unwind_if_revision_cancelled();
        match step {
            Step::Lit(text) => out.push_str(text),
            Step::Leave(ty) => {
                visiting.remove(&ty);
            }
            Step::Null(n) => match n {
                Nullability::NotNull => out.push('0'),
                Nullability::Unknown => out.push('1'),
                Nullability::Nullable => out.push('2'),
            },
            Step::Ty(ty) => {
                if !visiting.insert(ty) {
                    out.push_str("<cycle>");
                    continue;
                }
                stack.push(Step::Leave(ty));
                stack.push(Step::Null(ty.nullability(db)));
                match ty.kind(db) {
                    TypeKind::Error => out.push_str("E#"),
                    TypeKind::Never => out.push_str("N#"),
                    TypeKind::Unit => out.push_str("U#"),
                    TypeKind::Primitive(p) => {
                        let _ = write!(out, "P:{p:?}#");
                    }
                    TypeKind::IntegerLiteral(c) => {
                        let _ = write!(out, "L:{}:{:?}#", c.unsigned, c.value);
                    }
                    TypeKind::TypeParam { owner, index } => {
                        let fqn = owner.fqn(db);
                        let _ = write!(
                            out,
                            "TP:{}.{}:{index}#",
                            fqn.package,
                            fqn.class_path.join(".")
                        );
                    }
                    TypeKind::InferVar { id, flavour } => {
                        let _ = write!(out, "V:{}:{flavour:?}#", id.0);
                    }
                    TypeKind::Applied { base, args, outer } => {
                        let fqn = base.fqn(db);
                        let _ = write!(out, "A:{}.{}", fqn.package, fqn.class_path.join("."));
                        stack.push(Step::Lit("#"));
                        if let Some(enclosing) = outer {
                            stack.push(Step::Ty(*enclosing));
                            stack.push(Step::Lit("@"));
                        }
                        if !args.is_empty() {
                            stack.push(Step::Lit(">"));
                            for (i, arg) in args.iter().enumerate().rev() {
                                if i + 1 < args.len() {
                                    stack.push(Step::Lit(","));
                                }
                                match arg {
                                    TypeArg::Invariant(t) => {
                                        stack.push(Step::Ty(*t));
                                        stack.push(Step::Lit("="));
                                    }
                                    TypeArg::Covariant(t) => {
                                        stack.push(Step::Ty(*t));
                                        stack.push(Step::Lit("+"));
                                    }
                                    TypeArg::Contravariant(t) => {
                                        stack.push(Step::Ty(*t));
                                        stack.push(Step::Lit("-"));
                                    }
                                    TypeArg::Star => stack.push(Step::Lit("*")),
                                }
                            }
                            stack.push(Step::Lit("<"));
                        }
                    }
                    TypeKind::Array(elem) => {
                        out.push_str("Arr[");
                        stack.push(Step::Lit("]#"));
                        stack.push(Step::Ty(*elem));
                    }
                    TypeKind::Function {
                        receiver,
                        params,
                        ret,
                        suspend,
                    } => {
                        let _ = write!(out, "F{suspend}(");
                        stack.push(Step::Lit("#"));
                        stack.push(Step::Ty(*ret));
                        stack.push(Step::Lit(")->"));
                        for (i, param) in params.iter().enumerate().rev() {
                            if i + 1 < params.len() {
                                stack.push(Step::Lit(","));
                            }
                            stack.push(Step::Ty(*param));
                        }
                        if let Some(recv) = receiver {
                            if !params.is_empty() {
                                stack.push(Step::Lit(";"));
                            }
                            stack.push(Step::Ty(*recv));
                        }
                    }
                    TypeKind::Intersection(parts) => {
                        out.push_str("I(");
                        stack.push(Step::Lit(")#"));
                        for (i, part) in parts.iter().enumerate().rev() {
                            if i + 1 < parts.len() {
                                stack.push(Step::Lit("&"));
                            }
                            stack.push(Step::Ty(*part));
                        }
                    }
                    TypeKind::Flexible { lower, upper } => {
                        out.push_str("Fl(");
                        stack.push(Step::Lit(")#"));
                        stack.push(Step::Ty(*upper));
                        stack.push(Step::Lit(".."));
                        stack.push(Step::Ty(*lower));
                    }
                    TypeKind::Alias {
                        alias_id,
                        expansion,
                    } => {
                        let fqn = alias_id.fqn(db);
                        let _ = write!(out, "Al:{}.{}=", fqn.package, fqn.class_path.join("."));
                        stack.push(Step::Lit("#"));
                        stack.push(Step::Ty(*expansion));
                    }
                    TypeKind::Captured {
                        owner,
                        index,
                        upper,
                        lower,
                        site,
                        siblings,
                    } => {
                        let fqn = owner.fqn(db);
                        let _ = write!(
                            out,
                            "Cap:{}.{}:{index}:{site:?}(",
                            fqn.package,
                            fqn.class_path.join(".")
                        );
                        stack.push(Step::Lit(")#"));
                        let own = (*upper, *lower);
                        for (i, (upper, lower)) in std::iter::once(own)
                            .chain(siblings.iter().map(|s| (s.upper, s.lower)))
                            .enumerate()
                        {
                            if i > 0 {
                                stack.push(Step::Lit("~"));
                            }
                            if let Some(lo) = lower {
                                stack.push(Step::Ty(lo));
                                stack.push(Step::Lit("|"));
                            }
                            stack.push(Step::Ty(upper));
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use vlie_def::ClassViewKey;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

    use crate::TypePrinter;
    use crate::subtype_checker::SubtypeChecker;

    use super::super::super::bounds::{Bound, BoundSource};
    use super::super::super::{CompletionMode, InferenceSession, KotlinCompletionMode};
    use super::super::KotlinPolicy;
    use super::resolve_upper_glb;

    fn applied<'db>(
        db: &'db dyn vlie_salsa::Db,
        base: TypeId<'db>,
        args: Vec<TypeArg<'db>>,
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

    /// `resolve_upper_glb` is canonical and independent of arrival order for
    /// incomparable bounds, mutually subtype-compatible bounds, and mixed
    /// nullable / platform / non-null upper bounds, normalizing component
    /// nullability so `I1? & I2` proves subtype of non-null `I1`.
    #[test]
    fn upper_glb_is_canonical_across_permutations_and_normalizes_meet_nullability() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "interface I1
             interface I2
             interface I3
             class Consumer<in T>",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file_id);
        let lookup = |name: &str| {
            vlie_def::workspace_type_index(db)
                .lookup("", name)
                .first()
                .copied()
                .expect("declared in fixture")
        };
        let i1_id = lookup("I1");
        let i2_id = lookup("I2");
        let i3_id = lookup("I3");
        let consumer = lookup("Consumer");

        let i1 = applied(db, i1_id, vec![], Nullability::NotNull);
        let i1_null = applied(db, i1_id, vec![], Nullability::Nullable);
        let i1_plat = applied(db, i1_id, vec![], Nullability::Unknown);
        let i2 = applied(db, i2_id, vec![], Nullability::NotNull);
        let i2_null = applied(db, i2_id, vec![], Nullability::Nullable);
        let i2_plat = applied(db, i2_id, vec![], Nullability::Unknown);
        let i3 = applied(db, i3_id, vec![], Nullability::NotNull);

        fn solve_uppers<'db>(
            db: &'db dyn vlie_salsa::Db,
            view: ClassViewKey<'db>,
            consumer: TypeId<'db>,
            uppers: &[Type<'db>],
        ) -> Type<'db> {
            let mut sess = InferenceSession::new(view);
            sess.nullable_occurrences = true;
            let t = sess.new_var(InferVarFlavour::Invocation);
            sess.set_return_type(applied(
                db,
                consumer,
                vec![TypeArg::Invariant(sess.var_type(db, t))],
                Nullability::NotNull,
            ));
            for (k, &u) in uppers.iter().enumerate() {
                sess.push_bound(t, Bound::upper(u, BoundSource::Argument(k as u16)));
            }
            sess.solve(
                db,
                &KotlinPolicy,
                CompletionMode::Kotlin(KotlinCompletionMode::Full),
            );
            assert!(!sess.inconsistent);
            sess.var(t).and_then(|v| v.instantiation).expect("solved")
        }

        // 1. Incomparable bounds `[I1, I2]` and `[I2, I1]` produce bit-for-bit
        //    identical interned `Type` values and printed forms.
        let forward = solve_uppers(db, view, consumer, &[i1, i2]);
        let reversed = solve_uppers(db, view, consumer, &[i2, i1]);
        assert_eq!(forward, reversed);
        assert_eq!(
            TypePrinter::new(db).display_type(forward),
            TypePrinter::new(db).display_type(reversed)
        );
        assert_eq!(TypePrinter::new(db).display_type(forward), "I1 & I2");

        // All 6 permutations of `[I1, I2, I3]` produce the exact same type.
        let expected_three = resolve_upper_glb(db, view, &[i1, i2, i3]);
        for perm in [
            [i1, i3, i2],
            [i2, i1, i3],
            [i2, i3, i1],
            [i3, i1, i2],
            [i3, i2, i1],
        ] {
            assert_eq!(resolve_upper_glb(db, view, &perm), expected_three);
        }

        // 2. Mixed nullable `I1?` and non-null `I2` yields non-null `I1 & I2`
        //    whose `I1` component is non-null, proving subtype of non-null `I1`.
        let mixed_a = solve_uppers(db, view, consumer, &[i1_null, i2]);
        let mixed_b = solve_uppers(db, view, consumer, &[i2, i1_null]);
        assert_eq!(mixed_a, mixed_b);
        assert_eq!(mixed_a, forward);
        let mut checker = SubtypeChecker::new(db, view);
        assert!(
            checker.is_subtype(mixed_a, i1),
            "I1? & I2 must normalize to non-null I1 & I2 and satisfy <: I1"
        );
        assert!(checker.is_subtype(mixed_a, i2));

        // 3. Platform `I1!` and non-null `I2` normalizes to non-null `I1 & I2`.
        assert_eq!(solve_uppers(db, view, consumer, &[i1_plat, i2]), forward);
        assert_eq!(solve_uppers(db, view, consumer, &[i2, i1_plat]), forward);

        // 4. Nullable `I1?` and platform `I2!` normalizes to platform `I1! & I2!`.
        let plat_a = resolve_upper_glb(db, view, &[i1_null, i2_plat]);
        let plat_b = resolve_upper_glb(db, view, &[i2_plat, i1_null]);
        assert_eq!(plat_a, plat_b);
        assert_eq!(plat_a.nullability(db), Nullability::Unknown);
        let TypeKind::Intersection(parts) = plat_a.kind(db) else {
            panic!("expected platform intersection, got {plat_a:?}");
        };
        assert_eq!(&**parts, &[i1_plat, i2_plat]);

        // 5. All-nullable `I1?` and `I2?` stays nullable `(I1? & I2?)?`.
        let all_null_a = resolve_upper_glb(db, view, &[i1_null, i2_null]);
        let all_null_b = resolve_upper_glb(db, view, &[i2_null, i1_null]);
        assert_eq!(all_null_a, all_null_b);
        assert_eq!(all_null_a.nullability(db), Nullability::Nullable);

        // 6. Mutually subtype-compatible bounds (`kotlin.collections.List` and
        //    `java.util.List`) pick the same canonical representative in either order.
        let kt_list = applied(
            db,
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("kotlin.collections", &["List"]),
            ),
            vec![],
            Nullability::NotNull,
        );
        let java_list = applied(
            db,
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("java.util", &["List"]),
            ),
            vec![],
            Nullability::NotNull,
        );
        let eq_a = resolve_upper_glb(db, view, &[kt_list, java_list]);
        let eq_b = resolve_upper_glb(db, view, &[java_list, kt_list]);
        assert_eq!(eq_a, eq_b);
    }
}
