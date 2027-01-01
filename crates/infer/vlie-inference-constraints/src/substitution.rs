// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural occurrence checks and substitutions for inference variables.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Nullability, Type, TypeArg, TypeKind, WarningEnhancement};

use super::InferenceSession;

impl<'db> InferenceSession<'db> {
    /// Whether `t` mentions any unfixed variable of `self` — DAG-memoized
    /// iterative traversal with O(1) short-circuit via `Type::has_infer_var`.
    pub fn is_ground(&self, db: &'db dyn Db, t: Type<'db>) -> bool {
        if !t.has_infer_var(db) {
            return true;
        }
        if let TypeKind::InferVar { id, .. } = t.kind(db)
            && t.warning_enhancement(db)
                .is_none_or(|ew| !ew.ty.has_infer_var(db))
        {
            return self.var(*id).is_none_or(|v| v.instantiation.is_some());
        }
        let mut work = vec![t];
        let mut visited = FxHashSet::default();
        while let Some(cur) = work.pop() {
            salsa::Database::unwind_if_revision_cancelled(db);
            if !cur.has_infer_var(db) || !visited.insert(cur) {
                continue;
            }
            if let Some(ew) = cur.warning_enhancement(db) {
                work.push(ew.ty);
            }
            match cur.kind(db) {
                TypeKind::InferVar { id, .. } => {
                    if self.var(*id).is_some_and(|v| v.instantiation.is_none()) {
                        return false;
                    }
                }
                TypeKind::Applied { args, outer, .. } => {
                    for arg in args.iter() {
                        if let Some(inner) = arg.inner() {
                            work.push(inner);
                        }
                    }
                    if let Some(outer) = outer {
                        work.push(*outer);
                    }
                }
                TypeKind::Array(elem) => work.push(*elem),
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
                TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
                captured @ TypeKind::Captured { .. } => work.extend(captured.capture_bounds()),
                TypeKind::Flexible { lower, upper } => {
                    work.push(*lower);
                    work.push(*upper);
                }
                _ => {}
            }
        }
        true
    }

    /// This session's variables `t` mentions, in declaration order — DAG-memoized
    /// iterative traversal with O(1) short-circuit via `Type::has_infer_var`.
    pub fn vars_in(&self, db: &'db dyn Db, t: Type<'db>) -> Vec<InferVarId> {
        if !t.has_infer_var(db) {
            return Vec::new();
        }
        if let TypeKind::InferVar { id, .. } = t.kind(db)
            && t.warning_enhancement(db)
                .is_none_or(|ew| !ew.ty.has_infer_var(db))
        {
            return if self.index_of.contains_key(id) {
                vec![*id]
            } else {
                Vec::new()
            };
        }
        let mut found: Vec<(usize, InferVarId)> = Vec::new();
        let mut found_ids = FxHashSet::default();
        let mut visited = FxHashSet::default();
        let mut work = vec![t];
        while let Some(cur) = work.pop() {
            salsa::Database::unwind_if_revision_cancelled(db);
            if !cur.has_infer_var(db) || !visited.insert(cur) {
                continue;
            }
            if let Some(ew) = cur.warning_enhancement(db) {
                work.push(ew.ty);
            }
            match cur.kind(db) {
                TypeKind::InferVar { id, .. } => {
                    if let Some(&idx) = self.index_of.get(id)
                        && found_ids.insert(*id)
                    {
                        found.push((idx, *id));
                    }
                }
                TypeKind::Applied { args, outer, .. } => {
                    for arg in args.iter() {
                        if let Some(inner) = arg.inner() {
                            work.push(inner);
                        }
                    }
                    if let Some(outer) = outer {
                        work.push(*outer);
                    }
                }
                TypeKind::Array(elem) => work.push(*elem),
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
                TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
                captured @ TypeKind::Captured { .. } => work.extend(captured.capture_bounds()),
                TypeKind::Flexible { lower, upper } => {
                    work.push(*lower);
                    work.push(*upper);
                }
                _ => {}
            }
        }
        found.sort_unstable_by_key(|(idx, _)| *idx);
        found.into_iter().map(|(_, id)| id).collect()
    }

    /// Whether `t` mentions `id` anywhere in its structure — javac's occurs
    /// check, and the test that makes a bound "non-ground". Iterative and
    /// DAG-memoized so shared or deeply nested types never blow the stack.
    pub fn mentions(&self, db: &'db dyn Db, t: Type<'db>, id: InferVarId) -> bool {
        if !t.has_infer_var(db) {
            return false;
        }
        if let TypeKind::InferVar { id: other, .. } = t.kind(db)
            && t.warning_enhancement(db)
                .is_none_or(|ew| !ew.ty.has_infer_var(db))
        {
            return *other == id;
        }
        let mut work = vec![t];
        let mut visited = FxHashSet::default();
        while let Some(cur) = work.pop() {
            salsa::Database::unwind_if_revision_cancelled(db);
            if !cur.has_infer_var(db) || !visited.insert(cur) {
                continue;
            }
            if let Some(ew) = cur.warning_enhancement(db) {
                work.push(ew.ty);
            }
            match cur.kind(db) {
                TypeKind::InferVar { id: other, .. } => {
                    if *other == id {
                        return true;
                    }
                }
                TypeKind::Applied { args, outer, .. } => {
                    for a in args.iter() {
                        if let Some(inner) = a.inner() {
                            work.push(inner);
                        }
                    }
                    if let Some(o) = outer {
                        work.push(*o);
                    }
                }
                TypeKind::Array(elem) => work.push(*elem),
                TypeKind::Function {
                    receiver,
                    params,
                    ret,
                    ..
                } => {
                    if let Some(r) = receiver {
                        work.push(*r);
                    }
                    work.extend(params.iter().copied());
                    work.push(*ret);
                }
                TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
                captured @ TypeKind::Captured { .. } => work.extend(captured.capture_bounds()),
                TypeKind::Flexible { lower, upper } => {
                    work.push(*lower);
                    work.push(*upper);
                }
                TypeKind::Error
                | TypeKind::Never
                | TypeKind::Unit
                | TypeKind::Primitive(_)
                | TypeKind::IntegerLiteral(_)
                | TypeKind::TypeParam { .. } => {}
            }
        }
        false
    }

    /// `t` with the variable `id` replaced by `with` wherever it occurs.
    pub fn replace_var(
        &self,
        db: &'db dyn Db,
        t: Type<'db>,
        id: InferVarId,
        with: Type<'db>,
    ) -> Type<'db> {
        if !t.has_infer_var(db) {
            return t;
        }
        self.rewrite_type(db, t, &|var_ty, var_id| {
            if var_id == id {
                Some(Self::occurrence(db, var_ty, with))
            } else {
                None
            }
        })
    }

    /// What `with` gives at the variable's occurrence `var`: `α?` makes it
    /// nullable, a platform `α!` makes it platform, and `α` keeps the
    /// nullability of `with`. The null type stays nullable.
    pub fn occurrence(db: &'db dyn Db, var: Type<'db>, with: Type<'db>) -> Type<'db> {
        match var.nullability(db) {
            Nullability::NotNull => with,
            Nullability::Nullable => with.or_null(db),
            Nullability::Unknown if matches!(with.kind(db), TypeKind::Never) => with,
            Nullability::Unknown => with.with_platform_occurrence(db),
        }
    }

    /// Substitute every fixed variable into `t`, following chained
    /// instantiations (`α := List<β>`, `β := String`) with cycle protection.
    pub fn substitute(&self, db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        if !t.has_infer_var(db) {
            return t;
        }
        let mut current = t;
        // At most `vars.len() + 1` hops can expand distinct fixed variables.
        for _ in 0..=self.vars.len() {
            let next = self.rewrite_type(db, current, &|var_ty, var_id| {
                self.var(var_id)
                    .and_then(|v| v.instantiation)
                    .map(|inst| Self::occurrence(db, var_ty, inst))
            });
            if next == current || !next.has_infer_var(db) {
                return next;
            }
            current = next;
        }
        current
    }

    /// Iterative, DAG-memoized postorder rewriter over compound `Type`s that
    /// preserves subtree sharing and [`WarningEnhancement`] payloads without
    /// growing the native call stack.
    fn rewrite_type(
        &self,
        db: &'db dyn Db,
        root: Type<'db>,
        on_var: &dyn Fn(Type<'db>, InferVarId) -> Option<Type<'db>>,
    ) -> Type<'db> {
        enum Frame<'db> {
            Enter(Type<'db>),
            Build(Type<'db>),
        }

        let mut memo: FxHashMap<Type<'db>, Type<'db>> = FxHashMap::default();
        let mut visiting: FxHashSet<Type<'db>> = FxHashSet::default();
        let mut stack = vec![Frame::Enter(root)];

        while let Some(frame) = stack.pop() {
            salsa::Database::unwind_if_revision_cancelled(db);
            match frame {
                Frame::Enter(ty) => {
                    if memo.contains_key(&ty) {
                        continue;
                    }
                    if !ty.has_infer_var(db) || !visiting.insert(ty) {
                        memo.insert(ty, ty);
                        continue;
                    }
                    stack.push(Frame::Build(ty));
                    if let Some(ew) = ty.warning_enhancement(db) {
                        stack.push(Frame::Enter(ew.ty));
                    }
                    match ty.kind(db) {
                        TypeKind::Applied { args, outer, .. } => {
                            if let Some(outer) = outer {
                                stack.push(Frame::Enter(*outer));
                            }
                            for arg in args.iter().rev() {
                                if let Some(inner) = arg.inner() {
                                    stack.push(Frame::Enter(inner));
                                }
                            }
                        }
                        TypeKind::Array(elem) => stack.push(Frame::Enter(*elem)),
                        TypeKind::Function {
                            receiver,
                            params,
                            ret,
                            ..
                        } => {
                            stack.push(Frame::Enter(*ret));
                            for p in params.iter().rev() {
                                stack.push(Frame::Enter(*p));
                            }
                            if let Some(r) = receiver {
                                stack.push(Frame::Enter(*r));
                            }
                        }
                        TypeKind::Intersection(parts) => {
                            for p in parts.iter().rev() {
                                stack.push(Frame::Enter(*p));
                            }
                        }
                        captured @ TypeKind::Captured { .. } => {
                            for b in captured.capture_bounds() {
                                stack.push(Frame::Enter(b));
                            }
                        }
                        TypeKind::Flexible { lower, upper } => {
                            stack.push(Frame::Enter(*upper));
                            stack.push(Frame::Enter(*lower));
                        }
                        TypeKind::InferVar { .. }
                        | TypeKind::Error
                        | TypeKind::Never
                        | TypeKind::Unit
                        | TypeKind::Primitive(_)
                        | TypeKind::IntegerLiteral(_)
                        | TypeKind::TypeParam { .. } => {}
                    }
                }
                Frame::Build(ty) => {
                    visiting.remove(&ty);
                    let lookup = |child: Type<'db>| memo.get(&child).copied().unwrap_or(child);
                    let orig_warning = ty.warning_enhancement(db);
                    let new_warning = orig_warning.map(|ew| WarningEnhancement {
                        ty: lookup(ew.ty),
                        origin: ew.origin,
                    });
                    let warning_changed = orig_warning != new_warning;

                    let built = match ty.kind(db) {
                        TypeKind::InferVar { id, .. } => match on_var(ty, *id) {
                            Some(replacement) => match new_warning {
                                Some(ew) => {
                                    replacement.with_warning_enhancement(db, ew.ty, ew.origin)
                                }
                                None => replacement,
                            },
                            None if warning_changed => match new_warning {
                                Some(ew) => ty.with_warning_enhancement(db, ew.ty, ew.origin),
                                None => ty,
                            },
                            None => ty,
                        },
                        TypeKind::Applied { base, args, outer } => {
                            let mut changed = warning_changed;
                            let new_args: Box<[TypeArg<'db>]> = args
                                .iter()
                                .map(|a| match a {
                                    TypeArg::Invariant(x) => {
                                        let nx = lookup(*x);
                                        changed |= nx != *x;
                                        TypeArg::Invariant(nx)
                                    }
                                    TypeArg::Covariant(x) => {
                                        let nx = lookup(*x);
                                        changed |= nx != *x;
                                        TypeArg::Covariant(nx)
                                    }
                                    TypeArg::Contravariant(x) => {
                                        let nx = lookup(*x);
                                        changed |= nx != *x;
                                        TypeArg::Contravariant(nx)
                                    }
                                    TypeArg::Star => TypeArg::Star,
                                })
                                .collect();
                            let new_outer = outer.map(|o| {
                                let no = lookup(o);
                                changed |= no != o;
                                no
                            });
                            if !changed {
                                ty
                            } else {
                                Type::new_with_warning(
                                    db,
                                    TypeKind::Applied {
                                        base: *base,
                                        args: new_args,
                                        outer: new_outer,
                                    },
                                    ty.nullability(db),
                                    new_warning,
                                )
                            }
                        }
                        TypeKind::Array(elem) => {
                            let ne = lookup(*elem);
                            if ne == *elem && !warning_changed {
                                ty
                            } else {
                                Type::new_with_warning(
                                    db,
                                    TypeKind::Array(ne),
                                    ty.nullability(db),
                                    new_warning,
                                )
                            }
                        }
                        TypeKind::Function {
                            receiver,
                            params,
                            ret,
                            suspend,
                        } => {
                            let mut changed = warning_changed;
                            let new_receiver = receiver.map(|r| {
                                let nr = lookup(r);
                                changed |= nr != r;
                                nr
                            });
                            let new_params: Box<[Type<'db>]> = params
                                .iter()
                                .map(|p| {
                                    let np = lookup(*p);
                                    changed |= np != *p;
                                    np
                                })
                                .collect();
                            let new_ret = lookup(*ret);
                            changed |= new_ret != *ret;
                            if !changed {
                                ty
                            } else {
                                Type::new_with_warning(
                                    db,
                                    TypeKind::Function {
                                        receiver: new_receiver,
                                        params: new_params,
                                        ret: new_ret,
                                        suspend: *suspend,
                                    },
                                    ty.nullability(db),
                                    new_warning,
                                )
                            }
                        }
                        TypeKind::Intersection(parts) => {
                            let mut changed = warning_changed;
                            let new_parts: Box<[Type<'db>]> = parts
                                .iter()
                                .map(|p| {
                                    let np = lookup(*p);
                                    changed |= np != *p;
                                    np
                                })
                                .collect();
                            if !changed {
                                ty
                            } else {
                                Type::new_with_warning(
                                    db,
                                    TypeKind::Intersection(new_parts),
                                    ty.nullability(db),
                                    new_warning,
                                )
                            }
                        }
                        captured @ TypeKind::Captured { .. } => {
                            let mut changed = warning_changed;
                            let new_kind = captured.map_capture_bounds(|b| {
                                let nb = lookup(b);
                                changed |= nb != b;
                                nb
                            });
                            if !changed {
                                ty
                            } else {
                                Type::new_with_warning(
                                    db,
                                    new_kind,
                                    ty.nullability(db),
                                    new_warning,
                                )
                            }
                        }
                        TypeKind::Flexible { lower, upper } => {
                            let nl = lookup(*lower);
                            let nu = lookup(*upper);
                            if nl == *lower && nu == *upper && !warning_changed {
                                ty
                            } else {
                                Type::new_with_warning(
                                    db,
                                    TypeKind::Flexible {
                                        lower: nl,
                                        upper: nu,
                                    },
                                    ty.nullability(db),
                                    new_warning,
                                )
                            }
                        }
                        TypeKind::Error
                        | TypeKind::Never
                        | TypeKind::Unit
                        | TypeKind::Primitive(_)
                        | TypeKind::IntegerLiteral(_)
                        | TypeKind::TypeParam { .. } => {
                            if warning_changed {
                                match new_warning {
                                    Some(ew) => ty.with_warning_enhancement(db, ew.ty, ew.origin),
                                    None => ty,
                                }
                            } else {
                                ty
                            }
                        }
                    };
                    memo.insert(ty, built);
                }
            }
        }
        memo.get(&root).copied().unwrap_or(root)
    }
}
