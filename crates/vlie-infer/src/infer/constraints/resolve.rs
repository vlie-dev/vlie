// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-neutral resolution, least-upper-bound, capture, and type-variable
//! helpers shared by the Java and Kotlin inference policies.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_types::{InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::subtype_checker::SubtypeChecker;

use super::super::bounds::Bound;
use super::super::{CaptureOf, InferenceSession};

/// Whether `t` is a type parameter whose declared bounds cannot be read: its
/// owner is a synthetic, `Error`-origin placeholder with no declaration behind
/// it, such as a method's of a class whose members cannot be read. A
/// function's own type parameters are owned by a location-keyed origin whose
/// bounds are read, a local or anonymous class method's too. Whether such a
/// type is a subtype of anything is not a known fact, so a ground check on it
/// answers "holds" (invariant 1) rather than manufacturing a contradiction out
/// of missing information.
pub(crate) fn has_unreadable_bounds<'db>(db: &'db dyn Db, t: Type<'db>) -> bool {
    matches!(
        t.kind(db),
        TypeKind::TypeParam { owner, .. } if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error)
    )
}

/// Select the proper (ground, non-error) bounds from `bounds`, falling back to
/// all non-error `bounds` when none is proper.
pub(crate) fn preferring_proper<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    bounds: &[Bound<'db>],
) -> Vec<Type<'db>> {
    let proper: Vec<Type<'db>> = bounds
        .iter()
        .filter(|b| !matches!(b.ty.kind(db), TypeKind::Error) && sess.is_ground(db, b.ty))
        .map(|b| b.ty)
        .collect();
    if proper.is_empty() {
        bounds
            .iter()
            .filter(|b| !matches!(b.ty.kind(db), TypeKind::Error))
            .map(|b| b.ty)
            .collect()
    } else {
        proper
    }
}

/// Compute the least upper bound of `lowers` (JLS 4.10.4), holding every
/// declared type variable mentioned in `lowers` rigid so `Iterator<T>` is not
/// conflated with `Iterator<CAP of ? extends T>`.
pub(crate) fn resolve_lower_lub<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    lowers: &[Type<'db>],
) -> Type<'db> {
    let mut rigid = FxHashSet::default();
    for lower in lowers {
        collect_type_variable_owners(db, *lower, &mut rigid);
    }
    SubtypeChecker::with_rigid(db, view, rigid).jls_lub(lowers)
}

/// The fresh capture `capture` resolves a variable to (JLS 5.1.10): bounded
/// above by a `? extends` wildcard's bound, or else by the declared bound or
/// `Object`, and below by a `? super` wildcard's bound. The capture is the
/// variable's own, so two variables never resolve to one capture.
pub(crate) fn captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: InferVarId,
    capture: &CaptureOf<'db>,
) -> Type<'db> {
    let object = || {
        vlie_def::resolve_type_id_in_view(db, sess.view, "java.lang", "Object").map_or_else(
            || Type::new_error(db),
            |base| {
                Type::new(
                    db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::Unknown,
                )
            },
        )
    };
    let (upper, lower) = match &capture.wildcard {
        TypeArg::Covariant(t) => (sess.substitute(db, *t), None),
        TypeArg::Contravariant(t) => (
            capture.declared.unwrap_or_else(object),
            Some(sess.substitute(db, *t)),
        ),
        TypeArg::Star | TypeArg::Invariant(_) => (capture.declared.unwrap_or_else(object), None),
    };
    Type::new(
        db,
        TypeKind::Captured {
            owner: capture.owner,
            index: capture.index,
            upper,
            lower,
            site: vlie_types::CaptureSite::Resolution(var),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    )
}

/// Add to `owners` the owner of each type variable `t` names at any depth: in
/// a type argument, an array's element type, a function type, an
/// intersection's part, a flexible or alias type, or a capture's bounds.
pub(crate) fn collect_type_variable_owners<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
    owners: &mut FxHashSet<TypeId<'db>>,
) {
    let mut work = vec![t];
    let mut visited = FxHashSet::default();
    while let Some(current) = work.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if !visited.insert(current) {
            continue;
        }
        if let Some(ew) = current.warning_enhancement(db) {
            work.push(ew.ty);
        }
        match current.kind(db) {
            TypeKind::TypeParam { owner, .. } => {
                owners.insert(*owner);
            }
            TypeKind::Applied { args, outer, .. } => {
                for arg in args.iter() {
                    if let TypeArg::Invariant(a)
                    | TypeArg::Covariant(a)
                    | TypeArg::Contravariant(a) = arg
                    {
                        work.push(*a);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(element) => work.push(*element),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => {
                work.extend(parts.iter().copied());
            }
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            captured @ TypeKind::Captured { .. } => work.extend(captured.capture_bounds()),
            _ => {}
        }
    }
}

/// The raw `Applied` type for `base`: no type arguments.
pub(crate) fn raw<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Deterministic, stack-safe, DAG-memoized structural sort key for `Type<'db>`
/// that never depends on Salsa interning IDs or hash iteration order
/// (`REQ-2403`).
///
/// Shared subtrees in a DAG are assigned sequential pre-order DFS indices on
/// first visit so diamond DAGs take O(|V|) time and memory instead of O(2^d).
pub(crate) fn canonical_type_key<'db>(db: &'db dyn Db, root: Type<'db>) -> String {
    use std::fmt::Write;

    enum Step<'db> {
        Ty(Type<'db>),
        Leave(Type<'db>),
        Lit(&'static str),
        Null(Nullability),
    }

    let mut out = String::new();
    let mut stack = vec![Step::Ty(root)];
    let mut visiting = FxHashSet::default();
    let mut seen_order: rustc_hash::FxHashMap<Type<'db>, u32> = rustc_hash::FxHashMap::default();

    while let Some(step) = stack.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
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
                if let Some(&id) = seen_order.get(&ty) {
                    visiting.remove(&ty);
                    let _ = write!(out, "@{id}#");
                    continue;
                }
                let next_id = u32::try_from(seen_order.len()).unwrap_or(u32::MAX);
                seen_order.insert(ty, next_id);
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
                        let all: Vec<_> = std::iter::once(own)
                            .chain(siblings.iter().map(|s| (s.upper, s.lower)))
                            .collect();
                        for (i, (upper, lower)) in all.into_iter().enumerate().rev() {
                            if i + 1 < siblings.len() + 1 {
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
