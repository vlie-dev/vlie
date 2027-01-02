// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compares two members' signatures and types.

use super::*;

/// Read-only context shared across signature comparison helpers so
/// [`Comparer`] can split borrows of its cached [`SubtypeChecker`]s cleanly.
#[derive(Copy, Clone)]
struct CompareCtx<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
}

/// Compares the types two members of one table name.
pub struct Comparer<'db> {
    ctx: CompareCtx<'db>,
    class: TypeId<'db>,
    checker: SubtypeChecker<'db>,
    /// Reusable rigid-variable checker for non-generic members (rigid = `{class}`).
    signature_checker: SubtypeChecker<'db>,
}

impl<'db> Comparer<'db> {
    /// A comparer of the members of `class`'s table, read in `view`.
    pub fn new(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> Self {
        let rigid = rigid_owners(db, view, class);
        Self {
            ctx: CompareCtx { db, view },
            class,
            checker: SubtypeChecker::new(db, view),
            signature_checker: SubtypeChecker::with_distinct_rigid(db, view, rigid),
        }
    }

    /// Whether `member` and `other` have one signature: name, kind,
    /// receivers and value parameter types.
    pub(super) fn signatures(
        &mut self,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
    ) -> SignatureMatch {
        if member.name != other.name
            || member.property != other.property
            || member.extension != other.extension
            || member.receivers.len() != other.receivers.len()
            || member.parameters.len() != other.parameters.len()
            || member.type_parameters.len() != other.type_parameters.len()
        {
            return SignatureMatch::Different;
        }
        let java = member.is_java || other.is_java;
        // A variable-arity marker is not part of a JVM method's
        // signature. Its table type describes the element, so compare
        // its array shape with the fixed parameter.
        if member.parameters.iter().zip(&other.parameters).any(|(a, b)| {
            if a.vararg == b.vararg {
                return false;
            }
            let (vararg, fixed) = if a.vararg { (a, b) } else { (b, a) };
            matches!(
                (vararg.erasure.as_deref(), fixed.erasure.as_deref().and_then(|e| e.strip_suffix("[]"))),
                (Some(element), Some(component)) if element != component
            )
        }) {
            return SignatureMatch::Different;
        }
        let ctx = self.ctx;
        let mut generic_checker;
        let checker = if let Some(method_owner) = member.method_owner {
            // `Column<S>` is no `Column<EntityID<S>>`: the type variables of the
            // class, its enclosing instance classes, and the member stand for
            // one type each.
            let mut rigid = rigid_owners(ctx.db, ctx.view, self.class);
            rigid.insert(method_owner);
            generic_checker = SubtypeChecker::with_distinct_rigid(ctx.db, ctx.view, rigid);
            &mut generic_checker
        } else {
            &mut self.signature_checker
        };
        let mut result = ctx.type_parameters_match(checker, member, other);
        if result == SignatureMatch::Different {
            return result;
        }
        let pairs = member
            .receivers
            .iter()
            .copied()
            .zip(other.receivers.iter().copied())
            .chain(
                member
                    .parameters
                    .iter()
                    .zip(&other.parameters)
                    .map(|(a, b)| {
                        (
                            ctx.parameter_for_signature(a, b),
                            ctx.parameter_for_signature(b, a),
                        )
                    }),
            );
        for (a, b) in pairs {
            let (Some(a), Some(b)) = (a, b) else {
                result = SignatureMatch::Unknown;
                continue;
            };
            let b = ctx.renamed(member, other, b);
            match ctx.parameter_types(checker, a, b, java) {
                SignatureMatch::Different => return SignatureMatch::Different,
                SignatureMatch::Unknown => result = SignatureMatch::Unknown,
                SignatureMatch::Same => {}
            }
        }
        result
    }

    /// Whether the parameters of two members of one signature also have the
    /// same JVM erasures, which tells a Java `Integer` from a Kotlin `Int`
    /// when neither overrides the other.
    pub(super) fn same_erasures(a: &TableMember<'db>, b: &TableMember<'db>) -> bool {
        a.parameters.iter().zip(&b.parameters).all(|(a, b)| {
            if a.vararg == b.vararg {
                a.erasure == b.erasure
            } else {
                let (vararg, fixed) = if a.vararg { (a, b) } else { (b, a) };
                fixed.erasure.as_deref().and_then(|e| e.strip_suffix("[]"))
                    == vararg.erasure.as_deref()
            }
        })
    }

    /// Whether `member`'s return or property type is a subtype of the one
    /// `overridden` declares, `true` when either is unknown.
    pub fn conforms(&mut self, member: &TableMember<'db>, overridden: &TableMember<'db>) -> bool {
        let (Some(own), Some(above)) = (member.ty, overridden.ty) else {
            return true;
        };
        let above = self.ctx.renamed(member, overridden, above);
        if own == above || self.checker.is_subtype(own, above) {
            return true;
        }
        (overridden.is_java && self.conforms_to_mapped(own, above))
            || self.comparison_is_uncertain(own, above)
    }

    /// A failed subtype comparison is undecided if one of the class
    /// hierarchies, including those of substituted arguments, is incomplete.
    fn comparison_is_uncertain(&self, own: Type<'db>, above: Type<'db>) -> bool {
        [own, above].into_iter().any(|ty| {
            !vlie_type_hierarchy::supertypes::comparison_hierarchy_resolved(
                self.ctx.db,
                self.ctx.view,
                ty,
            )
        })
    }

    /// Whether `own` is a subtype of `above`, a Java collection type, which
    /// Kotlin reads as its read-only or mutable interface.
    fn conforms_to_mapped(&mut self, own: Type<'db>, above: Type<'db>) -> bool {
        let db = self.ctx.db;
        if !self.is_mapped_collection(above) {
            return false;
        }
        let supertypes =
            vlie_type_hierarchy::supertypes::parameterized_supertypes(db, self.ctx.view, own);
        std::iter::once(own)
            .chain(supertypes.iter().copied())
            .any(|sup| !self.ctx.erasures_differ(sup, above) && self.arguments_conform(sup, above))
    }

    /// Whether each argument of `own` fits the same argument of `above`,
    /// whose own platform nullability accepts either.
    fn arguments_conform(&mut self, own: Type<'db>, above: Type<'db>) -> bool {
        let db = self.ctx.db;
        let (TypeKind::Applied { args: own, .. }, TypeKind::Applied { args: above, .. }) =
            (own.kind(db), above.kind(db))
        else {
            return false;
        };
        // A raw Java type states no arguments.
        above.is_empty()
            || own.len() == above.len()
                && own.iter().zip(above.iter()).all(|(own, above)| {
                    let Some(bound) = above.inner() else {
                        return true;
                    };
                    let Some(own) = own.inner() else {
                        return false;
                    };
                    let bound = bound.with_nullability_stripped(db);
                    if matches!(above, TypeArg::Contravariant(_)) {
                        self.checker
                            .is_subtype(bound, own.with_nullability_stripped(db))
                    } else {
                        self.checker.is_subtype(own, bound) || self.conforms_to_mapped(own, bound)
                    }
                })
    }

    fn is_mapped_collection(&self, ty: Type<'db>) -> bool {
        matches!(ty.kind(self.ctx.db), TypeKind::Applied { base, .. }
            if matches!(base.fqn_ref(self.ctx.db).package.as_str(), "java.util" | "java.lang")
                && vlie_metadata_kotlin::kotlin_inherited_name(&base.fqn_ref(self.ctx.db).display()).is_some())
    }

    /// Whether `member`'s property type is exactly `overridden`'s, as a `var`
    /// requires, `true` when either is unknown.
    pub fn same_type(&mut self, member: &TableMember<'db>, overridden: &TableMember<'db>) -> bool {
        let (Some(own), Some(above)) = (member.ty, overridden.ty) else {
            return true;
        };
        let above = self.ctx.renamed(member, overridden, above);
        own == above
            || own.nullability(self.ctx.db) == above.nullability(self.ctx.db)
                && self.checker.is_subtype(own, above)
                && self.checker.is_subtype(above, own)
            || self.comparison_is_uncertain(own, above)
    }
}

#[derive(Copy, Clone)]
enum DistinctCombine {
    Any,
    All,
}

impl<'db> CompareCtx<'db> {
    /// `ty`, a type `other` names, with `other`'s own type variables renamed
    /// to `member`'s (JLS 8.4.4), preserving each occurrence's nullability.
    fn renamed(
        self,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        if other.type_parameters.is_empty() || member.method_owner == other.method_owner {
            return ty;
        }
        let (Some(member_owner), Some(other_owner)) = (member.method_owner, other.method_owner)
        else {
            return ty;
        };
        rename_owner_type_params(
            self.db,
            other_owner,
            member_owner,
            member.type_parameters.len(),
            ty,
            None,
        )
    }

    /// Whether the type parameters of the two members, which declare as many,
    /// have the same bounds, in any order.
    fn type_parameters_match(
        self,
        checker: &mut SubtypeChecker<'db>,
        member: &TableMember<'db>,
        other: &TableMember<'db>,
    ) -> SignatureMatch {
        let java = member.is_java || other.is_java;
        // A type parameter without a bound has the bound `Any?`, or `Any!` in
        // Java, which `Any` equals too.
        let is_default = |bound: &Type<'db>| {
            bound.is_bare(self.db, WellKnownType::KotlinAny)
                && (java || bound.nullability(self.db) == Nullability::Nullable)
        };
        let written = |parameter: &TableTypeParameter<'db>| {
            let bounds: Option<Vec<Type<'db>>> = parameter.bounds.iter().copied().collect();
            bounds.map(|bounds| bounds.into_iter().filter(|b| !is_default(b)).collect())
        };
        let mut result = SignatureMatch::Same;
        for (own, above) in member.type_parameters.iter().zip(&other.type_parameters) {
            let (Some(own), Some(above)): (Option<Vec<_>>, Option<Vec<_>>) =
                (written(own), written(above))
            else {
                result = SignatureMatch::Unknown;
                continue;
            };
            let above: Vec<_> = above
                .into_iter()
                .map(|b| self.renamed(member, other, b))
                .collect();
            match self.bounds_match(checker, &own, &above, java) {
                SignatureMatch::Different => return SignatureMatch::Different,
                SignatureMatch::Unknown => result = SignatureMatch::Unknown,
                SignatureMatch::Same => {}
            }
        }
        result
    }

    /// Whether each of the bounds `own` is one of `above` and the reverse.
    fn bounds_match(
        self,
        checker: &mut SubtypeChecker<'db>,
        own: &[Type<'db>],
        above: &[Type<'db>],
        java: bool,
    ) -> SignatureMatch {
        if own.len() != above.len() {
            return SignatureMatch::Different;
        }
        let mut result = SignatureMatch::Same;
        for (bounds, others) in [(own, above), (above, own)] {
            for &bound in bounds {
                let mut saw_same = false;
                let mut saw_unknown = false;
                for &other in others {
                    match self.parameter_types(checker, bound, other, java) {
                        SignatureMatch::Same => {
                            saw_same = true;
                            break;
                        }
                        SignatureMatch::Unknown => saw_unknown = true,
                        SignatureMatch::Different => {}
                    }
                }
                if saw_same {
                    continue;
                }
                if !saw_unknown {
                    return SignatureMatch::Different;
                }
                result = SignatureMatch::Unknown;
            }
        }
        result
    }

    /// The full type of a vararg parameter when compared with a fixed one.
    /// The declared element erasure distinguishes a Java primitive array
    /// from a reference array of wrappers after Kotlin maps both elements
    /// to the same classifier.
    fn parameter_for_signature(
        self,
        parameter: &TableParameter<'db>,
        other: &TableParameter<'db>,
    ) -> Option<Type<'db>> {
        let element = parameter.ty?;
        if !parameter.vararg || other.vararg {
            return Some(element);
        }
        let db = self.db;
        if let Some(primitive) = vlie_type_views::kotlin_view::primitive_of(db, element)
            && parameter.erasure.as_deref() != Some(primitive.kotlin_name())
        {
            let base =
                vlie_declaration_index::kotlin_builtin_type_id_in_view(db, self.view, "Array")?;
            return Some(Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([TypeArg::Covariant(element)]),
                    outer: None,
                },
                Nullability::NotNull,
            ));
        }
        Some(vlie_type_views::kotlin_view::vararg_parameter(
            db, self.view, element,
        ))
    }

    fn parameter_types(
        self,
        checker: &mut SubtypeChecker<'db>,
        a: Type<'db>,
        b: Type<'db>,
        java: bool,
    ) -> SignatureMatch {
        let db = self.db;
        if a == b {
            return SignatureMatch::Same;
        }
        if self.definite_nullness_differs(a, b) {
            return SignatureMatch::Different;
        }
        let platform = |ty: Type<'db>| ty.nullability(db) == Nullability::Unknown;
        if java || platform(a) || platform(b) {
            let (a, b) = (
                a.with_nullability_stripped(db),
                b.with_nullability_stripped(db),
            );
            if a == b || checker.kotlin_override_parameter_matches(a, b) {
                return SignatureMatch::Same;
            }
        } else if a.nullability(db) != b.nullability(db) {
            return SignatureMatch::Different;
        } else if checker.is_subtype(a, b) && checker.is_subtype(b, a) {
            return SignatureMatch::Same;
        }
        if self.distinct(a, b) {
            SignatureMatch::Different
        } else {
            SignatureMatch::Unknown
        }
    }

    /// JVM signature enhancement can require a definitely non-null variable,
    /// also nested inside an argument of a Java function interface. Platform
    /// nullability comparison preserves that distinction even for a projected
    /// contravariant argument: an unconstrained Kotlin `V` can still hold null.
    /// A platform occurrence leaves the qualifier open.
    fn definite_nullness_differs(self, a: Type<'db>, b: Type<'db>) -> bool {
        let db = self.db;
        let mut work = vec![(a, b)];
        let mut visited: rustc_hash::FxHashSet<(Type<'db>, Type<'db>)> =
            rustc_hash::FxHashSet::default();
        while let Some((lhs, rhs)) = work.pop() {
            if !visited.insert((lhs, rhs)) {
                continue;
            }
            match (lhs.kind(db), rhs.kind(db)) {
                (TypeKind::TypeParam { .. }, TypeKind::Intersection(parts))
                | (TypeKind::Intersection(parts), TypeKind::TypeParam { .. }) => {
                    let ordinary = if matches!(lhs.kind(db), TypeKind::TypeParam { .. }) {
                        lhs
                    } else {
                        rhs
                    };
                    if matches!(parts.as_ref(), [variable, any] if any.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
                        && (self.distinct(ordinary, *variable)
                            || (ordinary.nullability(db) != Nullability::Unknown
                                && vlie_type_hierarchy::kotlin_nullability::holds_null(db, self.view, ordinary))))
                    {
                        return true;
                    }
                }
                (
                    TypeKind::Applied {
                        args: a_args,
                        outer: a_outer,
                        ..
                    },
                    TypeKind::Applied {
                        args: b_args,
                        outer: b_outer,
                        ..
                    },
                ) => {
                    if a_args.len() == b_args.len() {
                        for (aa, ba) in a_args.iter().zip(b_args.iter()) {
                            if let (Some(ai), Some(bi)) = (aa.inner(), ba.inner()) {
                                work.push((ai, bi));
                            }
                        }
                    }
                    if let (Some(ao), Some(bo)) = (a_outer, b_outer) {
                        work.push((*ao, *bo));
                    }
                }
                (TypeKind::Array(ae), TypeKind::Array(be)) => work.push((*ae, *be)),
                (
                    TypeKind::Function {
                        receiver: ra,
                        params: pa,
                        ret: reta,
                        ..
                    },
                    TypeKind::Function {
                        receiver: rb,
                        params: pb,
                        ret: retb,
                        ..
                    },
                ) => {
                    if let (Some(a_rec), Some(b_rec)) = (ra, rb) {
                        work.push((*a_rec, *b_rec));
                    }
                    if pa.len() == pb.len() {
                        for (&ap, &bp) in pa.iter().zip(pb.iter()) {
                            work.push((ap, bp));
                        }
                    }
                    work.push((*reta, *retb));
                }
                (TypeKind::Flexible { lower, upper }, _) => {
                    work.push((*lower, rhs));
                    work.push((*upper, rhs));
                }
                (_, TypeKind::Flexible { lower, upper }) => {
                    work.push((lhs, *lower));
                    work.push((lhs, *upper));
                }
                _ => {}
            }
        }
        false
    }

    /// Whether two resolved types certainly differ: in nullability, in a
    /// classifier or in one of their arguments. Types that differ only in a
    /// projection, and any pair the model can't relate, stay undecided.
    fn distinct(self, a: Type<'db>, b: Type<'db>) -> bool {
        enum Frame<'db> {
            Enter(Type<'db>, Type<'db>),
            Exit {
                key: (Type<'db>, Type<'db>),
                combine: DistinctCombine,
                children: Vec<(Type<'db>, Type<'db>)>,
            },
        }
        let db = self.db;
        let mut memo: rustc_hash::FxHashMap<(Type<'db>, Type<'db>), bool> =
            rustc_hash::FxHashMap::default();
        let mut in_progress: rustc_hash::FxHashSet<(Type<'db>, Type<'db>)> =
            rustc_hash::FxHashSet::default();
        let mut stack = vec![Frame::Enter(a, b)];
        while let Some(frame) = stack.pop() {
            match frame {
                Frame::Enter(lhs, rhs) => {
                    let key = (lhs, rhs);
                    if memo.contains_key(&key) || !in_progress.insert(key) {
                        continue;
                    }
                    let nullability = [lhs.nullability(db), rhs.nullability(db)];
                    if !nullability.contains(&Nullability::Unknown)
                        && nullability[0] != nullability[1]
                    {
                        in_progress.remove(&key);
                        memo.insert(key, true);
                        continue;
                    }
                    let step = match (lhs.kind(db), rhs.kind(db)) {
                        (
                            TypeKind::Applied {
                                base: a_base,
                                args: a_args,
                                ..
                            },
                            TypeKind::Applied {
                                base: b_base,
                                args: b_args,
                                ..
                            },
                        ) => {
                            if a_base != b_base && self.erasures_differ(lhs, rhs) {
                                Ok(true)
                            } else if a_args.len() == b_args.len() {
                                let children: Vec<_> = a_args
                                    .iter()
                                    .zip(b_args.iter())
                                    .filter_map(|(a, b)| Some((a.inner()?, b.inner()?)))
                                    .collect();
                                Err((DistinctCombine::Any, children))
                            } else {
                                Ok(false)
                            }
                        }
                        (TypeKind::Primitive(a), TypeKind::Primitive(b)) => Ok(a != b),
                        (TypeKind::Array(a), TypeKind::Array(b)) => {
                            Err((DistinctCombine::Any, vec![(*a, *b)]))
                        }
                        (
                            TypeKind::Function {
                                receiver: a_receiver,
                                params: a_params,
                                ret: a_ret,
                                suspend: a_suspend,
                            },
                            TypeKind::Function {
                                receiver: b_receiver,
                                params: b_params,
                                ret: b_ret,
                                suspend: b_suspend,
                            },
                        ) => {
                            if a_suspend != b_suspend
                                || a_receiver.is_some() != b_receiver.is_some()
                                || a_params.len() != b_params.len()
                            {
                                Ok(true)
                            } else {
                                let children: Vec<_> = a_receiver
                                    .iter()
                                    .chain(a_params.iter())
                                    .chain([a_ret])
                                    .zip(b_receiver.iter().chain(b_params.iter()).chain([b_ret]))
                                    .map(|(&a, &b)| (a, b))
                                    .collect();
                                Err((DistinctCombine::Any, children))
                            }
                        }
                        (
                            TypeKind::TypeParam {
                                owner: a_owner,
                                index: a_index,
                            },
                            TypeKind::TypeParam {
                                owner: b_owner,
                                index: b_index,
                            },
                        ) => Ok(a_owner != b_owner || a_index != b_index),
                        (TypeKind::Flexible { lower, upper }, _) => {
                            Err((DistinctCombine::All, vec![(*lower, rhs), (*upper, rhs)]))
                        }
                        (_, TypeKind::Flexible { lower, upper }) => {
                            Err((DistinctCombine::All, vec![(lhs, *lower), (lhs, *upper)]))
                        }
                        (TypeKind::Function { .. }, TypeKind::Applied { base, .. }) => {
                            self.distinct_function_vs_applied_step(lhs, rhs, *base)
                        }
                        (TypeKind::Applied { base, .. }, TypeKind::Function { .. }) => {
                            self.distinct_function_vs_applied_step(rhs, lhs, *base)
                        }
                        (TypeKind::Array(elem), TypeKind::Applied { base, .. }) => {
                            self.distinct_array_vs_applied_step(*elem, rhs, *base)
                        }
                        (TypeKind::Applied { base, .. }, TypeKind::Array(elem)) => {
                            self.distinct_array_vs_applied_step(*elem, lhs, *base)
                        }
                        (TypeKind::Primitive(p), TypeKind::Applied { base, .. })
                        | (TypeKind::Applied { base, .. }, TypeKind::Primitive(p)) => {
                            Ok(!is_primitive_class(db, *base, *p))
                        }
                        (TypeKind::Unit, TypeKind::Applied { base, .. })
                        | (TypeKind::Applied { base, .. }, TypeKind::Unit) => {
                            Ok(!base.is(db, WellKnownType::KotlinUnit))
                        }
                        (TypeKind::Never, TypeKind::Applied { base, .. })
                        | (TypeKind::Applied { base, .. }, TypeKind::Never) => {
                            Ok(!base.is(db, WellKnownType::KotlinNothing))
                        }
                        (
                            TypeKind::TypeParam { .. },
                            TypeKind::Applied { .. }
                            | TypeKind::Primitive(_)
                            | TypeKind::Array(_)
                            | TypeKind::Function { .. }
                            | TypeKind::Unit
                            | TypeKind::Never,
                        )
                        | (
                            TypeKind::Applied { .. }
                            | TypeKind::Primitive(_)
                            | TypeKind::Array(_)
                            | TypeKind::Function { .. }
                            | TypeKind::Unit
                            | TypeKind::Never,
                            TypeKind::TypeParam { .. },
                        )
                        | (
                            TypeKind::Primitive(_),
                            TypeKind::Array(_)
                            | TypeKind::Function { .. }
                            | TypeKind::Unit
                            | TypeKind::Never,
                        )
                        | (
                            TypeKind::Array(_)
                            | TypeKind::Function { .. }
                            | TypeKind::Unit
                            | TypeKind::Never,
                            TypeKind::Primitive(_),
                        )
                        | (
                            TypeKind::Array(_),
                            TypeKind::Function { .. } | TypeKind::Unit | TypeKind::Never,
                        )
                        | (
                            TypeKind::Function { .. } | TypeKind::Unit | TypeKind::Never,
                            TypeKind::Array(_),
                        )
                        | (TypeKind::Function { .. }, TypeKind::Unit | TypeKind::Never)
                        | (TypeKind::Unit | TypeKind::Never, TypeKind::Function { .. })
                        | (TypeKind::Unit, TypeKind::Never)
                        | (TypeKind::Never, TypeKind::Unit) => Ok(true),
                        _ => Ok(false),
                    };
                    match step {
                        Ok(value) => {
                            in_progress.remove(&key);
                            memo.insert(key, value);
                        }
                        Err((combine, children)) => {
                            stack.push(Frame::Exit {
                                key,
                                combine,
                                children: children.clone(),
                            });
                            for &(c_lhs, c_rhs) in children.iter().rev() {
                                if !memo.contains_key(&(c_lhs, c_rhs)) {
                                    stack.push(Frame::Enter(c_lhs, c_rhs));
                                }
                            }
                        }
                    }
                }
                Frame::Exit {
                    key,
                    combine,
                    children,
                } => {
                    in_progress.remove(&key);
                    let value = match combine {
                        DistinctCombine::Any => children
                            .iter()
                            .any(|child| memo.get(child).copied().unwrap_or(false)),
                        DistinctCombine::All => children
                            .iter()
                            .all(|child| memo.get(child).copied().unwrap_or(false)),
                    };
                    memo.insert(key, value);
                }
            }
        }
        memo.get(&(a, b)).copied().unwrap_or(false)
    }

    fn distinct_function_vs_applied_step(
        self,
        fn_ty: Type<'db>,
        applied_ty: Type<'db>,
        base: TypeId<'db>,
    ) -> Result<bool, (DistinctCombine, Vec<(Type<'db>, Type<'db>)>)> {
        if vlie_type_views::function_class::is_kotlin_function_class(self.db, base) {
            match vlie_type_views::function_class::function_class(self.db, self.view, fn_ty) {
                Some(fn_as_applied) => {
                    Err((DistinctCombine::Any, vec![(fn_as_applied, applied_ty)]))
                }
                None => Ok(false),
            }
        } else {
            Ok(true)
        }
    }

    fn distinct_array_vs_applied_step(
        self,
        elem: Type<'db>,
        applied_ty: Type<'db>,
        base: TypeId<'db>,
    ) -> Result<bool, (DistinctCombine, Vec<(Type<'db>, Type<'db>)>)> {
        if is_kotlin_array_class(self.db, base) {
            match vlie_type_views::kotlin_view::array_element(self.db, self.view, applied_ty) {
                Some(other_elem) => Err((DistinctCombine::Any, vec![(elem, other_elem)])),
                None => Ok(false),
            }
        } else {
            Ok(true)
        }
    }

    fn erasures_differ(self, a: Type<'db>, b: Type<'db>) -> bool {
        let db = self.db;
        let erasure =
            |ty: Type<'db>| parameter_erasure_name(db, self.view, ty.with_nullability_stripped(db));
        matches!((erasure(a), erasure(b)), (Some(a), Some(b)) if a != b)
    }
}

/// `class` and every enclosing instance class whose type variables are rigid
/// inside `class`'s member signatures.
fn rigid_owners<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> FxHashSet<TypeId<'db>> {
    let mut rigid = FxHashSet::default();
    let mut current = Some(class);
    while let Some(c) = current {
        if !rigid.insert(c) {
            break;
        }
        current = vlie_declaration_index::enclosing_instance_class_in(db, view, c);
    }
    rigid
}

fn is_primitive_class(db: &dyn Db, base: TypeId<'_>, p: vlie_type_model::PrimitiveType) -> bool {
    vlie_type_views::kotlin_view::kotlin_primitive_class(db, base) == Some(p)
        || vlie_type_model::PrimitiveType::from_boxed_class_name(&base.fqn_ref(db).display())
            == Some(p)
}

fn is_kotlin_array_class(db: &dyn Db, base: TypeId<'_>) -> bool {
    let fqn = base.fqn_ref(db);
    let [name] = fqn.class_path.as_ref() else {
        return false;
    };
    fqn.package.as_str() == "kotlin"
        && (name.as_str() == "Array"
            || name
                .as_str()
                .strip_suffix("Array")
                .and_then(vlie_type_model::PrimitiveType::from_kotlin_name)
                .is_some())
}
