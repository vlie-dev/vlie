// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural occurrence checks and substitutions for inference variables.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::Db;
use vlie_types::{InferVarId, Nullability, Type, TypeArg, TypeKind, WarningEnhancement};

use super::InferenceSession;

impl<'db> InferenceSession<'db> {
    /// Whether `t` mentions any unfixed variable of `self` — DAG-memoized
    /// iterative traversal with O(1) short-circuit via `Type::has_infer_var`.
    pub(crate) fn is_ground(&self, db: &'db dyn Db, t: Type<'db>) -> bool {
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
                TypeKind::Alias { expansion, .. } => work.push(*expansion),
                _ => {}
            }
        }
        true
    }

    /// This session's variables `t` mentions, in declaration order — DAG-memoized
    /// iterative traversal with O(1) short-circuit via `Type::has_infer_var`.
    pub(crate) fn vars_in(&self, db: &'db dyn Db, t: Type<'db>) -> Vec<InferVarId> {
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
                TypeKind::Alias { expansion, .. } => work.push(*expansion),
                _ => {}
            }
        }
        found.sort_unstable_by_key(|(idx, _)| *idx);
        found.into_iter().map(|(_, id)| id).collect()
    }

    /// Whether `t` mentions `id` anywhere in its structure — javac's occurs
    /// check, and the test that makes a bound "non-ground". Iterative and
    /// DAG-memoized so shared or deeply nested types never blow the stack.
    pub(crate) fn mentions(&self, db: &'db dyn Db, t: Type<'db>, id: InferVarId) -> bool {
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
                TypeKind::Alias { expansion, .. } => work.push(*expansion),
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
    pub(super) fn replace_var(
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
    pub(crate) fn occurrence(db: &'db dyn Db, var: Type<'db>, with: Type<'db>) -> Type<'db> {
        match var.nullability(db) {
            Nullability::NotNull => with,
            Nullability::Nullable => with.or_null(db),
            Nullability::Unknown if matches!(with.kind(db), TypeKind::Never) => with,
            Nullability::Unknown => with.with_platform_occurrence(db),
        }
    }

    /// Substitute every fixed variable into `t`, following chained
    /// instantiations (`α := List<β>`, `β := String`) with cycle protection.
    pub(crate) fn substitute(&self, db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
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
                        TypeKind::Alias { expansion, .. } => stack.push(Frame::Enter(*expansion)),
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
                        TypeKind::Alias {
                            alias_id,
                            expansion,
                        } => {
                            let ne = lookup(*expansion);
                            if ne == *expansion && !warning_changed {
                                ty
                            } else {
                                Type::new_with_warning(
                                    db,
                                    TypeKind::Alias {
                                        alias_id: *alias_id,
                                        expansion: ne,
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

#[cfg(test)]
mod tests {
    use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{CaptureSite, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

    use super::InferenceSession;

    fn compounds<'db>(db: &'db dyn Db, owner: TypeId<'db>, leaf: Type<'db>) -> Vec<Type<'db>> {
        let other = Type::new_unit(db);
        [
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: Some(leaf),
            },
            TypeKind::Applied {
                base: owner,
                args: Box::new([
                    TypeArg::Invariant(leaf),
                    TypeArg::Covariant(leaf),
                    TypeArg::Contravariant(leaf),
                    TypeArg::Star,
                ]),
                outer: None,
            },
            TypeKind::Array(leaf),
            TypeKind::Function {
                receiver: Some(leaf),
                params: Box::new([other]),
                ret: other,
                suspend: true,
            },
            TypeKind::Function {
                receiver: None,
                params: Box::new([leaf]),
                ret: other,
                suspend: false,
            },
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: leaf,
                suspend: false,
            },
            TypeKind::Intersection(Box::new([other, leaf])),
            TypeKind::Captured {
                owner,
                index: 1,
                upper: leaf,
                lower: None,
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            TypeKind::Captured {
                owner,
                index: 1,
                upper: other,
                lower: Some(leaf),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            TypeKind::Alias {
                alias_id: owner,
                expansion: leaf,
            },
            TypeKind::Flexible {
                lower: leaf,
                upper: other,
            },
            TypeKind::Flexible {
                lower: other,
                upper: leaf,
            },
        ]
        .into_iter()
        .map(|kind| Type::new(db, kind, Nullability::Nullable))
        .collect()
    }

    #[test]
    fn compound_mentions_checks_every_position() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let mut session = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let id = session.new_var(InferVarFlavour::Invocation);
        let other = session.new_var(InferVarFlavour::Invocation);
        for ty in compounds(db, owner, session.var_type(db, id)) {
            assert!(session.mentions(db, ty, id), "{:?}", ty.kind(db));
            assert!(!session.mentions(db, ty, other), "{:?}", ty.kind(db));
            assert!(!session.is_ground(db, ty), "{:?}", ty.kind(db));
        }
    }

    #[test]
    fn compound_substitution_replaces_fixed_variables() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let mut session = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let id = session.new_var(InferVarFlavour::Invocation);
        let fixed = Type::new(
            db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let leaf = session.var_type(db, id);
        for ty in compounds(db, owner, leaf) {
            assert_eq!(session.substitute(db, ty), ty, "{:?}", ty.kind(db));
        }
        session.var_mut(id).unwrap().instantiation = Some(fixed);
        for nullable_occurrences in [false, true] {
            session.nullable_occurrences = nullable_occurrences;
            for occurrence in [
                Nullability::NotNull,
                Nullability::Nullable,
                Nullability::Unknown,
            ] {
                let occurrence_leaf = leaf.with_top_nullability(db, occurrence);
                let replacement = fixed.with_top_nullability(db, occurrence);
                for (ty, expected) in compounds(db, owner, occurrence_leaf)
                    .into_iter()
                    .zip(compounds(db, owner, replacement))
                {
                    assert_eq!(
                        session.substitute(db, ty),
                        expected,
                        "{occurrence:?} in {:?}",
                        ty.kind(db)
                    );
                    assert_eq!(
                        session.replace_var(db, ty, id, fixed),
                        expected,
                        "{occurrence:?} in {:?}",
                        ty.kind(db)
                    );
                }
            }
        }
    }

    #[test]
    fn compound_replace_var_rewrites_all_occurrences() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let mut session = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let id = session.new_var(InferVarFlavour::Invocation);
        let leaf = session.var_type(db, id);
        let fixed = Type::new_never(db, Nullability::NotNull);
        for (ty, expected) in compounds(db, owner, leaf)
            .into_iter()
            .zip(compounds(db, owner, fixed))
        {
            assert_eq!(
                session.replace_var(db, ty, id, fixed),
                expected,
                "{:?}",
                ty.kind(db)
            );
        }
    }

    #[test]
    fn compound_owner_substitution_rewrites_bounds_and_expansions() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let leaf = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Nullable,
        );
        let fixed = Type::new_never(db, Nullability::NotNull);
        for (ty, expected) in
            compounds(db, owner, leaf)
                .into_iter()
                .zip(compounds(db, owner, fixed.or_null(db)))
        {
            assert_eq!(
                crate::context::substitute_owner_type_params(db, owner, ty, &[fixed], None),
                expected,
                "{:?}",
                ty.kind(db)
            );
        }
        let self_param = Type::capture_self_placeholder(db, owner, 1);
        let capture = Type::new(
            db,
            TypeKind::Captured {
                owner,
                index: 1,
                upper: self_param,
                lower: Some(leaf),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        let expected = Type::new(
            db,
            TypeKind::Captured {
                owner,
                index: 1,
                upper: self_param,
                lower: Some(fixed.or_null(db)),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        assert_eq!(
            crate::context::substitute_owner_type_params(
                db,
                owner,
                capture,
                &[fixed],
                Some(Type::new_error(db))
            ),
            expected
        );
    }

    #[test]
    fn rename_owner_type_params_preserves_nullability_and_captures() {
        let db = TestDb::default();
        let db = db.db();
        let from_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("".into(), Box::new(["From".into()])),
        );
        let to_owner = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::new("".into(), Box::new(["To".into()])),
        );
        for nullability in [
            Nullability::NotNull,
            Nullability::Nullable,
            Nullability::Unknown,
        ] {
            let from_leaf = Type::new(
                db,
                TypeKind::TypeParam {
                    owner: from_owner,
                    index: 0,
                },
                nullability,
            );
            let to_leaf = Type::new(
                db,
                TypeKind::TypeParam {
                    owner: to_owner,
                    index: 0,
                },
                nullability,
            );
            assert_eq!(
                crate::context::rename_owner_type_params(
                    db, from_owner, to_owner, 1, from_leaf, None
                ),
                to_leaf,
                "{nullability:?}"
            );
            for (ty, expected) in compounds(db, from_owner, from_leaf)
                .into_iter()
                .zip(compounds(db, from_owner, to_leaf))
            {
                assert_eq!(
                    crate::context::rename_owner_type_params(db, from_owner, to_owner, 1, ty, None),
                    expected,
                    "{nullability:?} in {:?}",
                    ty.kind(db)
                );
            }
        }
        // Indices at or beyond `count` stay untouched under `on_missing = None`
        // and map to `on_missing` when supplied.
        let out_of_range = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 1,
            },
            Nullability::Unknown,
        );
        assert_eq!(
            crate::context::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                out_of_range,
                None
            ),
            out_of_range
        );
        assert_eq!(
            crate::context::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                out_of_range,
                Some(Type::new_error(db))
            ),
            Type::new_error(db)
        );
        // Warning enhancements are renamed alongside the base type, preserving
        // each side's nullability and the original enhancement origin,
        // including when only the warning enhancement mentions a type parameter.
        let from_platform = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let to_platform = Type::new(
            db,
            TypeKind::TypeParam {
                owner: to_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let from_non_null = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let to_non_null = Type::new(
            db,
            TypeKind::TypeParam {
                owner: to_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let base_and_enhanced = from_platform.with_warning_enhancement(
            db,
            from_non_null,
            vlie_types::WarningEnhancementOrigin::JavaAnnotation,
        );
        let expected_base_and_enhanced = to_platform.with_warning_enhancement(
            db,
            to_non_null,
            vlie_types::WarningEnhancementOrigin::JavaAnnotation,
        );
        assert_eq!(
            crate::context::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                base_and_enhanced,
                None
            ),
            expected_base_and_enhanced
        );
        let concrete_base = Type::new(
            db,
            TypeKind::Applied {
                base: to_owner,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let from_nullable = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_owner,
                index: 0,
            },
            Nullability::Nullable,
        );
        let to_nullable = Type::new(
            db,
            TypeKind::TypeParam {
                owner: to_owner,
                index: 0,
            },
            Nullability::Nullable,
        );
        let enhancement_only = concrete_base.with_warning_enhancement(
            db,
            from_nullable,
            vlie_types::WarningEnhancementOrigin::ExplicitTypeArgument,
        );
        let expected_enhancement_only = concrete_base.with_warning_enhancement(
            db,
            to_nullable,
            vlie_types::WarningEnhancementOrigin::ExplicitTypeArgument,
        );
        assert_eq!(
            crate::context::rename_owner_type_params(
                db,
                from_owner,
                to_owner,
                1,
                enhancement_only,
                None
            ),
            expected_enhancement_only
        );
        // Capture self-placeholders keep their identity while inner bounds rename.
        let self_param = Type::capture_self_placeholder(db, from_owner, 0);
        let capture = Type::new(
            db,
            TypeKind::Captured {
                owner: from_owner,
                index: 0,
                upper: self_param,
                lower: Some(from_platform),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        let expected_capture = Type::new(
            db,
            TypeKind::Captured {
                owner: from_owner,
                index: 0,
                upper: self_param,
                lower: Some(to_platform),
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        assert_eq!(
            crate::context::rename_owner_type_params(db, from_owner, to_owner, 1, capture, None),
            expected_capture
        );
    }
}
