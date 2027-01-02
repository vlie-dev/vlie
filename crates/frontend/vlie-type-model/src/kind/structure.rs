// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parts of a type, and the walks over them.
//!
//! A type can hold one part any number of times, `Pair<X, X>` of a `Pair<Y,
//! Y>`, and be as deep as a chain of inferred declarations is long. So a
//! walk visits each distinct part once and keeps its own stack (REQ-9889).

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::TypeId;

use super::{Type, TypeKind, WarningEnhancement};
use crate::type_arg::TypeArg;

/// What a search does at one part of a type ([`Type::find_part`]).
pub(super) enum Search {
    /// Look at the parts of this part.
    Inside,
    /// Leave this part and what it holds.
    Skip,
    /// End the search.
    Found,
}

/// What a rewrite makes of one part of a type ([`Type::rewrite`]).
pub(super) enum Rewrite<'db> {
    /// The part rebuilt from its rewritten parts.
    Inside,
    /// This type, as it is.
    To(Type<'db>),
    /// What the rewrite makes of this type, which holds the part nowhere.
    As(Type<'db>),
}

impl<'db> TypeKind<'db> {
    /// Calls `visit` with each type this kind directly holds: a class type's
    /// arguments and enclosing type, an array's element, a function type's
    /// receiver, parameters and result, an intersection's components, a
    /// flexible type's bounds and the bounds a capture stores
    /// ([`TypeKind::capture_bounds`]).
    pub(super) fn for_each_part(&self, mut visit: impl FnMut(Type<'db>)) {
        match self {
            TypeKind::Applied { args, outer, .. } => {
                args.iter().filter_map(TypeArg::inner).for_each(&mut visit);
                outer.iter().copied().for_each(visit);
            }
            TypeKind::Array(elem) => visit(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                receiver.iter().chain(params).copied().for_each(&mut visit);
                visit(*ret);
            }
            TypeKind::Intersection(parts) => parts.iter().copied().for_each(visit),
            TypeKind::Flexible { lower, upper } => {
                visit(*lower);
                visit(*upper);
            }
            captured @ TypeKind::Captured { .. } => captured.capture_bounds().for_each(visit),
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. } => {}
        }
    }

    /// This kind with `map` applied to each type it directly holds
    /// ([`TypeKind::for_each_part`]).
    fn map_parts(&self, mut map: impl FnMut(Type<'db>) -> Type<'db>) -> Self {
        match self {
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(t) => TypeArg::Invariant(map(*t)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(map(*t)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(map(*t)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(map),
            },
            TypeKind::Array(elem) => TypeKind::Array(map(*elem)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(&mut map),
                params: params.iter().map(|p| map(*p)).collect(),
                ret: map(*ret),
                suspend: *suspend,
            },
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| map(*p)).collect())
            }
            TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                lower: map(*lower),
                upper: map(*upper),
            },
            captured @ TypeKind::Captured { .. } => captured.map_capture_bounds(map),
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. } => self.clone(),
        }
    }
}

impl<'db> Type<'db> {
    /// Searches this type and its parts, those of a warning enhancement
    /// included, each distinct one once, until `visit` finds one.
    pub(super) fn find_part(
        self,
        db: &'db dyn vlie_salsa::Db,
        mut visit: impl FnMut(Type<'db>) -> Search,
    ) -> bool {
        let mut seen = FxHashSet::default();
        let mut pending = Vec::new();
        let mut next = Some(self);
        while let Some(ty) = next {
            match visit(ty) {
                Search::Inside => {
                    pending.extend(ty.warning_enhancement(db).map(|ew| ew.ty));
                    ty.kind(db).for_each_part(|part| pending.push(part));
                }
                Search::Skip => {}
                Search::Found => return true,
            }
            next = loop {
                match pending.pop() {
                    Some(part) if !seen.insert(part) => {}
                    unseen => break unseen,
                }
            };
        }
        false
    }

    /// This type rewritten from its innermost parts up, each distinct part
    /// once. `step` says what becomes of a part, and `build` makes the type
    /// for a part that is rebuilt from its rewritten kind and warning
    /// enhancement.
    pub(super) fn rewrite(
        self,
        db: &'db dyn vlie_salsa::Db,
        step: impl Fn(Type<'db>) -> Rewrite<'db>,
        build: impl Fn(Type<'db>, TypeKind<'db>, Option<WarningEnhancement<'db>>) -> Type<'db>,
    ) -> Self {
        enum Task<'db> {
            Enter(Type<'db>),
            Build(Type<'db>),
            Copy { to: Type<'db>, from: Type<'db> },
        }
        // Most types are one class or variable, which needs no bookkeeping.
        let mut is_whole = self.warning_enhancement(db).is_none();
        self.kind(db).for_each_part(|_| is_whole = false);
        match step(self) {
            Rewrite::To(to) => return to,
            Rewrite::Inside if is_whole => return build(self, self.kind(db).clone(), None),
            Rewrite::Inside | Rewrite::As(_) => {}
        }
        let mut done: FxHashMap<Type<'db>, Type<'db>> = FxHashMap::default();
        let mut tasks = vec![Task::Enter(self)];
        while let Some(task) = tasks.pop() {
            let rewritten = |part: Type<'db>| done.get(&part).copied().unwrap_or(part);
            match task {
                Task::Enter(ty) if done.contains_key(&ty) => {}
                Task::Enter(ty) => match step(ty) {
                    Rewrite::To(to) => {
                        done.insert(ty, to);
                    }
                    Rewrite::As(from) => {
                        tasks.push(Task::Copy { to: ty, from });
                        tasks.push(Task::Enter(from));
                    }
                    Rewrite::Inside => {
                        tasks.push(Task::Build(ty));
                        tasks.extend(ty.warning_enhancement(db).map(|ew| Task::Enter(ew.ty)));
                        ty.kind(db)
                            .for_each_part(|part| tasks.push(Task::Enter(part)));
                    }
                },
                Task::Build(ty) => {
                    let kind = ty.kind(db).map_parts(rewritten);
                    let warning = ty.warning_enhancement(db).map(|ew| WarningEnhancement {
                        ty: rewritten(ew.ty),
                        origin: ew.origin,
                    });
                    let built = build(ty, kind, warning);
                    done.insert(ty, built);
                }
                Task::Copy { to, from } => {
                    let copied = rewritten(from);
                    done.insert(to, copied);
                }
            }
        }
        done.get(&self).copied().unwrap_or(self)
    }

    /// This type with `replace(occurrence, owner, index)` for each type
    /// parameter it holds, where that gives a type. A replacement isn't
    /// searched, and takes over the warning enhancement of the occurrence.
    pub fn replace_type_params(
        self,
        db: &'db dyn vlie_salsa::Db,
        replace: impl Fn(Type<'db>, TypeId<'db>, u16) -> Option<Type<'db>>,
    ) -> Self {
        self.rewrite(
            db,
            |ty| {
                if ty.has_type_param(db) {
                    Rewrite::Inside
                } else {
                    Rewrite::To(ty)
                }
            },
            |ty, kind, warning| {
                let leaf = match kind {
                    TypeKind::TypeParam { owner, index } => replace(ty, owner, index).unwrap_or(ty),
                    TypeKind::Error
                    | TypeKind::Never
                    | TypeKind::Unit
                    | TypeKind::Primitive(_)
                    | TypeKind::IntegerLiteral(_)
                    | TypeKind::InferVar { .. } => ty,
                    kind => return Type::new_with_warning(db, kind, ty.nullability(db), warning),
                };
                match warning {
                    Some(ew) => leaf.with_warning_enhancement(db, ew.ty, ew.origin),
                    None => leaf,
                }
            },
        )
    }

    /// Whether this type is, or contains anywhere in its structure, a type
    /// parameter `TypeParam { owner, index }` for which `wanted(owner,
    /// index)` holds. A capture's bounds count as part of its structure, and
    /// so does a warning enhancement.
    pub fn mentions_type_param_where(
        self,
        db: &'db dyn vlie_salsa::Db,
        wanted: &dyn Fn(TypeId<'db>, u16) -> bool,
    ) -> bool {
        self.has_type_param(db)
            && self.find_part(db, |ty| match ty.kind(db) {
                TypeKind::TypeParam { owner, index } if wanted(*owner, *index) => Search::Found,
                _ if ty.has_type_param(db) => Search::Inside,
                _ => Search::Skip,
            })
    }

    /// Whether this type mentions a type parameter `owner` declares, as
    /// [`Type::mentions_type_param_where`] reads it.
    pub fn mentions_type_param_of(self, db: &'db dyn vlie_salsa::Db, owner: TypeId<'db>) -> bool {
        self.mentions_type_param_where(db, &|o, _| o == owner)
    }

    /// Whether this type mentions `owner`'s `index`-th type parameter, as
    /// [`Type::mentions_type_param_where`] reads it.
    pub fn mentions_type_param(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: TypeId<'db>,
        index: u16,
    ) -> bool {
        self.mentions_type_param_where(db, &|o, i| o == owner && i == index)
    }

    /// Whether Java can write this type in a declaration, following
    /// resolved inference variables when the caller has a solver session.
    /// Captures and intersection types are non-denotable (JLS 5.1.10).
    pub fn is_java_denotable(
        self,
        db: &'db dyn vlie_salsa::Db,
        resolve: impl Fn(crate::InferVarId) -> Option<Type<'db>>,
    ) -> bool {
        let mut work = vec![self];
        let mut seen = FxHashSet::default();
        while let Some(ty) = work.pop() {
            salsa::Database::unwind_if_revision_cancelled(db);
            if !seen.insert(ty) {
                continue;
            }
            match ty.kind(db) {
                TypeKind::Captured { .. } | TypeKind::Intersection(_) => return false,
                TypeKind::InferVar { id, .. } => work.extend(resolve(*id)),
                kind => kind.for_each_part(|part| work.push(part)),
            }
        }
        true
    }

    /// Whether this Java type is reifiable (JLS 4.7): a primitive, a raw or
    /// non-generic class type, a parameterization whose every argument is an
    /// unbounded wildcard with a reifiable enclosing type, or an array of a
    /// reifiable type. `? extends Object` counts as unbounded (JLS 4.5.1). A
    /// type variable, a captured variable and an intersection never are.
    pub fn is_reifiable(self, db: &'db dyn vlie_salsa::Db) -> bool {
        let mut ty = self;
        loop {
            ty = match ty.kind(db) {
                TypeKind::Primitive(_) | TypeKind::Never | TypeKind::Unit | TypeKind::Error => {
                    return true;
                }
                TypeKind::Applied { args, outer, .. } => {
                    if !args.iter().all(|a| a.is_unbounded_wildcard(db)) {
                        return false;
                    }
                    match outer {
                        Some(outer) => *outer,
                        None => return true,
                    }
                }
                TypeKind::Array(elem) => *elem,
                TypeKind::Flexible { .. }
                | TypeKind::Function { .. }
                | TypeKind::IntegerLiteral(_)
                | TypeKind::TypeParam { .. }
                | TypeKind::Intersection(_)
                | TypeKind::InferVar { .. }
                | TypeKind::Captured { .. } => return false,
            };
        }
    }
}
