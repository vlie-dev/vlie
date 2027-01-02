// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When an invocation's return type resolves before it meets its target
//! (JLS §18.5.2.1).

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::InferenceSession;
use vlie_inference_constraints::constraints::collect_type_variable_owners;
use vlie_salsa::Db;
use vlie_type_model::{CaptureSite, InferVarId, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::override_return::raw_unchecked_conversion;
use vlie_type_relations::subtype_checker::primitives::is_boxed_class;

use crate::upper_bounds::{common_supertypes, enclosing_types, nominal_bounds};

/// JLS 18.5.2.1's third case: whether the variable `var`, an invocation's
/// whole return type, must be resolved from the bound set `sess` before the
/// return type meets `target`, as javac's `needsEagerInstantiation` decides.
/// It must when `target` is primitive and a wrapper class is among `var`'s
/// bounds; when `target` is a reference type no wildcard parameterizes and
/// an equality or lower bound of `var` is wildcard-parameterized, or two
/// proper lower bounds give one generic class different parameterizations
/// (`ArrayList<String>` and `ArrayList<Integer>`); and when `target`
/// parameterizes a class `var`'s equality or lower bound reaches only raw
/// ([`raw_unchecked_conversion`]), as a raw `Sub` does the `Base` of `class
/// Sub<X> extends Base<String>` (JLS 4.8).
/// Each is a bound set where `‹α → T›` wouldn't preserve completeness, so the
/// enclosing inference meets the capture of `var`'s instantiation instead.
///
/// `target` may mention the enclosing invocation's type parameters; only its
/// shape is read.
pub fn needs_eager_resolution<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: InferVarId,
    target: Type<'db>,
) -> bool {
    let Some(v) = sess.var(var) else {
        return false;
    };
    if matches!(target.kind(db), TypeKind::Primitive(_)) {
        return v.bounds.all().any(|b| unboxes(db, sess.view, b.ty));
    }
    let eq_or_lower = || v.bounds.equal.iter().chain(&v.bounds.lower).map(|b| b.ty);
    if !wildcard_parameterized(db, target) {
        if eq_or_lower().any(|t| wildcard_parameterized(db, t)) {
            return true;
        }
        let mut proper_lowers: Vec<Type<'db>> = v.bounds.lower.iter().map(|b| b.ty).collect();
        proper_lowers.retain(|t| sess.is_ground(db, *t));
        if have_different_parameterizations(db, sess.view, &proper_lowers) {
            return true;
        }
    }
    // The bound that reaches `target`'s class only raw is the one that
    // converts to `target` by unchecked conversion alone.
    matches!(target.kind(db), TypeKind::Applied { .. })
        && eq_or_lower().any(|t| raw_unchecked_conversion(db, sess.view, t, target))
}

/// Whether `t` is a wrapper class, or a type variable, a capture or an
/// intersection one bounds (javac's `Types.unboxedType`).
fn unboxes<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, t: Type<'db>) -> bool {
    nominal_bounds(db, view, t)
        .into_iter()
        .any(|t| match t.kind(db) {
            TypeKind::Applied { base, .. } => PrimitiveType::ALL
                .iter()
                .any(|p| is_boxed_class(*p, base, db)),
            _ => false,
        })
}

/// Whether capture conversion changes `t`: a wildcard is among its arguments
/// or those of a type that encloses it.
fn wildcard_parameterized<'db>(db: &'db dyn Db, t: Type<'db>) -> bool {
    // A method reference's return type below Java 26 bounds the variable with
    // its wildcards uncaptured, which its captures' site records.
    let uncaptured = |a: &TypeArg<'db>| match a {
        TypeArg::Invariant(t) => matches!(
            t.kind(db),
            TypeKind::Captured {
                site: CaptureSite::MethodReference(_),
                ..
            }
        ),
        TypeArg::Covariant(_) | TypeArg::Contravariant(_) | TypeArg::Star => true,
    };
    enclosing_types(db, t).any(|t| match t.kind(db) {
        TypeKind::Applied { args, .. } => args.iter().any(uncaptured),
        _ => false,
    })
}

/// Whether two of `types` reach one generic class of their least upper bound
/// by different parameterizations. A declared type variable in them is a fixed
/// type: `List<T>` and `List<String>` are different.
fn have_different_parameterizations<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    types: &[Type<'db>],
) -> bool {
    let mut owners = FxHashSet::default();
    for t in types {
        collect_type_variable_owners(db, *t, &mut owners);
    }
    let mut checker = SubtypeChecker::with_distinct_rigid(db, view, owners);
    types.iter().enumerate().any(|(i, &a)| {
        types[i + 1..].iter().any(|&b| {
            common_supertypes(db, view, a, b)
                .into_iter()
                .any(|(of_a, of_b)| {
                    let (of_a, of_b) = (
                        of_a.with_nullability_stripped(db),
                        of_b.with_nullability_stripped(db),
                    );
                    !(checker.is_subtype(of_a, of_b) && checker.is_subtype(of_b, of_a))
                })
        })
    })
}
