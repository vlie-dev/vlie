// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural occurrence checks and substitutions for inference variables.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeKind};

use super::InferenceSession;

impl<'db> InferenceSession<'db> {
    /// Whether `t` mentions no variable of this session that is still to be
    /// fixed.
    pub fn is_ground(&self, db: &'db dyn Db, t: Type<'db>) -> bool {
        !any_infer_var(db, t, |id| {
            self.var(id).is_some_and(|v| v.instantiation.is_none())
        })
    }

    /// This session's variables `t` mentions, in declaration order.
    pub fn vars_in(&self, db: &'db dyn Db, t: Type<'db>) -> Vec<InferVarId> {
        let mut found: Vec<(usize, InferVarId)> = Vec::new();
        any_infer_var(db, t, |id| {
            found.extend(self.index_of.get(&id).map(|&index| (index, id)));
            false
        });
        // `α` and `α?` are two types of one variable.
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|(_, id)| id).collect()
    }

    /// Whether `t` mentions `id` anywhere in its structure — javac's occurs
    /// check, and the test that makes a bound "non-ground".
    pub fn mentions(&self, db: &'db dyn Db, t: Type<'db>, id: InferVarId) -> bool {
        any_infer_var(db, t, |other| other == id)
    }

    /// `t` with the variable `id` replaced by `with` wherever it occurs.
    pub fn replace_var(
        &self,
        db: &'db dyn Db,
        t: Type<'db>,
        id: InferVarId,
        with: Type<'db>,
    ) -> Type<'db> {
        rewrite_infer_vars(db, t, &|var_ty, var_id| {
            (var_id == id).then(|| Self::occurrence(db, var_ty, with))
        })
    }

    /// What `with` gives at the variable's occurrence `var`, `α`, `α?` or `α!`
    /// ([`Type::at_occurrence`]).
    pub fn occurrence(db: &'db dyn Db, var: Type<'db>, with: Type<'db>) -> Type<'db> {
        with.at_occurrence(db, var)
    }

    /// Substitute every fixed variable into `t`, following chained
    /// instantiations (`α := List<β>`, `β := String`) with cycle protection.
    pub fn substitute(&self, db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        let mut current = t;
        // At most `vars.len() + 1` hops can expand distinct fixed variables.
        for _ in 0..=self.vars.len() {
            let next = rewrite_infer_vars(db, current, &|var_ty, var_id| {
                self.var(var_id)
                    .and_then(|v| v.instantiation)
                    .map(|inst| Self::occurrence(db, var_ty, inst))
            });
            if next == current {
                break;
            }
            current = next;
        }
        current
    }
}

/// Whether `wanted` holds for an inference variable `t` mentions, at any depth
/// and in a warning enhancement too. Visits each distinct part once on a stack
/// of its own, so shared or deeply nested types never blow the call stack, and
/// answers at once for a type that holds no variable.
fn any_infer_var<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
    mut wanted: impl FnMut(InferVarId) -> bool,
) -> bool {
    let mut visited = FxHashSet::default();
    let mut pending = Vec::new();
    let mut next = Some(t).filter(|t| t.has_infer_var(db));
    while let Some(current) = next {
        salsa::Database::unwind_if_revision_cancelled(db);
        let kind = current.kind(db);
        if let TypeKind::InferVar { id, .. } = kind
            && wanted(*id)
        {
            return true;
        }
        pending.extend(current.warning_enhancement(db).map(|ew| ew.ty));
        kind.for_each_part(|part| pending.push(part));
        next = loop {
            match pending.pop() {
                Some(part) if !part.has_infer_var(db) || !visited.insert(part) => {}
                unseen => break unseen,
            }
        };
    }
    false
}

/// `root` with `on_var(occurrence, id)` for each inference variable it holds,
/// where that gives a type. Rebuilds from the innermost parts up on a stack of
/// its own, each distinct part once, keeps a part nothing changes in, and
/// rewrites each warning enhancement beside the type that carries it.
fn rewrite_infer_vars<'db>(
    db: &'db dyn Db,
    root: Type<'db>,
    on_var: &dyn Fn(Type<'db>, InferVarId) -> Option<Type<'db>>,
) -> Type<'db> {
    enum Frame<'db> {
        Enter(Type<'db>),
        Build(Type<'db>),
    }

    if !root.has_infer_var(db) {
        return root;
    }
    let mut rewritten: FxHashMap<Type<'db>, Type<'db>> = FxHashMap::default();
    let mut stack = vec![Frame::Enter(root)];
    while let Some(frame) = stack.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        match frame {
            Frame::Enter(ty) => {
                if !ty.has_infer_var(db) || rewritten.contains_key(&ty) {
                    continue;
                }
                stack.push(Frame::Build(ty));
                stack.extend(ty.warning_enhancement(db).map(|ew| Frame::Enter(ew.ty)));
                ty.kind(db)
                    .for_each_part(|part| stack.push(Frame::Enter(part)));
            }
            Frame::Build(ty) => {
                let of = |part: Type<'db>| rewritten.get(&part).copied().unwrap_or(part);
                let kind = ty.kind(db);
                let built = if let TypeKind::InferVar { id, .. } = kind {
                    on_var(ty, *id).unwrap_or(ty)
                } else {
                    let mapped = kind.map_parts(of);
                    if mapped == *kind {
                        ty
                    } else {
                        Type::new(db, mapped, ty.nullability(db))
                    }
                };
                let built = match ty.warning_enhancement(db) {
                    Some(ew) => built.with_warning_enhancement(db, of(ew.ty), ew.origin),
                    None => built,
                };
                rewritten.insert(ty, built);
            }
        }
    }
    rewritten.get(&root).copied().unwrap_or(root)
}
