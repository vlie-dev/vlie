// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::plumbing::AsId;
use vlie_def::Variance;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use super::primitives::common_primitive_widening;
use crate::supertypes;

/// Upper bound on entries retained in [`super::SubtypeChecker::lub_memo`] so a
/// long-lived checker cannot grow unboundedly across many distinct operand sets.
const MAX_LUB_MEMO: usize = 512;

/// Recursion depth limit for [`with_unbounded_wildcards`].
const MAX_WILDCARD_REWRITE_DEPTH: usize = 32;

impl<'db> super::SubtypeChecker<'db> {
    // ── Common supertype (LUB) ────────────────────────────────────────

    pub(super) fn compute_common_supertype(&mut self, a: Type<'db>, b: Type<'db>) -> Type<'db> {
        // Same type → identity
        if a == b {
            return a;
        }

        let db = self.db;
        let expand_alias = |mut ty: Type<'db>| {
            while let TypeKind::Alias { expansion, .. } = ty.kind(db) {
                ty = *expansion;
            }
            ty
        };
        let a = expand_alias(a);
        let b = expand_alias(b);
        if a == b {
            return a;
        }

        let a_kind = a.kind(db);
        let b_kind = b.kind(db);

        // Error is transparent: other type wins
        if matches!(a_kind, TypeKind::Error) {
            return b;
        }
        if matches!(b_kind, TypeKind::Error) {
            return a;
        }

        // Bottom (`Never` or `kotlin.Nothing`): other type wins, preserving
        // nullable bottom (`Nothing?` / `null`) as nullable on the result.
        let is_bottom = |t: Type<'db>, k: &TypeKind<'db>| {
            matches!(k, TypeKind::Never) || t.is_bare(db, WellKnownType::KotlinNothing)
        };
        if is_bottom(a, a_kind) {
            return join_with_bottom(db, self.view, b, a);
        }
        if is_bottom(b, b_kind) {
            return join_with_bottom(db, self.view, a, b);
        }

        // Postponed is absorbing, symmetric with `is_subtype`'s Rule 2: an
        // unsolved PCLA variable carries no information yet, so the other
        // side wins regardless of argument order.
        if matches!(a_kind, TypeKind::InferVar { .. }) {
            return b;
        }
        if matches!(b_kind, TypeKind::InferVar { .. }) {
            return a;
        }

        if let Some(common) = self.integer_literal_supertype(a, b) {
            return common;
        }

        // Nominal, intersection, type-variable, capture, and reference-array
        // pairs all go through the order-independent LUB so argument merging
        // and minimal shared ancestors never depend on operand order.
        let is_lub_operand = |k: &TypeKind<'db>| {
            matches!(
                k,
                TypeKind::Applied { .. }
                    | TypeKind::Intersection(_)
                    | TypeKind::TypeParam { .. }
                    | TypeKind::Captured { .. }
            )
        };
        let both_ref_arrays = matches!(
            (&a_kind, &b_kind),
            (TypeKind::Array(ae), TypeKind::Array(be))
                if !matches!(ae.kind(db), TypeKind::Primitive(_))
                    && !matches!(be.kind(db), TypeKind::Primitive(_))
        );
        if (is_lub_operand(a_kind) && is_lub_operand(b_kind)) || both_ref_arrays {
            return self.compute_jls_lub(&[a, b]);
        }

        self.compute_fallback_supertype(a, b)
    }

    /// Fallback common supertype for pairs that are not both nominal,
    /// intersection, type-variable, capture, or reference-array types
    /// (primitives, function types, primitive arrays, `Unit`, mixed pairs).
    /// Never delegates the outer pair back to [`Self::compute_jls_lub`] (only
    /// function return types recurse to join their components).
    fn compute_fallback_supertype(&mut self, a: Type<'db>, b: Type<'db>) -> Type<'db> {
        if a == b {
            return a;
        }
        if let Some(top) = self.supertype_of_all(&[a, b]) {
            return top;
        }

        let db = self.db;
        let a_kind = a.kind(db);
        let b_kind = b.kind(db);

        let is_kotlin = crate::kotlin_view::is_kotlin(self.view);
        // Java primitive widening (JLS §5.1.2 / §15.25.2); Kotlin has no
        // implicit widening between primitive types.
        if !is_kotlin
            && let (TypeKind::Primitive(ap), TypeKind::Primitive(bp)) = (&a_kind, &b_kind)
            && let Some(common) = common_primitive_widening(*ap, *bp)
        {
            return Type::new_primitive(db, common);
        }

        let result_nullability = if a.nullability(db) == Nullability::Nullable
            || b.nullability(db) == Nullability::Nullable
            || (is_kotlin
                && (crate::kotlin_view::holds_null(db, self.view, a)
                    || crate::kotlin_view::holds_null(db, self.view, b)))
        {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        };

        // Kotlin function types with matching receiver, suspend flag, and
        // equal parameter types join covariantly on their return type.
        if is_kotlin
            && let (
                TypeKind::Function {
                    receiver: arecv,
                    params: ap,
                    ret: ar,
                    suspend: asusp,
                },
                TypeKind::Function {
                    receiver: brecv,
                    params: bp,
                    ret: br,
                    suspend: bsusp,
                },
            ) = (&a_kind, &b_kind)
            && arecv == brecv
            && asusp == bsusp
            && ap == bp
        {
            let ret = self.compute_common_supertype(*ar, *br);
            return Type::new(
                db,
                TypeKind::Function {
                    receiver: *arecv,
                    params: ap.clone(),
                    ret,
                    suspend: *asusp,
                },
                result_nullability,
            );
        }

        // Function types of equal arity and suspension share a function LUB
        // with contravariant parameters and covariant result.
        if let Some(func) = self.lub_functions(&[a, b]) {
            return func;
        }

        // Neither is a subtype of the other and no ancestor is common to both.
        self.get_or_create_object_type(result_nullability)
    }

    /// Least upper bound of homogeneous-arity function types (`suspend` and
    /// total parameter count equal): parameters merge contravariantly (most
    /// specific common subtype) and returns merge covariantly via `compute_jls_lub`.
    fn lub_functions(&mut self, operands: &[Type<'db>]) -> Option<Type<'db>> {
        let db = self.db;
        let parts: Vec<(Option<Type<'db>>, &[Type<'db>], Type<'db>, bool)> = operands
            .iter()
            .map(|t| match t.kind(db) {
                TypeKind::Function {
                    receiver,
                    params,
                    ret,
                    suspend,
                } => Some((*receiver, params.as_ref(), *ret, *suspend)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let &(first_recv, first_params, _, suspend) = parts.first()?;
        let total_params = usize::from(first_recv.is_some()) + first_params.len();
        if !parts
            .iter()
            .all(|(r, p, _, s)| *s == suspend && usize::from(r.is_some()) + p.len() == total_params)
        {
            return None;
        }
        let all_have_receiver = parts.iter().all(|(r, _, _, _)| r.is_some());
        let mut merged_inputs = Vec::with_capacity(total_params);
        for slot in 0..total_params {
            let slot_types: Vec<Type<'db>> = parts
                .iter()
                .map(|(r, p, _, _)| match r {
                    Some(recv) if slot == 0 => *recv,
                    Some(_) => p[slot - 1],
                    None => p[slot],
                })
                .collect();
            let chosen = if slot_types.iter().all(|&t| t == slot_types[0]) {
                slot_types[0]
            } else if let Some(existing) = slot_types.iter().copied().find(|&cand| {
                slot_types
                    .iter()
                    .all(|&other| self.check_subtype(cand, other))
            }) {
                existing
            } else if crate::kotlin_view::is_kotlin(self.view) {
                crate::infer::kotlin::resolve_upper_glb(db, self.view, &slot_types)
            } else {
                return None;
            };
            merged_inputs.push(chosen);
        }
        let rets: Vec<Type<'db>> = parts
            .iter()
            .map(|(_, _, ret, _)| {
                if matches!(ret.kind(db), TypeKind::Unit)
                    && crate::kotlin_view::is_kotlin(self.view)
                {
                    crate::kotlin_view::unit_type(db, self.view)
                } else {
                    *ret
                }
            })
            .collect();
        let ret = self.compute_jls_lub(&rets);
        let nullability = if operands
            .iter()
            .any(|t| t.nullability(db) == Nullability::Nullable)
        {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        };
        let (receiver, params) = if all_have_receiver {
            let recv = merged_inputs.remove(0);
            (Some(recv), merged_inputs.into_boxed_slice())
        } else {
            (None, merged_inputs.into_boxed_slice())
        };
        Some(Type::new(
            db,
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            },
            nullability,
        ))
    }

    /// The least upper bound of the set `types` by JLS 4.10.4, taken over the
    /// whole set at once so the order of `types` never changes it: the
    /// erased supertypes every type shares, cut to the minimal ones, none of
    /// which has another below it, each parameterized by merging every
    /// type's parameterization of it ([`Self::merge_parameterizations`]), as
    /// one class or interface or an intersection of several. `Integer` and
    /// `String` give `Serializable & Comparable<? extends Serializable &
    /// Comparable<?> & ...> & Constable & ConstantDesc`, as javac's does. A
    /// set holding anything but class, interface and intersection types,
    /// once each capture stands for its upper bound, takes
    /// [`Self::compute_fallback_supertype`].
    pub(super) fn compute_jls_lub(&mut self, types: &[Type<'db>]) -> Type<'db> {
        let db = self.db;
        let expand_alias = |mut ty: Type<'db>| {
            while let TypeKind::Alias { expansion, .. } = ty.kind(db) {
                ty = *expansion;
            }
            ty
        };
        let is_bottom = |t: Type<'db>| {
            matches!(t.kind(db), TypeKind::Never) || t.is_bare(db, WellKnownType::KotlinNothing)
        };
        let has_nullable_bottom = types
            .iter()
            .map(|t| expand_alias(*t))
            .any(|t| is_bottom(t) && t.nullability(db) == Nullability::Nullable);
        // An `Error`, the bottom type or an unsolved variable says nothing
        // about the lub's shape (nullable bottom still marks the result
        // nullable below).
        let transparent = |t: &Type<'db>| {
            matches!(t.kind(db), TypeKind::Error | TypeKind::InferVar { .. }) || is_bottom(*t)
        };
        let mut operands = distinct(
            types
                .iter()
                .map(|t| expand_alias(*t))
                .filter(|t| !transparent(t)),
        );
        self.settle_integer_literals(&mut operands);
        if operands.is_empty() {
            // Order-independent resolution over transparent operands only:
            // prefer a bottom type (nullable if any bottom is nullable) over an
            // unsolved variable, and never attach `Nullable` to `Error`.
            if has_nullable_bottom
                && let Some(bottom) = types
                    .iter()
                    .map(|t| expand_alias(*t))
                    .filter(|t| is_bottom(*t) && t.nullability(db) == Nullability::Nullable)
                    .min_by_key(|t| t.as_id())
            {
                return bottom;
            }
            if let Some(bottom) = types
                .iter()
                .map(|t| expand_alias(*t))
                .filter(|t| is_bottom(*t))
                .min_by_key(|t| t.as_id())
            {
                return bottom;
            }
            if let Some(var) = types
                .iter()
                .map(|t| expand_alias(*t))
                .filter(|t| matches!(t.kind(db), TypeKind::InferVar { .. }))
                .min_by_key(|t| t.as_id())
            {
                return var;
            }
            return Type::new_error(db);
        }
        // A lub inside a merge, or inside a subtype check whose visited pairs
        // cut its own checks short, depends on that state, so only one made
        // from neither is memoized.
        let memo_key = (self.lub_in_progress.is_empty() && self.visited.is_empty()).then(|| {
            let mut key = operands.clone();
            key.sort_by_key(|t| t.as_id());
            key.into_boxed_slice()
        });
        let lub = if let Some(lub) = memo_key.as_ref().and_then(|key| self.lub_memo.get(key)) {
            *lub
        } else {
            let lub = self.lub_of_operands(operands);
            if let Some(key) = memo_key
                && self.lub_memo.len() < MAX_LUB_MEMO
            {
                self.lub_memo.insert(key, lub);
            }
            lub
        };
        // Preserve an untyped `IntegerLiteral` so the constraint solver's
        // `KotlinPolicy::approximate` can settle it against upper bounds (e.g.
        // `val x: Long? = pick(1, null)`) before applying lower-bound
        // nullability. Never attach `Nullable` to canonically `NotNull` kinds.
        if has_nullable_bottom
            && lub.nullability(db) != Nullability::Nullable
            && !matches!(
                lub.kind(db),
                TypeKind::Error
                    | TypeKind::Unit
                    | TypeKind::Primitive(_)
                    | TypeKind::IntegerLiteral(_)
            )
        {
            Type::new(db, lub.kind(db).clone(), Nullability::Nullable)
        } else {
            lub
        }
    }

    /// [`Self::compute_jls_lub`] of `operands`, distinct and none of them
    /// transparent, at least one of them.
    fn lub_of_operands(&mut self, mut operands: Vec<Type<'db>>) -> Type<'db> {
        let db = self.db;
        if let Some(top) = self.supertype_of_all(&operands) {
            return top;
        }
        // Type variables whose bounds reach one type variable have it as
        // their lub, because javac's `Types.lub` keeps a type variable among
        // each operand's erased supertypes: `CAP of ? extends T` and `CAP of
        // ? extends T` give `T`.
        let chains: Vec<Vec<Type<'db>>> = operands
            .iter()
            .map(|t| self.type_variable_chain(*t))
            .collect();
        if let Some(shared) = chains[0]
            .iter()
            .find(|v| chains[1..].iter().all(|chain| chain.contains(v)))
        {
            let nullability = if operands
                .iter()
                .any(|t| t.nullability(db) == Nullability::Nullable)
            {
                Nullability::Nullable
            } else {
                shared.nullability(db)
            };
            return Type::new(db, shared.kind(db).clone(), nullability);
        }
        // A capture's or a type variable's supertypes are itself and its
        // bounds' (JLS 4.10.2), so past a subtype relation and a shared type
        // variable its lub is its bounds'. A type variable no other operand
        // reaches is no candidate itself: `CAP of ? extends T` and `CAP of ?
        // extends U` for unrelated `T` and `U` give `Object`, never `U`.
        if operands.iter().any(|t| {
            matches!(
                t.kind(db),
                TypeKind::Captured { .. } | TypeKind::TypeParam { .. }
            )
        }) {
            operands = distinct(operands.iter().map(|t| self.class_bound_of(*t)));
            if let Some(top) = self.supertype_of_all(&operands) {
                return top;
            }
        }
        // Merge all components together so that an intermediate intersection
        // or wildcard merge cannot make the answer depend on arm order.
        if let Some(elements) = operands
            .iter()
            .map(|t| match t.kind(db) {
                TypeKind::Array(e) if !matches!(e.kind(db), TypeKind::Primitive(_)) => Some(*e),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        {
            let element = self.compute_jls_lub(&elements);
            let nullability = if operands
                .iter()
                .any(|t| t.nullability(db) == Nullability::Nullable)
            {
                Nullability::Nullable
            } else if operands
                .iter()
                .any(|t| t.nullability(db) == Nullability::Unknown)
            {
                Nullability::Unknown
            } else {
                Nullability::NotNull
            };
            return Type::new(db, TypeKind::Array(element), nullability);
        }
        if let Some(func) = self.lub_functions(&operands) {
            return func;
        }
        let class_or_intersection = |t: &Type<'db>| {
            matches!(
                t.kind(db),
                TypeKind::Applied { .. } | TypeKind::Intersection(_)
            )
        };
        if !operands.iter().all(class_or_intersection) {
            let (first, rest) = operands.split_first().expect("checked non-empty");
            return rest
                .iter()
                .fold(*first, |acc, t| self.compute_fallback_supertype(acc, *t));
        }
        let is_kotlin = crate::kotlin_view::is_kotlin(self.view);
        let nullability = if operands.iter().any(|t| {
            t.nullability(db) == Nullability::Nullable
                || (is_kotlin && crate::kotlin_view::holds_null(db, self.view, *t))
        }) {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        };
        // Each operand's supertypes, itself included, keyed by erasure in a
        // single pass over `parameterized_supertypes` (which already returns
        // the transitive closure). An intersection's supertypes are its
        // components' (JLS 4.10.2). Each entry keeps the supertype itself, so
        // its arguments and its enclosing type both reach the merge.
        let view = self.view;
        let serializable = self.java_serializable();
        let closure = |db: &'db dyn Db,
                       t: Type<'db>,
                       record_order: bool|
         -> (Vec<TypeId<'db>>, FxHashMap<TypeId<'db>, Type<'db>>) {
            let mut order: Vec<TypeId<'db>> = Vec::new();
            let mut map: FxHashMap<TypeId<'db>, Type<'db>> = FxHashMap::default();
            let insert = |map: &mut FxHashMap<TypeId<'db>, Type<'db>>,
                          order: &mut Vec<TypeId<'db>>,
                          base: TypeId<'db>,
                          ty: Type<'db>| {
                if let std::collections::hash_map::Entry::Vacant(entry) = map.entry(base) {
                    entry.insert(ty);
                    if record_order {
                        order.push(base);
                    }
                }
            };
            let not_null = |ty: Type<'db>| {
                if ty.nullability(db) == Nullability::NotNull {
                    ty
                } else {
                    Type::new(db, ty.kind(db).clone(), Nullability::NotNull)
                }
            };
            match t.kind(db) {
                TypeKind::Intersection(parts) => {
                    let seeds: Vec<Type<'db>> = parts.iter().map(|&p| not_null(p)).collect();
                    for &seed in &seeds {
                        if let TypeKind::Applied { base, .. } = seed.kind(db) {
                            insert(&mut map, &mut order, *base, seed);
                        }
                    }
                    for seed in seeds {
                        for &sup in supertypes::parameterized_supertypes(db, view, seed).iter() {
                            if let TypeKind::Applied { base, .. } = sup.kind(db) {
                                insert(&mut map, &mut order, *base, sup);
                            }
                        }
                    }
                }
                TypeKind::Applied { base, .. } => {
                    let seed = not_null(t);
                    insert(&mut map, &mut order, *base, seed);
                    for &sup in supertypes::parameterized_supertypes(db, view, seed).iter() {
                        if let TypeKind::Applied { base: sup_base, .. } = sup.kind(db) {
                            insert(&mut map, &mut order, *sup_base, sup);
                        }
                    }
                }
                _ => {}
            }
            // A Kotlin builtin's declaration doesn't name the Java
            // interface its JVM class implements.
            if let Some((ser_base, ser_ty)) = serializable
                && !map.contains_key(&ser_base)
                && map
                    .keys()
                    .any(|base| super::is_serializable_builtin(db, *base))
            {
                insert(&mut map, &mut order, ser_base, ser_ty);
            }
            (order, map)
        };
        let mut closures: Vec<FxHashMap<TypeId<'db>, Type<'db>>> =
            Vec::with_capacity(operands.len());
        let mut first_order: Vec<TypeId<'db>> = Vec::new();
        for (idx, &operand) in operands.iter().enumerate() {
            let (order, map) = closure(db, operand, idx == 0);
            if idx == 0 {
                first_order = order;
            }
            closures.push(map);
        }
        // A supertype every operand shares, with each operand's
        // parameterization of it.
        let shared: Vec<(TypeId<'db>, Vec<Type<'db>>)> = first_order
            .into_iter()
            .filter_map(|base| {
                closures
                    .iter()
                    .map(|c| c.get(&base).copied())
                    .collect::<Option<Vec<_>>>()
                    .map(|sups| (base, sups))
            })
            .collect();
        // The minimal shared supertypes: those no other shared one is a
        // subtype of, by erasure. Precompute each shared candidate's erased
        // supertype set once so filtering is O(K*S + K^2).
        let erased = |db: &'db dyn Db, base: TypeId<'db>| {
            crate::supertypes::erased_class_type(db, view, base, Nullability::NotNull)
        };
        let is_top = |base: TypeId<'db>| {
            let ty = erased(db, base);
            ty.is_bare(db, WellKnownType::JavaLangObject)
                || ty.is_bare(db, WellKnownType::KotlinAny)
        };
        let erased_supers = |base: TypeId<'db>| -> FxHashSet<TypeId<'db>> {
            let ty = erased(db, base);
            let mut set: FxHashSet<TypeId<'db>> = FxHashSet::default();
            set.insert(base);
            for &sup in supertypes::parameterized_supertypes(db, view, ty).iter() {
                if let TypeKind::Applied { base: sup_base, .. } = sup.kind(db) {
                    set.insert(*sup_base);
                }
            }
            if let Some((ser_base, _)) = serializable
                && !set.contains(&ser_base)
                && set.iter().any(|b| super::is_serializable_builtin(db, *b))
            {
                set.insert(ser_base);
            }
            set
        };
        let shared_supers: Vec<FxHashSet<TypeId<'db>>> =
            shared.iter().map(|(h, _)| erased_supers(*h)).collect();
        let has_non_top = shared.iter().any(|(base, _)| !is_top(*base));
        let minimal: Vec<_> = shared
            .iter()
            .enumerate()
            .filter(|(gi, (g, _))| {
                !(has_non_top && is_top(*g))
                    && !shared_supers
                        .iter()
                        .enumerate()
                        .any(|(hi, supers)| hi != *gi && supers.contains(g))
            })
            .map(|(_, entry)| entry.clone())
            .collect();
        let mut parts: Vec<Type<'db>> = minimal
            .into_iter()
            .map(|(base, sups)| self.merge_parameterizations(base, &sups, nullability))
            .collect();
        match parts.len() {
            0 => self.get_or_create_object_type(nullability),
            1 => parts.pop().expect("one part"),
            _ => {
                // A class comes before the interfaces, as javac prints it, and
                // the interfaces follow by name, so the parts' order depends on
                // neither the operands' order nor the order types were
                // interned in.
                let sort_fields = |t: Type<'db>| match t.kind(db) {
                    TypeKind::Applied { base, .. } => {
                        let fqn = base.fqn_ref(db);
                        let interface = !matches!(
                            vlie_def::type_decl_in(db, self.view, *base).kind(db),
                            vlie_def::DeclKind::Class
                                | vlie_def::DeclKind::ValueClass
                                | vlie_def::DeclKind::Enum
                                | vlie_def::DeclKind::Record
                        );
                        (interface, fqn.package.as_str(), fqn.class_path.as_ref())
                    }
                    _ => (true, "", &[][..]),
                };
                parts.sort_by(|a, b| sort_fields(*a).cmp(&sort_fields(*b)));
                Type::new(
                    self.db,
                    TypeKind::Intersection(parts.into_boxed_slice()),
                    nullability,
                )
            }
        }
    }

    /// `java.io.Serializable` as a supertype of the Kotlin builtins whose JVM
    /// classes implement it, `None` where the platform has none.
    fn java_serializable(&self) -> Option<(TypeId<'db>, Type<'db>)> {
        let (db, view) = (self.db, self.view);
        if !crate::kotlin_view::is_kotlin(view) || !view.target_platform(db).uses_jvm() {
            return None;
        }
        let base = vlie_def::resolve_type_id_in_view(db, view, "java.io", "Serializable")?;
        let ty = crate::supertypes::erased_class_type(db, view, base, Nullability::NotNull);
        Some((base, ty))
    }

    /// The class every reference type is a subtype of, `java.lang.Object` or
    /// Kotlin's `kotlin.Any`, with `nullability`.
    pub(super) fn get_or_create_object_type(&self, nullability: Nullability) -> Type<'db> {
        let top = crate::kotlin_view::top_class(self.db, self.view);
        Type::new(self.db, top.kind(self.db).clone(), nullability)
    }
}

// ── Type argument merging (JLS 4.10.4 `lcta`) ──────────────────────────

/// How many `? extends lub(...)` merges may nest before a further one gives
/// `?`. The guard on the set being merged already stops the recursion JLS
/// 4.10.4 leaves infinite (`Comparable<? extends ... Comparable<...>>`); this
/// bounds a class hierarchy whose type arguments grow at each level, where no
/// set repeats: under `A<T> implements I<A<A<T>>>` and `B<T> implements
/// I<B<B<T>>>`, the lub of `A<String>` and `B<String>` merges ever larger
/// pairs, which no guard on the pairs in progress stops, and on which javac
/// 25, which has only that guard, overflows its stack.
const MAX_MERGE_DEPTH: usize = 8;

/// Make `ty` nullable while respecting canonical nullability: an untyped
/// `IntegerLiteral` defaults to `Int`/`UInt` before becoming nullable so no
/// `IntegerLiteral?` type is constructed.
fn make_nullable_canonical<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if ty.nullability(db) == Nullability::Nullable {
        return ty;
    }
    let base = match ty.kind(db) {
        TypeKind::IntegerLiteral(c) => super::integer_literal::default_type(db, view, *c),
        TypeKind::Error | TypeKind::Unit | TypeKind::Primitive(_) => return ty,
        _ => ty,
    };
    Type::new(db, base.kind(db).clone(), Nullability::Nullable)
}

/// Join a non-bottom type with a bottom (`Never` / `kotlin.Nothing`) operand:
/// the other operand wins, and a nullable bottom (`Nothing?` / `null`) makes
/// the result nullable.
fn join_with_bottom<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    other: Type<'db>,
    bottom: Type<'db>,
) -> Type<'db> {
    if bottom.nullability(db) == Nullability::Nullable {
        make_nullable_canonical(db, view, other)
    } else {
        other
    }
}

/// `items` without repeats, each kept where it first appears.
fn distinct<T: PartialEq>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// `arg` with each `? extends Object` in it, at any depth, written as the `?`
/// it is equivalent to (JLS 4.5.1).
fn with_unbounded_wildcards<'db>(db: &'db dyn Db, arg: &TypeArg<'db>) -> TypeArg<'db> {
    fn rewrite_arg<'db>(db: &'db dyn Db, arg: &TypeArg<'db>, depth: usize) -> TypeArg<'db> {
        if depth >= MAX_WILDCARD_REWRITE_DEPTH {
            return arg.clone();
        }
        match arg {
            TypeArg::Covariant(t) if t.is_bare(db, WellKnownType::JavaLangObject) => TypeArg::Star,
            TypeArg::Covariant(t) => TypeArg::Covariant(within(db, *t, depth + 1)),
            TypeArg::Contravariant(t) => TypeArg::Contravariant(within(db, *t, depth + 1)),
            TypeArg::Invariant(t) => TypeArg::Invariant(within(db, *t, depth + 1)),
            TypeArg::Star => TypeArg::Star,
        }
    }
    fn within<'db>(db: &'db dyn Db, t: Type<'db>, depth: usize) -> Type<'db> {
        if depth >= MAX_WILDCARD_REWRITE_DEPTH {
            return t;
        }
        let kind = match t.kind(db) {
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args.iter().map(|a| rewrite_arg(db, a, depth + 1)).collect(),
                outer: outer.map(|o| within(db, o, depth + 1)),
            },
            TypeKind::Array(element) => TypeKind::Array(within(db, *element, depth + 1)),
            _ => return t,
        };
        Type::new(db, kind, t.nullability(db))
    }
    rewrite_arg(db, arg, 0)
}

/// Whether `a` and `b` hold the same types, whatever their order.
fn same_set<'db>(a: &[Type<'db>], b: &[Type<'db>]) -> bool {
    a.len() == b.len() && a.iter().all(|t| b.contains(t))
}

impl<'db> super::SubtypeChecker<'db> {
    /// The one type in `operands` every other one is a subtype of, if any.
    ///
    /// JLS 4.10.4 defines the lub by subtyping, which no unchecked conversion
    /// is part of: a raw `List` is a supertype of `List<String>` and no
    /// subtype of it (JLS 4.10.2), so the check is [`Self::strict`]. Read
    /// leniently, the two would be supertypes of each other, and the first
    /// operand would be the lub.
    fn supertype_of_all(&mut self, operands: &[Type<'db>]) -> Option<Type<'db>> {
        let strict = std::mem::replace(&mut self.strict, true);
        let all_rigid = std::mem::replace(&mut self.all_type_params_rigid, true);
        let distinct_rigid = std::mem::replace(&mut self.distinct_rigid, true);
        let mut best: Option<Type<'db>> = None;
        for (i, &cand) in operands.iter().enumerate() {
            let is_top =
                (0..operands.len()).all(|j| i == j || self.check_subtype(operands[j], cand));
            if !is_top {
                continue;
            }
            let rank = |t: Type<'db>| {
                let null_rank = match t.nullability(self.db) {
                    Nullability::Nullable => 0u8,
                    Nullability::Unknown => 1,
                    Nullability::NotNull => 2,
                };
                (null_rank, t.as_id())
            };
            if best.is_none_or(|prev| rank(cand) < rank(prev)) {
                best = Some(cand);
            }
        }
        self.strict = strict;
        self.all_type_params_rigid = all_rigid;
        self.distinct_rigid = distinct_rigid;
        best
    }

    /// The parameterization of the generic class `base` that `sups`, each a
    /// parameterization of `base`, merge to (JLS 4.10.4's `lci`): each
    /// argument position merged by [`Self::merge_type_arguments`], and each
    /// enclosing type the same way, so `Outer<Integer>.Inner` and
    /// `Outer<Long>.Inner` give `Outer<? extends Number>.Inner`. A raw
    /// parameterization among `sups` makes the result raw, as javac's does,
    /// and an operand naming no enclosing type makes the enclosing type raw.
    pub(super) fn merge_parameterizations(
        &mut self,
        base: TypeId<'db>,
        sups: &[Type<'db>],
        nullability: Nullability,
    ) -> Type<'db> {
        let db = self.db;
        let sups = distinct(sups.iter().copied());
        let shapes: Vec<(&'db [TypeArg<'db>], Option<Type<'db>>)> = sups
            .iter()
            .map(|s| match s.kind(db) {
                TypeKind::Applied { args, outer, .. } => (&args[..], *outer),
                _ => (&[][..], None),
            })
            .collect();
        let arity = shapes.first().map_or(0, |(args, _)| args.len());
        let args: Box<[TypeArg<'db>]> = if shapes
            .iter()
            .any(|(args, _)| args.is_empty() || args.len() != arity)
        {
            Box::new([])
        } else {
            let declared = crate::kotlin_view::is_kotlin(self.view)
                .then(|| vlie_hir::class_type_params(db, self.view, base));
            (0..arity)
                .map(|i| {
                    let at: Vec<TypeArg<'db>> =
                        shapes.iter().map(|(args, _)| args[i].clone()).collect();
                    let variance = declared
                        .as_ref()
                        .and_then(|declared| Some(declared.get(i)?.variance));
                    self.merge_type_arguments(&sups, &at, variance)
                })
                .collect()
        };
        let outers: Option<Vec<Type<'db>>> = shapes.iter().map(|(_, outer)| *outer).collect();
        let outer = outers.and_then(|outers| {
            let outers = distinct(outers);
            let outer_base = match outers.first()?.kind(db) {
                TypeKind::Applied { base, .. } => *base,
                _ => return None,
            };
            if outers.len() == 1 {
                return Some(outers[0]);
            }
            outers
                .iter()
                .all(
                    |o| matches!(o.kind(db), TypeKind::Applied { base, .. } if *base == outer_base),
                )
                .then(|| self.merge_parameterizations(outer_base, &outers, Nullability::NotNull))
        });
        Type::new(db, TypeKind::Applied { base, args, outer }, nullability)
    }

    /// The argument that `args`, one argument position of the
    /// parameterizations `merging`, merge to, as javac's `Types.merge` gives
    /// it: the argument every operand agrees on; else one that contains
    /// every other (JLS 4.5.1); else `? extends` the lub of the arguments'
    /// upper bounds, an intersection included, and `?` where that lub is
    /// `Object`, where an argument has no upper bound but `Object`, or where
    /// the recursion meets the set `merging` it is already merging. An
    /// invariant argument that carries no information, an `Error`, the null
    /// type or an unsolved variable, gives way to the others.
    ///
    /// `variance` is the one a Kotlin class declares for the parameter, which
    /// each argument has without writing it: `List<Int>` and `List<String>`
    /// merge to the `List` of their elements' common supertype.
    fn merge_type_arguments(
        &mut self,
        merging: &[Type<'db>],
        args: &[TypeArg<'db>],
        variance: Option<Variance>,
    ) -> TypeArg<'db> {
        let promoted: Vec<TypeArg<'db>> = args
            .iter()
            .map(|arg| {
                if self.carries_no_information(arg) {
                    arg.clone()
                } else {
                    super::promote_by_declared_variance(variance, arg)
                }
            })
            .collect();
        match (self.merge_projections(merging, &promoted), variance) {
            (TypeArg::Covariant(ty), Some(Variance::Covariant))
            | (TypeArg::Contravariant(ty), Some(Variance::Contravariant)) => TypeArg::Invariant(ty),
            (merged, _) => merged,
        }
    }

    /// Whether `arg` is an invariant argument that says nothing about its
    /// position. Kotlin's `Nothing?` says that the position holds null.
    fn carries_no_information(&self, arg: &TypeArg<'db>) -> bool {
        let TypeArg::Invariant(t) = arg else {
            return false;
        };
        match t.kind(self.db) {
            TypeKind::Error | TypeKind::InferVar { .. } => true,
            TypeKind::Never => {
                t.nullability(self.db) != Nullability::Nullable
                    || !crate::kotlin_view::is_kotlin(self.view)
            }
            _ => false,
        }
    }

    /// [`Self::merge_type_arguments`] of arguments that carry their
    /// variance.
    fn merge_projections(&mut self, merging: &[Type<'db>], args: &[TypeArg<'db>]) -> TypeArg<'db> {
        let db = self.db;
        let mut candidates = distinct(
            args.iter()
                .filter(|a| !self.carries_no_information(a))
                .cloned(),
        );
        if candidates.is_empty() {
            return args.first().cloned().unwrap_or(TypeArg::Star);
        }
        if candidates.len() > 1 && !crate::kotlin_view::is_kotlin(self.view) {
            // Distinct captures participate in least containing type arguments
            // through their wildcard bounds (JLS 4.10.4). A common lower
            // bound such as String in two captures of ? super String survives.
            // `List<?>` and `List<? extends Object>` are one argument.
            candidates = distinct(candidates.into_iter().map(|arg| {
                let arg = match arg {
                    TypeArg::Invariant(t) => match t.kind(db) {
                        TypeKind::Captured {
                            lower: Some(lower), ..
                        } => TypeArg::Contravariant(*lower),
                        TypeKind::Captured { upper, .. } => {
                            TypeArg::Covariant(t.captured_upper(db).unwrap_or(*upper))
                        }
                        _ => TypeArg::Invariant(t),
                    },
                    other => other,
                };
                with_unbounded_wildcards(db, &arg)
            }));
        }
        // The containing argument, the widest nullness first (and deterministic
        // type-ID order on ties) among arguments that contain each other, so
        // `String!` and `String` keep `String!` whatever order they came in.
        candidates.sort_by_key(|a| match a {
            TypeArg::Star => (0u8, 0u8, None),
            TypeArg::Covariant(t) => (
                match t.nullability(db) {
                    Nullability::Nullable => 0,
                    Nullability::Unknown => 1,
                    Nullability::NotNull => 2,
                },
                1,
                Some(t.as_id()),
            ),
            TypeArg::Contravariant(t) => (
                match t.nullability(db) {
                    Nullability::Nullable => 0,
                    Nullability::Unknown => 1,
                    Nullability::NotNull => 2,
                },
                2,
                Some(t.as_id()),
            ),
            TypeArg::Invariant(t) => (
                match t.nullability(db) {
                    Nullability::Nullable => 0,
                    Nullability::Unknown => 1,
                    Nullability::NotNull => 2,
                },
                3,
                Some(t.as_id()),
            ),
        });
        let strict = std::mem::replace(&mut self.strict, true);
        let all_rigid = std::mem::replace(&mut self.all_type_params_rigid, true);
        let distinct_rigid = std::mem::replace(&mut self.distinct_rigid, true);
        let mut containing = None;
        for i in 0..candidates.len() {
            if (0..candidates.len())
                .all(|j| i == j || self.argument_contains(&candidates[i], &candidates[j]))
            {
                containing = Some(candidates[i].clone());
                break;
            }
        }
        self.strict = strict;
        self.all_type_params_rigid = all_rigid;
        self.distinct_rigid = distinct_rigid;
        if let Some(arg) = containing {
            return arg;
        }
        let mut uppers: Vec<Type<'db>> = Vec::with_capacity(candidates.len());
        for a in &candidates {
            match a {
                TypeArg::Invariant(t) | TypeArg::Covariant(t) => uppers.push(*t),
                TypeArg::Star | TypeArg::Contravariant(_) => return TypeArg::Star,
            }
        }
        if self.lub_in_progress.len() >= MAX_MERGE_DEPTH
            || self
                .lub_in_progress
                .iter()
                .any(|set| same_set(set, merging))
        {
            return TypeArg::Star;
        }
        self.lub_in_progress.push(merging.into());
        let lub = self.compute_jls_lub(&uppers);
        self.lub_in_progress.pop();
        if lub.is_bare(db, WellKnownType::JavaLangObject) || matches!(lub.kind(db), TypeKind::Error)
        {
            TypeArg::Star
        } else {
            TypeArg::Covariant(lub)
        }
    }

    /// Whether the type argument `outer` contains `inner` (JLS 4.5.1): `?`
    /// contains every argument, `? extends S` each `T` and `? extends T` with
    /// `T <: S` and, when `S` is `Object`, every argument, `? super S` each
    /// `T` and `? super T` with `S <: T`, and a type only itself. Nullness
    /// decides containment only where no platform type is involved, as in
    /// [`Self::bounded_arg_subtype`].
    fn argument_contains(&mut self, outer: &TypeArg<'db>, inner: &TypeArg<'db>) -> bool {
        match (outer, inner) {
            (TypeArg::Star, _) => true,
            (TypeArg::Covariant(s), TypeArg::Invariant(t) | TypeArg::Covariant(t)) => {
                self.bounded_arg_subtype(*t, *s)
            }
            (TypeArg::Covariant(s), TypeArg::Star | TypeArg::Contravariant(_)) => {
                s.is_bare(self.db, WellKnownType::JavaLangObject)
                    || (s.is_bare(self.db, WellKnownType::KotlinAny)
                        && s.nullability(self.db) == Nullability::Nullable)
            }
            (TypeArg::Contravariant(s), TypeArg::Invariant(t) | TypeArg::Contravariant(t)) => {
                self.bounded_arg_subtype(*s, *t)
            }
            (TypeArg::Invariant(s), TypeArg::Invariant(t)) => self.same_argument_type(*s, *t),
            _ => false,
        }
    }

    /// Whether two invariant arguments name one type: the same type, one
    /// spelled with another nullness at the top, or, where a platform type
    /// is involved, one spelled with other nullness at any depth.
    fn same_argument_type(&self, a: Type<'db>, b: Type<'db>) -> bool {
        let db = self.db;
        if a.kind(db) == b.kind(db) {
            return true;
        }
        (a.contains_platform_nullability(db) || b.contains_platform_nullability(db))
            && a.with_nullability_stripped(db) == b.with_nullability_stripped(db)
    }

    /// The bound `t` stands for among class types: `t` itself unless it is a
    /// capture, whose upper bound is taken, or a type variable, whose
    /// declared bounds are, one type or their intersection, and `Object` for
    /// none or one that can't be read; repeated while the bound is itself a
    /// capture or a type variable.
    fn class_bound_of(&self, t: Type<'db>) -> Type<'db> {
        let db = self.db;
        let mut current = t;
        let mut nullable = current.nullability(db) == Nullability::Nullable;
        for _ in 0..16 {
            nullable |= current.nullability(db) == Nullability::Nullable;
            current = match current.kind(db) {
                TypeKind::Captured { .. } => current.capture_upper_bound(db),
                TypeKind::TypeParam { owner, index } => {
                    let mut bounds = crate::declared_bounds::declared_bounds_as_written(
                        db, self.view, *owner, *index,
                    )
                    .unwrap_or_default();
                    match bounds.len() {
                        0 => {
                            let nullability =
                                if nullable || crate::kotlin_view::is_kotlin(self.view) {
                                    Nullability::Nullable
                                } else {
                                    current.nullability(db)
                                };
                            return self.get_or_create_object_type(nullability);
                        }
                        1 => bounds.pop().expect("one bound"),
                        _ => {
                            let nullability = if nullable {
                                Nullability::Nullable
                            } else {
                                current.nullability(db)
                            };
                            Type::new(
                                db,
                                TypeKind::Intersection(bounds.into_boxed_slice()),
                                nullability,
                            )
                        }
                    }
                }
                _ => {
                    return if nullable && current.nullability(db) != Nullability::Nullable {
                        Type::new(db, current.kind(db).clone(), Nullability::Nullable)
                    } else {
                        current
                    };
                }
            };
        }
        if nullable && current.nullability(db) != Nullability::Nullable {
            Type::new(db, current.kind(db).clone(), Nullability::Nullable)
        } else {
            current
        }
    }

    /// The type variables among `t`'s supertypes, `t` first and each the
    /// upper bound of the one before: a capture, then the type variable its
    /// bound names, then that variable's leftmost bound while it is one too.
    /// Each is taken without nullness, so two mentions of one variable
    /// compare equal. Empty for a type that is no type variable.
    fn type_variable_chain(&self, t: Type<'db>) -> Vec<Type<'db>> {
        let mut out = Vec::new();
        let mut current = Some(t);
        while let Some(t) = current.take()
            && out.len() < 16
        {
            match t.kind(self.db) {
                TypeKind::Captured { .. } => {
                    out.push(Type::new(
                        self.db,
                        t.kind(self.db).clone(),
                        Nullability::NotNull,
                    ));
                    current = t.captured_upper(self.db);
                }
                TypeKind::TypeParam { owner, index } => {
                    out.push(Type::new(
                        self.db,
                        t.kind(self.db).clone(),
                        Nullability::NotNull,
                    ));
                    current = crate::declared_bounds::leftmost_declared_bound(
                        self.db, self.view, *owner, *index,
                    )
                    .filter(|bound| matches!(bound.kind(self.db), TypeKind::TypeParam { .. }));
                }
                _ => {}
            }
        }
        out
    }
}
