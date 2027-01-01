// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic type sort keys and type-variable owner collection.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// Add to `owners` the owner of each type variable `t` names at any depth: in
/// a type argument, an array's element type, a function type, an
/// intersection's part, a flexible type, or a capture's bounds.
pub fn collect_type_variable_owners<'db>(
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
            captured @ TypeKind::Captured { .. } => work.extend(captured.capture_bounds()),
            _ => {}
        }
    }
}

/// The raw `Applied` type for `base`: no type arguments.
pub fn raw<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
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
pub fn canonical_type_key<'db>(db: &'db dyn Db, root: Type<'db>) -> String {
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
