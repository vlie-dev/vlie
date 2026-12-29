// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::plumbing::AsId;
use vlie_def::Variance;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use super::primitives::common_primitive_widening;
use crate::supertypes;

impl<'db> super::SubtypeChecker<'db> {
    // ── Common supertype (LUB) ────────────────────────────────────────

    pub(super) fn compute_common_supertype(&mut self, a: Type<'db>, b: Type<'db>) -> Type<'db> {
        // Same type → identity
        if a == b {
            return a;
        }

        let a_kind = a.kind(self.db);
        let b_kind = b.kind(self.db);

        // Error is transparent: other type wins
        if matches!(a_kind, TypeKind::Error) {
            return b;
        }
        if matches!(b_kind, TypeKind::Error) {
            return a;
        }

        // Never + anything = anything
        if matches!(a_kind, TypeKind::Never) {
            return b;
        }
        if matches!(b_kind, TypeKind::Never) {
            return a;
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

        // If one is a subtype of the other, return the supertype
        if self.check_subtype(a, b) {
            return b;
        }
        if self.check_subtype(b, a) {
            return a;
        }

        // Primitive widening: find common wider type
        if let (TypeKind::Primitive(ap), TypeKind::Primitive(bp)) = (&a_kind, &b_kind)
            && let Some(common) = common_primitive_widening(*ap, *bp)
        {
            return Type::new_primitive(self.db, common);
        }

        // Nullability union: if either is nullable, result is nullable
        let result_nullability = if a.nullability(self.db) == Nullability::Nullable
            || b.nullability(self.db) == Nullability::Nullable
        {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        };

        // Both applied types: try to find common ancestor
        if let (
            TypeKind::Applied {
                base: a_base,
                args: a_args,
                outer: a_outer,
            },
            TypeKind::Applied {
                base: b_base,
                args: b_args,
                outer: b_outer,
            },
        ) = (&a_kind, &b_kind)
        {
            if a_base == b_base {
                return self.merge_parameterizations(*a_base, &[a, b], result_nullability);
            }

            // Walk B's supertype chain looking for a_base
            let b_ty = Type::new(
                self.db,
                TypeKind::Applied {
                    base: *b_base,
                    args: b_args.clone(),
                    outer: *b_outer,
                },
                Nullability::NotNull,
            );
            let b_chain = supertypes::parameterized_supertypes(self.db, self.view, b_ty);
            for ancestor in b_chain.iter() {
                if let TypeKind::Applied { base, .. } = ancestor.kind(self.db)
                    && *base == *a_base
                {
                    // Found: common ancestor at B's side
                    return Type::new(
                        self.db,
                        TypeKind::Applied {
                            base: *a_base,
                            args: a_args.clone(),
                            outer: *a_outer,
                        },
                        result_nullability,
                    );
                }
            }

            // Walk A's supertype chain looking for b_base
            let a_ty = Type::new(
                self.db,
                TypeKind::Applied {
                    base: *a_base,
                    args: a_args.clone(),
                    outer: *a_outer,
                },
                Nullability::NotNull,
            );
            let a_chain = supertypes::parameterized_supertypes(self.db, self.view, a_ty);
            for ancestor in a_chain.iter() {
                if let TypeKind::Applied { base, .. } = ancestor.kind(self.db)
                    && *base == *b_base
                {
                    return Type::new(
                        self.db,
                        TypeKind::Applied {
                            base: *b_base,
                            args: b_args.clone(),
                            outer: *b_outer,
                        },
                        result_nullability,
                    );
                }
            }

            // Find LCA by walking both chains
            let a_supertypes =
                find_supertypes_in_chain(self.db, self.view, *a_base, a_args, &mut |ty| {
                    matches!(ty.kind(self.db), TypeKind::Applied { .. })
                });
            let b_supertypes =
                find_supertypes_in_chain(self.db, self.view, *b_base, b_args, &mut |ty| {
                    matches!(ty.kind(self.db), TypeKind::Applied { .. })
                });
            for a_sup in a_supertypes.iter() {
                if let TypeKind::Applied {
                    base: a_sup_base,
                    args: a_sup_args,
                    outer: a_sup_outer,
                } = a_sup.kind(self.db)
                    // `Object` is every reference type's trivial universal
                    // ancestor, so it appears in *every* chain — often via a
                    // short path near the front (e.g. a class's own direct
                    // `extends` hop) well before a much more specific shared
                    // interface ancestor reachable only via a longer walk
                    // (`Queue`'s own `AbstractQueue` superclass reaches
                    // `Object` in 2 hops, while the real common ancestor with
                    // `List`, `LinearSeq`/`Seq`/`Traversable`/`Iterable`, sits
                    // deeper in `Queue`'s interface walk). Taking the first
                    // iteration-order match let `Object` win over any real
                    // common ancestor whenever it happened to appear earlier
                    // in `a_supertypes` — skip it here; the already-existing
                    // fallback at the end of this function still returns
                    // `Object` when truly nothing more specific matches.
                    && !a_sup.is_bare(self.db, WellKnownType::JavaLangObject)
                    && !a_sup.is_bare(self.db, WellKnownType::KotlinAny)
                    && b_supertypes.iter().any(|b_sup| {
                        if let TypeKind::Applied {
                            base: b_sup_base, ..
                        } = b_sup.kind(self.db)
                        {
                            b_sup_base == a_sup_base
                        } else {
                            false
                        }
                    })
                {
                    // Keep the shared ancestor's own real type arguments —
                    // already correctly substituted along `a_sup`'s walk —
                    // instead of discarding them: an empty-args LCA result
                    // (`Iterable` instead of `Iterable<T>`) lost every
                    // generic argument the two operands actually agreed on.
                    return Type::new(
                        self.db,
                        TypeKind::Applied {
                            base: *a_sup_base,
                            args: a_sup_args.clone(),
                            outer: *a_sup_outer,
                        },
                        result_nullability,
                    );
                }
            }
        }

        // Reference arrays share the array of their component lub (JLS 4.10.3).
        if let (TypeKind::Array(a_elem), TypeKind::Array(b_elem)) = (&a_kind, &b_kind)
            && !matches!(a_elem.kind(self.db), TypeKind::Primitive(_))
            && !matches!(b_elem.kind(self.db), TypeKind::Primitive(_))
        {
            let common_elem = self.compute_jls_lub(&[*a_elem, *b_elem]);
            return Type::new(self.db, TypeKind::Array(common_elem), result_nullability);
        }

        // Neither is a subtype of the other and no ancestor is common to both.
        self.get_or_create_object_type(result_nullability)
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
    /// [`Self::compute_common_supertype`].
    pub(super) fn compute_jls_lub(&mut self, types: &[Type<'db>]) -> Type<'db> {
        let db = self.db;
        // An `Error`, the null type or an unsolved variable says nothing
        // about the lub, as in `compute_common_supertype`.
        let transparent = |t: &Type<'db>| {
            matches!(
                t.kind(db),
                TypeKind::Error | TypeKind::Never | TypeKind::InferVar { .. }
            )
        };
        let mut operands = distinct(types.iter().copied().filter(|t| !transparent(t)));
        self.settle_integer_literals(&mut operands);
        if operands.is_empty() {
            return types
                .first()
                .copied()
                .unwrap_or_else(|| Type::new_error(db));
        }
        // A lub inside a merge, or inside a subtype check whose visited pairs
        // cut its own checks short, depends on that state, so only one made
        // from neither is memoized.
        let memo_key = (self.lub_in_progress.is_empty() && self.visited.is_empty()).then(|| {
            let mut key = operands.clone();
            key.sort_by_key(|t| t.as_id());
            key.into_boxed_slice()
        });
        if let Some(lub) = memo_key.as_ref().and_then(|key| self.lub_memo.get(key)) {
            return *lub;
        }
        let lub = self.lub_of_operands(operands);
        if let Some(key) = memo_key {
            self.lub_memo.insert(key, lub);
        }
        lub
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
            return *shared;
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
            return Type::new(db, TypeKind::Array(element), Nullability::Unknown);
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
                .fold(*first, |acc, t| self.compute_common_supertype(acc, *t));
        }
        let nullability = if operands
            .iter()
            .any(|t| t.nullability(db) == Nullability::Nullable)
        {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        };
        // Each operand's supertypes, itself included, keyed by erasure: a
        // breadth-first walk, each step's supertypes parameterized by the
        // step before. An intersection's supertypes are its components'
        // (JLS 4.10.2). Each entry keeps the supertype itself, so its
        // arguments and its enclosing type both reach the merge.
        let view = self.view;
        let serializable = self.java_serializable();
        // Every supertype of a raw type is erased (JLS 4.8): a raw `Sub` of
        // `class Sub<X> extends Base<String>` reaches raw `Base`, also
        // through a class between them that has no type parameter.
        let java = !crate::kotlin_view::is_kotlin(view);
        let closure = |db: &'db dyn Db, t: Type<'db>| {
            let mut out: Vec<(TypeId<'db>, Type<'db>)> = Vec::new();
            let mut queue: Vec<Type<'db>> = match t.kind(db) {
                TypeKind::Intersection(parts) => parts
                    .iter()
                    .map(|p| Type::new(db, p.kind(db).clone(), Nullability::NotNull))
                    .collect(),
                kind => vec![Type::new(db, kind.clone(), Nullability::NotNull)],
            };
            let mut i = 0;
            while i < queue.len() {
                let s = queue[i];
                i += 1;
                if let TypeKind::Applied { base, .. } = s.kind(db)
                    && !out.iter().any(|(b, _)| b == base)
                {
                    out.push((*base, s));
                    let raw = java && supertypes::is_raw_class_type(db, view, s);
                    queue.extend(
                        supertypes::parameterized_supertypes(db, view, s)
                            .iter()
                            .map(|sup| match sup.kind(db) {
                                TypeKind::Applied { base, .. } if raw => {
                                    supertypes::erased_class_type(
                                        db,
                                        view,
                                        *base,
                                        Nullability::NotNull,
                                    )
                                }
                                _ => *sup,
                            }),
                    );
                }
            }
            // A Kotlin builtin's declaration doesn't name the Java
            // interface its JVM class implements.
            if let Some(serializable) = serializable
                && out
                    .iter()
                    .any(|(base, _)| super::is_serializable_builtin(db, *base))
            {
                out.push(serializable);
            }
            out
        };
        let closures: Vec<Vec<(TypeId<'db>, Type<'db>)>> =
            operands.iter().map(|t| closure(db, *t)).collect();
        // A supertype every operand shares, with each operand's
        // parameterization of it.
        let shared: Vec<(TypeId<'db>, Vec<Type<'db>>)> = closures[0]
            .iter()
            .filter_map(|(base, _)| {
                closures
                    .iter()
                    .map(|c| c.iter().find(|(b, _)| b == base).map(|(_, sup)| *sup))
                    .collect::<Option<Vec<_>>>()
                    .map(|sups| (*base, sups))
            })
            .collect();
        // The minimal shared supertypes: those no other shared one is a
        // subtype of, by erasure.
        let erased = |db: &'db dyn Db, base: TypeId<'db>| {
            crate::supertypes::erased_class_type(db, view, base, Nullability::NotNull)
        };
        let minimal: Vec<_> = shared
            .iter()
            .filter(|(g, _)| {
                !shared.iter().any(|(h, _)| {
                    h != g
                        && closure(db, erased(db, *h))
                            .iter()
                            .any(|(base, _)| base == g)
                })
            })
            .cloned()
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
                parts.sort_by_key(|t| match t.kind(db) {
                    TypeKind::Applied { base, .. } => {
                        let fqn = base.fqn(db);
                        let interface = !matches!(
                            vlie_def::type_decl_in(db, self.view, *base).kind(db),
                            vlie_def::DeclKind::Class
                                | vlie_def::DeclKind::ValueClass
                                | vlie_def::DeclKind::Enum
                                | vlie_def::DeclKind::Record
                        );
                        (interface, fqn.package.clone(), fqn.class_path)
                    }
                    _ => (true, Default::default(), Default::default()),
                });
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
    fn within<'db>(db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        let kind = match t.kind(db) {
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| with_unbounded_wildcards(db, a))
                    .collect(),
                outer: outer.map(|o| within(db, o)),
            },
            TypeKind::Array(element) => TypeKind::Array(within(db, *element)),
            _ => return t,
        };
        Type::new(db, kind, t.nullability(db))
    }
    match arg {
        TypeArg::Covariant(t) if t.is_bare(db, WellKnownType::JavaLangObject) => TypeArg::Star,
        TypeArg::Covariant(t) => TypeArg::Covariant(within(db, *t)),
        TypeArg::Contravariant(t) => TypeArg::Contravariant(within(db, *t)),
        TypeArg::Invariant(t) => TypeArg::Invariant(within(db, *t)),
        TypeArg::Star => TypeArg::Star,
    }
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
        let top = (0..operands.len())
            .find(|&i| {
                (0..operands.len()).all(|j| i == j || self.check_subtype(operands[j], operands[i]))
            })
            .map(|i| operands[i]);
        self.strict = strict;
        top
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
    /// position.
    fn carries_no_information(&self, arg: &TypeArg<'db>) -> bool {
        matches!(arg, TypeArg::Invariant(t) if matches!(
            t.kind(self.db),
            TypeKind::Error | TypeKind::Never | TypeKind::InferVar { .. }
        ))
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
            return args[0].clone();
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
                        TypeKind::Captured { upper, .. } => TypeArg::Covariant(*upper),
                        _ => TypeArg::Invariant(t),
                    },
                    other => other,
                };
                with_unbounded_wildcards(db, &arg)
            }));
        }
        // The containing argument, the widest nullness first among arguments
        // that contain each other, so `String!` and `String` keep `String!`
        // whatever order they came in.
        candidates.sort_by_key(|a| match a {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                match t.nullability(db) {
                    Nullability::Nullable => 0,
                    Nullability::Unknown => 1,
                    Nullability::NotNull => 2,
                }
            }
            TypeArg::Star => 0,
        });
        for i in 0..candidates.len() {
            if (0..candidates.len())
                .all(|j| i == j || self.argument_contains(&candidates[i], &candidates[j]))
            {
                return candidates[i].clone();
            }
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
        for _ in 0..16 {
            current = match current.kind(db) {
                TypeKind::Captured { .. } => current.capture_upper_bound(db),
                TypeKind::TypeParam { owner, index } => {
                    let mut bounds = crate::declared_bounds::declared_bounds_as_written(
                        db, self.view, *owner, *index,
                    )
                    .unwrap_or_default();
                    match bounds.len() {
                        0 => {
                            let nullability = if crate::kotlin_view::is_kotlin(self.view) {
                                Nullability::Nullable
                            } else {
                                current.nullability(db)
                            };
                            return self.get_or_create_object_type(nullability);
                        }
                        1 => bounds.pop().expect("one bound"),
                        _ => Type::new(
                            db,
                            TypeKind::Intersection(bounds.into_boxed_slice()),
                            current.nullability(db),
                        ),
                    }
                }
                _ => return current,
            };
        }
        current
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
                TypeKind::Captured { upper, .. } => {
                    out.push(Type::new(
                        self.db,
                        t.kind(self.db).clone(),
                        Nullability::NotNull,
                    ));
                    current = Some(*upper);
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

// ── Supertypes chain walk helper ───────────────────────────────────────

pub(super) fn find_supertypes_in_chain<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    filter: &mut dyn FnMut(Type<'db>) -> bool,
) -> Vec<Type<'db>> {
    let mut result = Vec::new();
    let a_ty = Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let chain = supertypes::parameterized_supertypes(db, view, a_ty);
    for ty in chain.iter() {
        if filter(*ty) {
            result.push(*ty);
        }
    }
    result
}
