// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural occurrence checks and substitutions for inference variables.

use vlie_salsa::Db;
use vlie_types::{InferVarId, Nullability, Type, TypeArg, TypeKind};

use super::InferenceSession;

impl<'db> InferenceSession<'db> {
    /// Whether `t` mentions any unfixed variable of `self` — single-pass O(|t|)
    /// with O(1) short-circuit via `Type::has_infer_var`.
    pub(crate) fn is_ground(&self, db: &'db dyn Db, t: Type<'db>) -> bool {
        if !t.has_infer_var(db) {
            return true;
        }
        let mut work = vec![t];
        while let Some(cur) = work.pop() {
            if !cur.has_infer_var(db) {
                continue;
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

    /// This session's variables `t` mentions, in declaration order — single-pass
    /// O(|t|) with O(1) short-circuit via `Type::has_infer_var`.
    pub(crate) fn vars_in(&self, db: &'db dyn Db, t: Type<'db>) -> Vec<InferVarId> {
        if !t.has_infer_var(db) {
            return Vec::new();
        }
        let mut found: Vec<(usize, InferVarId)> = Vec::new();
        let mut work = vec![t];
        while let Some(cur) = work.pop() {
            if !cur.has_infer_var(db) {
                continue;
            }
            match cur.kind(db) {
                TypeKind::InferVar { id, .. } => {
                    if let Some(&idx) = self.index_of.get(id)
                        && !found.iter().any(|(_, existing)| existing == id)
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
    /// check, and the test that makes a bound "non-ground".
    pub(crate) fn mentions(&self, db: &'db dyn Db, t: Type<'db>, id: InferVarId) -> bool {
        if !t.has_infer_var(db) {
            return false;
        }
        match t.kind(db) {
            TypeKind::InferVar { id: other, .. } => *other == id,
            TypeKind::Applied { args, outer, .. } => {
                args.iter().any(|a| match a {
                    TypeArg::Invariant(x) | TypeArg::Covariant(x) | TypeArg::Contravariant(x) => {
                        self.mentions(db, *x, id)
                    }
                    TypeArg::Star => false,
                }) || outer.is_some_and(|o| self.mentions(db, o, id))
            }
            TypeKind::Array(elem) => self.mentions(db, *elem, id),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                receiver.is_some_and(|r| self.mentions(db, r, id))
                    || params.iter().any(|p| self.mentions(db, *p, id))
                    || self.mentions(db, *ret, id)
            }
            TypeKind::Intersection(parts) => parts.iter().any(|p| self.mentions(db, *p, id)),
            captured @ TypeKind::Captured { .. } => captured
                .capture_bounds()
                .any(|bound| self.mentions(db, bound, id)),
            TypeKind::Flexible { lower, upper } => {
                self.mentions(db, *lower, id) || self.mentions(db, *upper, id)
            }
            TypeKind::Alias { expansion, .. } => self.mentions(db, *expansion, id),
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. } => false,
        }
    }

    /// `t` with the variable `id` replaced by `with` wherever it occurs.
    pub(super) fn replace_var(
        &self,
        db: &'db dyn Db,
        t: Type<'db>,
        id: InferVarId,
        with: Type<'db>,
    ) -> Type<'db> {
        if !self.mentions(db, t, id) {
            return t;
        }
        let replace = |x: Type<'db>| self.replace_var(db, x, id, with);
        let kind = match t.kind(db) {
            TypeKind::InferVar { .. } => return Self::occurrence(db, t, with),
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(x) => TypeArg::Invariant(replace(*x)),
                        TypeArg::Covariant(x) => TypeArg::Covariant(replace(*x)),
                        TypeArg::Contravariant(x) => TypeArg::Contravariant(replace(*x)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(replace),
            },
            TypeKind::Array(elem) => TypeKind::Array(replace(*elem)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(replace),
                params: params.iter().map(|p| replace(*p)).collect(),
                ret: replace(*ret),
                suspend: *suspend,
            },
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| replace(*p)).collect())
            }
            captured @ TypeKind::Captured { .. } => captured.map_capture_bounds(replace),
            TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                lower: replace(*lower),
                upper: replace(*upper),
            },
            TypeKind::Alias {
                alias_id,
                expansion,
            } => TypeKind::Alias {
                alias_id: *alias_id,
                expansion: replace(*expansion),
            },
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. } => return t,
        };
        Type::new(db, kind, t.nullability(db))
    }

    /// What `with` gives at the variable's occurrence `var`: `α?` makes it
    /// nullable, a platform `α!` makes it platform, and `α` keeps the
    /// nullability of `with`. The null type stays nullable.
    fn occurrence(db: &'db dyn Db, var: Type<'db>, with: Type<'db>) -> Type<'db> {
        match var.nullability(db) {
            Nullability::NotNull => with,
            Nullability::Nullable => with.or_null(db),
            Nullability::Unknown if matches!(with.kind(db), TypeKind::Never) => with,
            Nullability::Unknown => with.with_top_nullability(db, Nullability::Unknown),
        }
    }

    /// Substitute every fixed variable into `t`.
    pub(crate) fn substitute(&self, db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        if !t.has_infer_var(db) {
            return t;
        }
        let recur = |x| self.substitute(db, x);
        let kind = match t.kind(db) {
            TypeKind::InferVar { id, .. } => {
                return match self.var(*id).and_then(|v| v.instantiation) {
                    Some(instantiation) => Self::occurrence(db, t, instantiation),
                    None => t,
                };
            }
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(x) => TypeArg::Invariant(recur(*x)),
                        TypeArg::Covariant(x) => TypeArg::Covariant(recur(*x)),
                        TypeArg::Contravariant(x) => TypeArg::Contravariant(recur(*x)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(recur),
            },
            TypeKind::Array(elem) => TypeKind::Array(recur(*elem)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(recur),
                params: params.iter().map(|p| recur(*p)).collect(),
                ret: recur(*ret),
                suspend: *suspend,
            },
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
            }
            captured @ TypeKind::Captured { .. } => captured.map_capture_bounds(recur),
            TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                lower: recur(*lower),
                upper: recur(*upper),
            },
            TypeKind::Alias {
                alias_id,
                expansion,
            } => TypeKind::Alias {
                alias_id: *alias_id,
                expansion: recur(*expansion),
            },
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. } => return t,
        };
        Type::new(db, kind, t.nullability(db))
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
