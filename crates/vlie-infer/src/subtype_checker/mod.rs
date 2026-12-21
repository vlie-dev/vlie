// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtyping, assignability, and common-supertype (LUB) checker.
//!
//! Implements the 13 subtyping rules from the subtype checker specification
//! (`project/specs/SPC-0510-subtype-checker-and-assignability.md`), plus
//! JLS §5 assignability conversions and Kotlin-specific coercions.
//!
//! # Usage
//!
//! ```ignore
//! let mut checker = SubtypeChecker::new(db);
//! assert!(checker.is_subtype(string_type, object_type));
//! assert!(checker.is_assignable(int_literal, byte_type));
//! let lub = checker.common_supertype(string_type, int_type); // → Object
//! ```

pub mod lub;
pub(crate) mod primitives;
#[cfg(test)]
mod tests;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_def::Variance;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Promote a use-site type argument by its type parameter's declaration-site
/// variance. A `class Producer<out T>` makes every bare (invariant-written)
/// argument behave covariantly, and `class Consumer<in T>` contravariantly, so a
/// bare argument in such a position is lifted to the matching projection before
/// the pairwise variance check. Arguments that already carry a use-site
/// projection, star projections, and invariant declarations are returned
/// unchanged.
fn promote_by_declared_variance<'db>(
    declared: Option<Variance>,
    arg: &TypeArg<'db>,
) -> TypeArg<'db> {
    match (declared, arg) {
        (Some(Variance::Covariant), TypeArg::Invariant(t)) => TypeArg::Covariant(*t),
        (Some(Variance::Contravariant), TypeArg::Invariant(t)) => TypeArg::Contravariant(*t),
        _ => arg.clone(),
    }
}

use self::primitives::{
    boxed_type, can_widen_primitive, is_boxed_class, is_kotlin_builtin_primitive_class,
};
use crate::supertypes;

/// Subtype, assignability, and LUB checker.
///
/// All three operations are defined on the same `(sub, sup)` relation and
/// share cycle-detection state, so a single `SubtypeChecker` handles them
/// together.
pub struct SubtypeChecker<'db> {
    db: &'db dyn Db,
    /// The view every read of a library class's shape takes: the
    /// compilation the checked code belongs to (ADR-0620).
    view: vlie_def::ClassViewKey<'db>,
    /// Visited `(sub, sup)` pairs for cycle detection in recursive checks.
    visited: FxHashSet<(Type<'db>, Type<'db>)>,
    /// The owners of the type variables that are rigid where the check is
    /// made: those of the method and classes enclosing it, shared with the
    /// body's inference, which makes one checker per argument it checks.
    rigid: std::sync::Arc<FxHashSet<vlie_salsa::TypeId<'db>>>,
    /// The sets of parameterizations whose type arguments a lub is merging,
    /// innermost last: a merge that meets a set already on it gives `?`,
    /// which bounds the infinite types JLS 4.10.4 describes
    /// (`Comparable<? extends Comparable<...>>`) as javac bounds them.
    lub_in_progress: Vec<Box<[Type<'db>]>>,
    /// Each lub this checker computed outside a merge, keyed by its operand
    /// set sorted by identity with repeats and transparent operands removed,
    /// so the same set in any order is one entry. A lub inside a merge
    /// depends on the sets on [`Self::lub_in_progress`], so it is neither
    /// read from nor written to the memo.
    lub_memo: FxHashMap<Box<[Type<'db>]>, Type<'db>>,
    /// Whether the check asks if a cast or a `==` can relate the two types
    /// rather than if one is a subtype of the other: a `?` then may stand for
    /// any type, because a type argument written `?` is provably distinct
    /// from no other (JLS 4.5, 5.5).
    for_cast: bool,
    /// Whether two different rigid type variables are two types in an
    /// invariant argument position (see [`Self::with_distinct_rigid`]).
    distinct_rigid: bool,
    /// Whether the check takes subtyping alone, with no unchecked conversion
    /// and with exact containment (see [`Self::strict`]).
    strict: bool,
}

impl<'db> SubtypeChecker<'db> {
    /// A checker for code of the compilation `view` names, which reads each
    /// library class from that compilation's copy (ADR-0620).
    pub fn new(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Self {
        Self {
            db,
            view,
            visited: FxHashSet::default(),
            rigid: std::sync::Arc::default(),
            lub_in_progress: Vec::new(),
            lub_memo: FxHashMap::default(),
            for_cast: false,
            distinct_rigid: false,
            strict: false,
        }
    }

    /// A checker for a cast or a reference `==`, which a pair of types
    /// admits when one is a subtype of the other with each `?` free to be
    /// any type: a `Cont<?>` casts to a `Ser<Object>` for `Cont<T> extends
    /// Ser<T>`, unchecked, though it is no subtype of it.
    pub fn for_cast(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Self {
        Self {
            for_cast: true,
            ..Self::new(db, view)
        }
    }

    /// A checker for code where the type variables of `rigid`'s owners are
    /// in scope, so each stands for one unknown type and a reference type is
    /// a subtype of one only when JLS 4.10.2 says so: it is that variable, a
    /// type whose bounds reach it, or an intersection with such a part. A
    /// candidate method's own type variables, not yet inferred, are never
    /// rigid, which is why overload applicability uses [`Self::new`].
    pub fn with_rigid(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        rigid: impl Into<std::sync::Arc<FxHashSet<vlie_salsa::TypeId<'db>>>>,
    ) -> Self {
        Self {
            db,
            view,
            visited: FxHashSet::default(),
            rigid: rigid.into(),
            lub_in_progress: Vec::new(),
            lub_memo: FxHashMap::default(),
            for_cast: false,
            distinct_rigid: false,
            strict: false,
        }
    }

    /// [`Self::with_rigid`] for types in which each type variable has one
    /// representation, so two rigid variables of different owners or
    /// indices are two types: `List<T>` is then no `List<U>` (JLS 4.10.2).
    /// A method body's types don't qualify yet: a local class's supertype
    /// clause reads an enclosing method's type variable as the enclosing
    /// class's one of that name.
    pub fn with_distinct_rigid(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        rigid: impl Into<std::sync::Arc<FxHashSet<vlie_salsa::TypeId<'db>>>>,
    ) -> Self {
        Self {
            distinct_rigid: true,
            ..Self::with_rigid(db, view, rigid)
        }
    }

    /// The view this checker reads library classes through.
    pub fn view(&self) -> vlie_def::ClassViewKey<'db> {
        self.view
    }

    /// This checker taking subtyping alone (JLS 4.10), as the applicability
    /// checks' leniency doesn't. There is no unchecked conversion (JLS
    /// 5.1.9) letting a raw type stand for a parameterization of it: a raw
    /// `ArrayList` is then no `List<String>`, while a `List<String>` stays a
    /// raw `List`. Type arguments are compared by containment (JLS 4.5.1),
    /// a wildcard of the subtype captured first (JLS 5.1.10): an
    /// `ArrayList<? extends Number>` is no `List<Number>`, and an
    /// `ArrayList<?>` no `List<Object>`.
    pub fn strict(self) -> Self {
        Self {
            strict: true,
            ..self
        }
    }

    // ── Public API ────────────────────────────────────────────────────

    /// Returns `true` if `sub` is a subtype of `sup`.
    ///
    /// Checks the 13 rules in order, returning on the first match.
    pub fn is_subtype(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        crate::counters::SUBTYPE_CHECKS.incr();
        vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::Subtype, || {
            self.check_subtype(sub, sup)
        })
    }

    /// Returns `true` if `sub` is a subtype of `sup`, or `sub` and `sup` are
    /// distinct primitive types related by a JLS §5.1.2 widening primitive
    /// conversion (`int` → `long`, etc.).
    ///
    /// Used by overload most-specific selection (JLS §15.12.2.5): reference
    /// subtyping alone never relates two distinct primitive types (`int` is
    /// not a *subtype* of `long`), so comparing primitive-only overloads
    /// with plain [`Self::is_subtype`] leaves neither candidate more
    /// specific than the other — the actual, narrower-widening relation
    /// JLS's specificity rule needs.
    pub fn is_subtype_or_primitive_widening(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        if self.is_subtype(sub, sup) {
            return true;
        }
        if let (TypeKind::Primitive(s), TypeKind::Primitive(t)) =
            (sub.kind(self.db), sup.kind(self.db))
        {
            return can_widen_primitive(*s, *t);
        }
        false
    }

    /// Returns `true` if a value of type `source` can be assigned to a
    /// location of type `target`. This is a superset of subtyping that also
    /// includes widening, boxing, SAM conversion, platform coercion, and
    /// literal narrowing.
    pub fn is_assignable(&mut self, source: Type<'db>, target: Type<'db>) -> bool {
        self.check_assignable(source, target)
    }

    /// Returns the most specific common supertype (LUB) of `a` and `b`.
    ///
    /// - Unrelated reference types → `Object`
    /// - Either nullable → nullable result
    /// - Error is transparent (other type wins); both Error → Error
    pub fn common_supertype(&mut self, a: Type<'db>, b: Type<'db>) -> Type<'db> {
        self.compute_common_supertype(a, b)
    }

    /// The least upper bound of a set of Java types, as JLS 4.10.4 defines
    /// it: an intersection of the minimal shared supertypes where there are
    /// several, each with the type arguments javac's merge gives it. The
    /// order of `types` never changes the result.
    pub fn jls_lub(&mut self, types: &[Type<'db>]) -> Type<'db> {
        self.compute_jls_lub(types)
    }

    // ── Subtyping: 13 rules ───────────────────────────────────────────

    fn check_subtype(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        // Rule 1: Identity — O(1) via interned ID comparison
        if sub == sup {
            return true;
        }

        // Cycle detection
        if !self.visited.insert((sub, sup)) {
            return false; // conservative: reject on cycle
        }

        let result = self.check_subtype_impl(sub, sup);

        // Clean up visited set on backtrack
        self.visited.remove(&(sub, sup));
        result
    }

    fn check_subtype_impl(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        let sub_kind = sub.kind(self.db);
        let sup_kind = sup.kind(self.db);
        let sub_null = sub.nullability(self.db);
        let sup_null = sup.nullability(self.db);

        // Rule 2: Error absorption — Error <: T and T <: Error. `Postponed`
        // (an unsolved builder-inference variable — nothing constructs one
        // yet) follows the same absorbing rule as `Error`: its concrete
        // type isn't known, so asserting it either is or isn't a subtype of
        // some concrete `T` would be a false claim that could cascade into
        // unrelated diagnostics once builder inference starts constructing
        // it.
        if matches!(sub_kind, TypeKind::Error | TypeKind::InferVar { .. })
            || matches!(sup_kind, TypeKind::Error | TypeKind::InferVar { .. })
        {
            return true;
        }

        // Rule 3: Never (bottom) — `Never <: T` for all T, *subject to
        // nullability*. Bottom-ness does not exempt a type from the
        // nullability check, and this is the one kind where that holds
        // regardless of how a Java type spells its nullability: `Never +
        // Nullable` is the type of the `null` literal (JLS §4.1), which
        // converts to every reference type but to no primitive, and Kotlin's
        // `Nothing?` is not a `String`. Answering `true` unconditionally made
        // `null` applicable to a primitive parameter, so JUnit's
        // `assertEquals(int, Integer)` counted as applicable to
        // `assertEquals(null, anInteger)` and tied with the correct
        // `assertEquals(Integer, Integer)` — an unambiguous call reported as
        // J11006.
        if matches!(sub_kind, TypeKind::Never) {
            // Java's null type, `Never` with the platform nullability, is a
            // subtype of every reference type and of no primitive (JLS
            // 4.10.2), whatever nullness the reference type spells.
            if sub_null == Nullability::Unknown {
                return !matches!(sup_kind, TypeKind::Primitive(_) | TypeKind::Unit);
            }
            return sub_null.is_assignable_to(sup_null);
        }

        // Rule 4: Top — T <: Object for all non-primitive reference types.
        // Deliberately not nullability-sensitive (that is Rule 5, below): a
        // `String?` is still an `Object` for the reference/primitive split.
        if sup.is_bare(self.db, WellKnownType::JavaLangObject) {
            // All reference types (Applied, Array, Function, TypeParam, Intersection,
            // Flexible, Alias, Never) are subtypes of Object. Primitives, Error, and
            // Unit are not (Unit is more like void/Object in Kotlin).
            match &sub_kind {
                TypeKind::Error => return true, // already handled above
                TypeKind::Primitive(_) | TypeKind::Unit => {}
                _ => return true,
            }
        }

        // Rule 4b: Kotlin top — every Kotlin type is an `Any`: a class with no
        // declared supertype, a primitive (Kotlin's `Int` is a class), and
        // `Unit` alike. A source class's supertype chain need not reach the
        // `kotlin.Any` builtin at all, so without this `val x: Any = Foo()`
        // reported a type mismatch. Unlike Rule 4, nullability counts:
        // `String?` is an `Any?`, not an `Any`.
        if sup.is_bare(self.db, WellKnownType::KotlinAny) {
            return sub_null.is_assignable_to(sup_null);
        }

        // Rule 5: Nullability — check nullability compatibility
        if !sub_null.is_assignable_to(sup_null) {
            return false;
        }

        // Rule 5b: Unit representation bridge — `TypeKind::Unit` (the built-in
        // kind used for inferred block/lambda-return values) and
        // `Applied{kotlin.Unit}` (produced when a `TypeRef` named `Unit` is
        // resolved, e.g. a declared `() -> Unit` function-type return) denote the
        // same type but have no interned identity in common. Without this bridge
        // every declared-vs-inferred `Unit` comparison spuriously fails — e.g.
        // matching a `{ }` lambda argument's inferred `() -> Unit` against a
        // `b: () -> Unit` parameter's declared type.
        if (matches!(sub_kind, TypeKind::Unit) && sup.is_bare(self.db, WellKnownType::KotlinUnit))
            || (sub.is_bare(self.db, WellKnownType::KotlinUnit)
                && matches!(sup_kind, TypeKind::Unit))
        {
            return true;
        }

        // Remaining rules dispatch on kind
        match (&sub_kind, &sup_kind) {
            // Rule 6 + 7: Nominal + variance — Applied(A, args) <: Applied(B, args)
            (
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
            ) => {
                // Two parameterizations of one inner class are related only
                // when their enclosing types are: `Outer<String>.Inner` is no
                // `Outer<Object>.Inner`. A side naming no enclosing type is
                // raw there, which unchecked conversion accepts.
                // An enclosing type qualifies the class and is no value, so
                // it has no nullness of its own: `Builder<T>.Processed` read
                // from a signature and from a method reference's result is
                // one type whichever nullness each spelled `Builder<T>` with.
                let db = self.db;
                let at = |outer: Type<'db>, like: Type<'db>| {
                    Type::new(db, outer.kind(db).clone(), like.nullability(db))
                };
                let outers_compatible = match (a_outer, b_outer) {
                    (Some(a), Some(b)) if a_base == b_base => self.check_subtype(at(*a, *b), *b),
                    // A subclass reaches `b_base` through its supertypes, which
                    // carry the enclosing type the subclass's own gives them.
                    (_, Some(b)) => supertypes::parameterized_supertypes(self.db, self.view, sub)
                        .iter()
                        .find_map(|s| match s.kind(self.db) {
                            TypeKind::Applied { base, outer, .. } if base == b_base => *outer,
                            _ => None,
                        })
                        .is_none_or(|a| self.check_subtype(at(a, *b), *b)),
                    _ => true,
                };
                outers_compatible
                    && self.check_nominal_subtype(*a_base, a_args, *a_outer, *b_base, b_args)
            }

            // Rule 8: Array covariance — Array(A) <: Array(B) if A <: B
            (TypeKind::Array(a_elem), TypeKind::Array(b_elem)) => {
                self.check_subtype(*a_elem, *b_elem)
            }
            // Every array type is a `Cloneable` and a `java.io.Serializable`
            // (JLS 4.10.3).
            (TypeKind::Array(_), TypeKind::Applied { base, args, .. }) if args.is_empty() => {
                let fqn = base.fqn(self.db);
                matches!(
                    (fqn.package.as_str(), fqn.class_path.as_ref()),
                    ("java.lang", [name]) if name.as_str() == "Cloneable"
                ) || matches!(
                    (fqn.package.as_str(), fqn.class_path.as_ref()),
                    ("java.io", [name]) if name.as_str() == "Serializable"
                )
            }

            // Rule 8b: captured type variables (JLS 4.10.2). A captured
            // variable reaches a supertype only through its upper bound, and
            // is reached only from its lower bound's subtypes: never vacuously,
            // the way an unbound declared type variable is, because a capture
            // stands for one unknown type. Null reached it through Rule 3.
            // A capture below another capture's lower bound lies below that
            // capture too, whichever its own upper bound reaches.
            (TypeKind::Captured { upper, .. }, _) => {
                let upper = sub.captured_upper(self.db).unwrap_or(*upper);
                self.check_subtype(upper, sup)
                    || matches!(sup_kind, TypeKind::Captured { lower: Some(lower), .. }
                        if self.check_subtype(sub, *lower))
            }
            (_, TypeKind::Captured { lower, .. }) => {
                lower.is_some_and(|lower| self.check_subtype(sub, lower))
            }

            // Rule 9 + mirror, both type params: `check_type_param_against`
            // alone only ever proves `sub <: sup` through `sub`'s *own*
            // declared bounds — an unbounded source type parameter (no
            // `extends` clause at all, so no bound to walk) always fails it,
            // even against an equally unbounded `sup`. That is wrong here:
            // an unconstrained `K` is exactly as good an argument for an
            // unconstrained `K2` parameter as any other unrelated type would
            // be (the mirror rule below already accepts "almost anything"
            // for an unbound target) — vavr's `HashMap.of(K k1, V v1, K k2,
            // V v2)` calling its own sibling `of(K k1, V v1)` with its own
            // K/V is exactly this shape. Try the mirror direction (does
            // `sub` satisfy every one of `sup`'s own bounds?) whenever the
            // straightforward direction fails, instead of only ever
            // reaching it when `sub` isn't a type parameter at all.
            // A type variable reaches an intersection only by reaching every
            // component (JLS 4.10.2), each through its own bounds: no single
            // bound of `F extends A & B` is an `A & B`.
            (TypeKind::TypeParam { .. }, TypeKind::Intersection(parts)) => {
                let parts = parts.clone();
                parts.iter().all(|part| self.check_subtype(sub, *part))
            }
            (TypeKind::TypeParam { .. }, TypeKind::TypeParam { .. }) => {
                self.check_type_param_against(sub, sup) || self.check_type_param_mirror(sub, sup)
            }
            // Rule 9: Type parameter bounds — TypeParam <: T iff any upper bound <: T
            (TypeKind::TypeParam { .. }, _) => self.check_type_param_against(sub, sup),

            // Rule 9 (mirror): T <: TypeParam iff T <: every one of the type
            // parameter's own upper bounds (implicit `Object`/`Any?` when
            // unbounded, so almost anything qualifies). This is the
            // overload-applicability direction — a candidate whose declared
            // parameter is itself an unbound type variable (`<A> f(A a)`,
            // considered before that candidate's own inference has run) must
            // accept any argument its bound doesn't already rule out, not
            // just an argument that happens to equal the same placeholder.
            //
            // A primitive `sub` never satisfies this, bound or not: passing
            // a primitive value where a bare type variable is expected
            // always requires autoboxing first (`int` isn't a `T` — `T` gets
            // bound to `Integer`), and boxing is a loose-invocation-only
            // conversion (JLS §15.12.2.2/.3), not subtyping. Without this
            // guard, an unbounded `<T> f(T t)` looked strict-applicable to
            // *any* primitive argument (an empty bound set makes the
            // fold below vacuously true regardless of `sub`), so it beat a
            // same-arity sibling overload with the argument's real boxed
            // type as its own concrete parameter (`f(Boolean)`) outright —
            // that sibling never even reached strict-vs-loose comparison,
            // because only the generic candidate qualified for phase 1 at
            // all.
            (TypeKind::Primitive(_), TypeKind::TypeParam { .. }) => false,
            // A lambda/method-reference (`TypeKind::Function`) never
            // satisfies a bare type-parameter target either, for the same
            // reason: JLS §15.12.2.2/.3 only ever makes a lambda compatible
            // with a *functional interface* target type (SAM conversion, a
            // loose-invocation-only conversion below), never with a plain
            // type variable, no matter how unconstrained. Without this
            // guard, `<R> f(R r)` alongside `<R> f(Supplier<? extends R> s)`
            // looked strict-applicable to a lambda argument via the fold
            // below's vacuous truth for an unbounded `R` — so it was the
            // *only* strict-applicable candidate, phase 1 stopped there, and
            // the SAM-converting `Supplier<? extends R>` sibling (the
            // correct target) never even got compared, binding `R` to the
            // lambda's own closure type instead of its return type.
            (TypeKind::Function { .. }, TypeKind::TypeParam { .. }) => false,
            (_, TypeKind::TypeParam { .. }) => self.check_type_param_mirror(sub, sup),

            // Rule 10: Intersection — Intersection([A,B]) <: A, T <: Intersection iff T <: all.
            // The right-hand intersection decomposes first, so `A & B <: A & B`
            // asks `A & B <: A` and `A & B <: B` (JLS 4.10.2), each of which a
            // component of the left answers; read the other way round, a single
            // component had to reach the whole right-hand intersection.
            (TypeKind::Intersection(_), TypeKind::Intersection(parts)) => {
                let parts = parts.clone();
                parts.iter().all(|part| self.check_subtype(sub, *part))
            }
            (TypeKind::Intersection(parts), _) => {
                // JLS §4.9: a value of an intersection type is an instance of
                // *every* component, so `A & B <: T` holds as soon as *any
                // one* component already proves it — not only when every
                // component does. `.all()` here made an instanceof-narrowed
                // `ArgumentMatcher & ContainsExtraTypeInfo` fail against a
                // plain `ArgumentMatcher` parameter, since the unrelated
                // `ContainsExtraTypeInfo` component isn't itself an
                // `ArgumentMatcher`.
                parts.iter().any(|part| self.check_subtype(*part, sup))
            }
            (_, TypeKind::Intersection(parts)) => {
                // T <: Intersection([A,B]) iff T <: every component
                parts.iter().all(|part| self.check_subtype(sub, *part))
            }

            // Rule 11: Function types — contravariant params, covariant return
            (TypeKind::Function { .. }, TypeKind::Function { .. }) => {
                self.check_function_subtype(sub_kind, sup_kind)
            }

            // Rule 12: Flexible — Flexible(L,U) <: T iff L <: T; T <: Flexible(L,U) iff T <: U
            (TypeKind::Flexible { lower, .. }, _) => self.check_subtype(*lower, sup),
            (_, TypeKind::Flexible { upper, .. }) => self.check_subtype(sub, *upper),

            // Rule 13: Alias transparency — expand and retry
            (_, TypeKind::Alias { expansion, .. }) => self.check_subtype(sub, *expansion),
            (TypeKind::Alias { expansion, .. }, _) => self.check_subtype(*expansion, sup),

            // Catch-all: no rule applies
            _ => false,
        }
    }

    // ── Nominal subtyping (Rules 6 + 7) ───────────────────────────────

    fn check_nominal_subtype(
        &mut self,
        a_base: TypeId<'db>,
        a_args: &[TypeArg<'db>],
        a_outer: Option<Type<'db>>,
        b_base: TypeId<'db>,
        b_args: &[TypeArg<'db>],
    ) -> bool {
        // JLS §4.8/§5.1.9: a raw type (`new CustomMap()`, no type-argument
        // list at all) is unchecked-convertible to *any* parameterization
        // reachable through its supertype chain, not only one sharing its
        // exact base. `parameterized_supertypes` fills in each intermediate
        // step's *own* concrete type arguments as declared (`class
        // CustomMap<T> extends LinkedHashMap<Object, T>` substitutes a real
        // `Object`, not a wildcard, for `LinkedHashMap`'s first parameter),
        // so by the time a multi-hop walk reaches a step sharing `b_base`
        // the arguments are no longer empty and `check_type_args_compatible`'s
        // own raw-type carve-out (which only ever looks at that step's local
        // args) never fires — comparing the walked-in `Object` against
        // `b_args`'s `String` structurally, and failing. Capture rawness
        // once, from the original source, and thread it through every
        // recursive hop explicitly (re-deriving it from each hop's own,
        // already-substituted args would lose it after the first hop).
        //
        // §4.8 defines a raw type as *a generic declaration* named with no
        // type arguments. A declaration with no type parameters at all is not
        // raw — it is simply not generic, and its supertypes' arguments are
        // fixed by its own `extends`/`implements` clause. Reading every
        // argument-less type as raw let the unchecked-conversion escape hatch
        // swallow the comparison for every non-generic class: byte-buddy's
        // `interface TypeList extends FilterableList<TypeDescription,
        // TypeList>` counted as a `List<? extends java.lang.reflect.Type>`, so
        // both `makeInterface` overloads matched and the call was reported
        // ambiguous (J11006); a plainly wrong assignment (`List<B> b =
        // myListOfA;`) went unreported for the same reason.
        let source_is_raw = a_args.is_empty()
            && !vlie_hir::class_type_params(self.db, self.view, a_base).is_empty();
        if source_is_raw && self.strict {
            return self.raw_subtype(a_base, b_base, b_args);
        }
        self.check_nominal_subtype_impl(a_base, a_args, a_outer, b_base, b_args, source_is_raw)
    }

    /// Whether the raw type `a_base` is a subtype of `b_base<b_args>`
    /// without unchecked conversion: the supertypes of a raw type are the
    /// erasures of its class's supertypes (JLS 4.10.2), so it reaches only
    /// raw types. A raw `ArrayList` is not a `List<?>`: only the other
    /// direction, `List<?>` to raw `List`, holds.
    fn raw_subtype(
        &self,
        a_base: TypeId<'db>,
        b_base: TypeId<'db>,
        b_args: &[TypeArg<'db>],
    ) -> bool {
        if !b_args.is_empty() {
            return false;
        }
        if a_base == b_base
            || vlie_def::same_mapped_type(
                self.db,
                self.view.target_platform(self.db),
                a_base,
                b_base,
            )
        {
            return true;
        }
        let a_ty = Type::new(
            self.db,
            TypeKind::Applied {
                base: a_base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        supertypes::parameterized_supertypes(self.db, self.view, a_ty)
            .iter()
            .any(|s| {
                matches!(s.kind(self.db), TypeKind::Applied { base, .. }
                if *base == b_base || vlie_def::same_mapped_type(self.db,self.view.target_platform(self.db), *base, b_base))
            })
    }

    /// `a_outer` is A's enclosing type, which its supertypes are read
    /// through: `Outer<String>.Box implements Comparable<T>` is a
    /// `Comparable<String>`.
    fn check_nominal_subtype_impl(
        &mut self,
        a_base: TypeId<'db>,
        a_args: &[TypeArg<'db>],
        a_outer: Option<Type<'db>>,
        b_base: TypeId<'db>,
        b_args: &[TypeArg<'db>],
        source_is_raw: bool,
    ) -> bool {
        // Fast path: same base with same base. JVM mapped types count as the
        // same base — `kotlin.collections.List` and `java.util.List` are one
        // type under two names, and neither is reachable from the other's
        // supertype chain, so without this the walk below fails and a Kotlin
        // `List<String>` looks unrelated to a Java `List<String>`.
        if a_base == b_base
            || vlie_def::same_mapped_type(
                self.db,
                self.view.target_platform(self.db),
                a_base,
                b_base,
            )
        {
            return source_is_raw || self.check_type_args_compatible(a_base, a_args, b_args);
        }

        // Walk the supertype chain of A. A `?` keeps its parameter's declared
        // bound on the way up, as capture gives it (JLS 5.1.10): with
        // `interface Parameters<T extends Description> extends List<T>`, a
        // `Parameters<?>` is a `List<? extends Description>`, where projecting
        // the bare `?` would leave a `List<?>`.
        let a_args = self.stars_with_declared_bounds(a_base, a_args);
        let a_ty = Type::new(
            self.db,
            TypeKind::Applied {
                base: a_base,
                args: a_args.into(),
                outer: a_outer,
            },
            Nullability::NotNull,
        );
        // The chain is the whole transitive closure, each ancestor already
        // carrying the arguments substituted down from A, so one pass over
        // it sees every ancestor. Walking each ancestor's own closure again
        // took one step per path through the hierarchy, exponential in the
        // depth of an interface diamond.
        let chain = supertypes::parameterized_supertypes(self.db, self.view, a_ty);
        for supertype in chain.iter() {
            if let TypeKind::Applied { base, args, .. } = supertype.kind(self.db)
                && (*base == b_base
                    || vlie_def::same_mapped_type(
                        self.db,
                        self.view.target_platform(self.db),
                        *base,
                        b_base,
                    ))
                && (source_is_raw || self.check_type_args_compatible(*base, args, b_args))
            {
                return true;
            }
        }

        false
    }

    /// Check that type arguments are compatible per variance rules.
    ///
    /// `base` is the (shared) declaration whose type parameters carry the
    /// declaration-site variance. Each side's use-site argument is first promoted
    /// by that declared variance ([`promote_by_declared_variance`]) so that, e.g.,
    /// `Producer<Cat> <: Producer<Animal>` holds for `class Producer<out T>` even
    /// though both arguments are written invariantly.
    fn check_type_args_compatible(
        &mut self,
        base: TypeId<'db>,
        sub_args: &[TypeArg<'db>],
        sup_args: &[TypeArg<'db>],
    ) -> bool {
        // JLS 4.8/4.10.2: a Java **raw type** (`List`, no type-argument list at
        // all — distinct from a wildcard-parameterized `List<?>`, which is
        // `[Star]`, not `[]`) is both a supertype and a subtype of every
        // parameterization of the same generic declaration, an unchecked but
        // legal conversion `javac` only warns about. Kotlin has no raw-type
        // syntax, so an empty side here only ever arises from Java source; the
        // real bug this guards is comparing a body-position raw reference
        // (`List xs = ...`) against a fully parameterized one on the other
        // side, which real javac accepts.
        if sup_args.is_empty() {
            return true;
        }
        if sub_args.is_empty() {
            return !self.strict;
        }
        if sub_args.len() != sup_args.len() {
            return false;
        }

        let declared = vlie_hir::class_type_params(self.db, self.view, base);
        sub_args.iter().zip(sup_args.iter()).enumerate().all(|(i, (sub_raw, sup_raw))| {
            let decl_variance = declared.get(i).map(|tp| tp.variance);
            let sub_owned = promote_by_declared_variance(decl_variance, sub_raw);
            let sup_owned = promote_by_declared_variance(decl_variance, sup_raw);
            let sub = &sub_owned;
            let sup = &sup_owned;
            // Error absorption (Rule 2) inside a type-argument position: an
            // `Error` argument is transparent. This notably covers a
            // genuinely unresolvable type-argument name.
            //
            // A bare, still-unbound type parameter (`Box<X>` where `X` is a
            // `<X>` method type variable, resolved as a real `TypeParam` now
            // that both a candidate's parameter types and a bare class type
            // parameter reference produce one instead of `Error`) needs the
            // exact same leniency for the same reason: this is an
            // *applicability* check run before that candidate's own type
            // variables have been solved, not an equality check after
            // solving — an unsolved `X` must not manufacture a mismatch
            // against a concrete `Box<A>` argument merely because the
            // top-level invariant match below requires exact `kind`
            // equality, which `check_subtype`'s own permissive `TypeParam`
            // rules (JLS §18) never gets a chance to apply inside this
            // structural, non-`check_subtype` comparison.
            // A `Postponed` marker (a call's own type parameter, still
            // awaiting a callback lambda's own return-position or body-
            // driven solve) needs the exact same leniency for the exact
            // same reason — this structural, non-`check_subtype` comparison
            // never gets a chance to apply `check_subtype`'s own top-level
            // `Postponed` absorption (Rule 2) once it's nested one level
            // down inside an invariant type-argument position.
            let arg_is_unbound = |a: &TypeArg<'db>| {
                matches!(
                    a,
                    TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t)
                        if matches!(t.kind(self.db), TypeKind::Error | TypeKind::InferVar { .. })
                            || (matches!(t.kind(self.db), TypeKind::TypeParam { .. })
                                && !self.is_rigid_var(*t))
                )
            };
            // A rigid type variable is one known type, never a class type, so
            // it doesn't meet one in an invariant position: `Class<T>` is no
            // `Class<Class<?>>` inside the class declaring `T` (JLS 4.10.2).
            // Under `distinct_rigid` it meets no other rigid variable either,
            // so `List<T>` is no `List<U>`.
            if let (TypeArg::Invariant(a), TypeArg::Invariant(b)) = (sub, sup)
                && (self.is_rigid_var(*a) && self.rigid_mismatch(*b)
                    || self.is_rigid_var(*b) && self.rigid_mismatch(*a))
                && !self.same_type_variable(*a, *b)
            {
                return false;
            }
            if self.strict {
                return self.strictly_contained(base, i, sub, sup);
            }
            if arg_is_unbound(sub) || arg_is_unbound(sup) {
                return true;
            }
            match (sub, sup) {
                // Invariant — the core case: A == B
                (TypeArg::Invariant(a), TypeArg::Invariant(b)) => {
                    self.invariant_arg_compatible(*a, *b)
                }
                // Covariant: sub must be subtype of sup
                (TypeArg::Invariant(a), TypeArg::Covariant(b)) => self.bounded_arg_subtype(*a, *b),
                // A `? extends A` captures to a variable bounded by `A` and by
                // the parameter's declared bound (JLS 5.1.10), so either one
                // reaching `B` places it: `UseIterable<? extends CharSequence>`
                // is a `UseIterable<? extends Iterable<?>>` for `UseIterable<T
                // extends Iterable<?>>`.
                (TypeArg::Covariant(a), TypeArg::Covariant(b)) => {
                    self.bounded_arg_subtype(*a, *b) || self.star_within_upper_bound(base, i, *b)
                }
                // Contravariant: sup must be subtype of sub
                (TypeArg::Invariant(a), TypeArg::Contravariant(b))
                | (TypeArg::Contravariant(a), TypeArg::Contravariant(b)) => {
                    self.bounded_arg_subtype(*b, *a)
                }
                (TypeArg::Star, TypeArg::Covariant(b)) => self.star_within_upper_bound(base, i, *b),
                // A `?` captures to a fresh type variable (JLS 5.1.10), which
                // equals no type and lies above no `? super B` but the
                // bottom type, so `Class<?>` is no `Class<Class<?>>`; a cast
                // may still take it to either.
                (TypeArg::Star, TypeArg::Invariant(_) | TypeArg::Contravariant(_)) => self.for_cast,
                // `?` contains every argument (JLS 4.5.1).
                (_, TypeArg::Star) => true,

                // A `? extends A` or `? super A` captures to a fresh type
                // variable too, which equals no type (JLS 4.10.2, 5.1.10), so
                // `List<? extends Integer>` is no `List<Number>`; a cast may
                // still take it to one its bound relates to.
                (TypeArg::Covariant(a), TypeArg::Invariant(b)) => {
                    self.for_cast && self.bounded_arg_subtype(*a, *b)
                }
                (TypeArg::Contravariant(a), TypeArg::Invariant(b)) => {
                    self.for_cast && self.bounded_arg_subtype(*b, *a)
                }
                // Mixed bounds (JLS 4.5.1): `? super A` is contained only by
                // `? extends Object`, and `? extends A` by no `? super B`.
                (TypeArg::Contravariant(_), TypeArg::Covariant(b)) => {
                    b.is_bare(self.db, WellKnownType::JavaLangObject)
                        || b.is_bare(self.db, WellKnownType::KotlinAny)
                }
                (TypeArg::Covariant(_), TypeArg::Contravariant(_)) => false,
            }
        })
    }

    /// Whether the subtype's argument `sub` for `base`'s `index`-th parameter
    /// is contained by the supertype's argument `sup` (JLS 4.5.1) under
    /// [`Self::strict`]. A wildcard `sub` is captured first (JLS 5.1.10) to
    /// a fresh type variable, which equals no type: it is contained by no
    /// invariant argument, so `? extends Number` is not contained by
    /// `Number` and `?` not by `Object`. A captured `? extends A` or `?` is
    /// contained by no `? super B` either, and a captured `? super A` by a
    /// `? super B` only when `B` is a subtype of `A`. An argument whose type
    /// isn't known is contained.
    fn strictly_contained(
        &mut self,
        base: TypeId<'db>,
        index: usize,
        sub: &TypeArg<'db>,
        sup: &TypeArg<'db>,
    ) -> bool {
        let unknown = |a: &TypeArg<'db>| {
            matches!(a, TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t)
                if matches!(t.kind(self.db), TypeKind::Error | TypeKind::InferVar { .. }))
        };
        if unknown(sub) || unknown(sup) {
            return true;
        }
        match (sub, sup) {
            (_, TypeArg::Star) => true,
            (TypeArg::Invariant(a), TypeArg::Invariant(b)) => self.invariant_arg_compatible(*a, *b),
            (_, TypeArg::Invariant(_)) => false,
            (TypeArg::Invariant(a), TypeArg::Covariant(b)) => self.bounded_arg_subtype(*a, *b),
            // The capture's upper bound is `A` met with the declared bound.
            (TypeArg::Covariant(a), TypeArg::Covariant(b)) => {
                self.bounded_arg_subtype(*a, *b) || self.star_within_upper_bound(base, index, *b)
            }
            (TypeArg::Star | TypeArg::Contravariant(_), TypeArg::Covariant(b)) => {
                self.star_within_upper_bound(base, index, *b)
            }
            (TypeArg::Invariant(a) | TypeArg::Contravariant(a), TypeArg::Contravariant(b)) => {
                self.bounded_arg_subtype(*b, *a)
            }
            (TypeArg::Star | TypeArg::Covariant(_), TypeArg::Contravariant(_)) => false,
        }
    }

    /// `args` with each `?` of a parameter that declares one bound `B` as
    /// `? extends B`, the upper bound capture gives it (JLS 5.1.10). Only a
    /// bound naming a non-generic class that mentions no type variable is
    /// used, so the rewritten argument is exact; any other `?` is kept.
    fn stars_with_declared_bounds(
        &mut self,
        base: TypeId<'db>,
        args: &[TypeArg<'db>],
    ) -> Vec<TypeArg<'db>> {
        if !args.iter().any(|a| matches!(a, TypeArg::Star))
            || !matches!(
                base.origin(self.db),
                vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
            )
        {
            return args.to_vec();
        }
        let decl = vlie_def::type_decl_in(self.db, self.view, base);
        args.iter()
            .enumerate()
            .map(|(index, arg)| {
                if !matches!(arg, TypeArg::Star)
                    || !decl.type_param_bound_vars(self.db, index).is_empty()
                {
                    return arg.clone();
                }
                match decl.type_param_bounds(self.db, index).as_ref() {
                    [bound]
                        if vlie_hir::class_type_params(self.db, self.view, *bound).is_empty() =>
                    {
                        TypeArg::Covariant(Type::new(
                            self.db,
                            TypeKind::Applied {
                                base: *bound,
                                args: Box::new([]),
                                outer: None,
                            },
                            Nullability::NotNull,
                        ))
                    }
                    _ => arg.clone(),
                }
            })
            .collect()
    }

    /// Whether a `?` (Kotlin `*`) argument of `base`'s `index`-th parameter
    /// is contained by `? extends sup` (JLS 4.5.1). Capture (JLS 5.1.10)
    /// gives the `?` a fresh variable whose upper bound is the parameter's
    /// declared bound, so containment needs that bound to be a subtype of
    /// `sup`: `List<?>` is no `Iterable<? extends Iterable<?>>`.
    ///
    /// Bound arguments are not compared, only whether a bound's class
    /// reaches `sup`'s class, so the check rejects only a pair no
    /// parameterization could relate. A bound naming a type variable, one
    /// that does not resolve, and a declaration whose provider records no
    /// bounds (the synthetic Kotlin builtins) are accepted.
    pub(crate) fn star_within_upper_bound(
        &mut self,
        base: TypeId<'db>,
        index: usize,
        sup: Type<'db>,
    ) -> bool {
        let TypeKind::Applied { base: sup_base, .. } = sup.kind(self.db) else {
            return true;
        };
        let sup_base = *sup_base;
        if sup.is_bare(self.db, WellKnownType::JavaLangObject)
            || sup.is_bare(self.db, WellKnownType::KotlinAny)
        {
            return true;
        }
        if !matches!(
            base.origin(self.db),
            vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
        ) {
            return true;
        }
        let decl = vlie_def::type_decl_in(self.db, self.view, base);
        let Some(declared) = decl.type_params(self.db).get(index).cloned() else {
            return true;
        };
        if !decl.type_param_bound_vars(self.db, index).is_empty() {
            return true;
        }
        let bounds = decl.type_param_bounds(self.db, index);
        if bounds.is_empty() {
            // No declared bound means `Object`, which reaches no class but
            // itself; a declared bound that did not resolve proves nothing.
            return !declared.bounds.is_empty();
        }
        bounds
            .iter()
            .any(|bound| self.check_nominal_subtype(*bound, &[], None, sup_base, &[]))
    }

    /// `sub <: sup` for two types inside a **wildcard-bounded** type-argument
    /// position (`? extends T` / `? super T`), with the same platform-
    /// nullability tolerance the invariant position already has.
    ///
    /// A Java annotation does not participate in subtyping (JLS §4.10), so a
    /// side written `@NonNull T` and a side that is an unannotated (platform)
    /// `T` are the same Java type. `check_subtype`'s nullability rule does not
    /// know that and rejects `T` (platform) against `@NonNull T`, which decided
    /// *applicability*: pmd declares `Substitution extends
    /// MapFunction<@NonNull SubstVar, @NonNull JTypeMirror>` and passes one to
    /// a `Function<? super SubstVar, ? extends @NonNull JTypeMirror>`
    /// parameter — legal for javac, reported as "no suitable method" here.
    ///
    /// The retry runs only when a platform nullability is actually involved,
    /// so a pure-Kotlin comparison (where nullability is part of the type
    /// system and never `Unknown`) is unaffected.
    fn bounded_arg_subtype(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        if self.check_subtype(sub, sup) {
            return true;
        }
        if !sub.contains_platform_nullability(self.db)
            && !sup.contains_platform_nullability(self.db)
        {
            return false;
        }
        let sub = sub.with_nullability_stripped(self.db);
        let sup = sup.with_nullability_stripped(self.db);
        self.check_subtype(sub, sup)
    }

    /// Whether two types occupying the same **invariant** type-argument
    /// position are compatible for this structural (non-`check_subtype`)
    /// comparison.
    ///
    /// Java's invariant generics do require the two arguments to be the same
    /// type, so the base case is still an exact `kind` match plus the
    /// platform-nullability tolerance
    /// (`List<String!>`/`List<String>` — an unannotated Java platform read
    /// against a provably non-null one — are the same Java type and must not
    /// manufacture a mismatch).
    ///
    /// What the exact match alone cannot express is a **nested**
    /// parameterization whose own arguments are still unresolved: comparing
    /// `Tuple2<K2, V2>` (a candidate's own not-yet-solved method type
    /// parameters) against `Tuple2<String, Postponed>` compares two whole
    /// `Applied` values that are legitimately not `==`, even though every
    /// *position* inside them is compatible under exactly the leniency
    /// [`Self::check_type_args_compatible`] already grants one level up. So
    /// two same-declaration parameterizations recurse argument-wise instead,
    /// re-entering that same per-position leniency at each level — the whole
    /// point being that this runs as an *applicability* check, before a
    /// candidate's own type variables are solved, not as an equality check
    /// after solving. (vavr's `HashMap.mapKeys` calling its own sibling
    /// `map(BiFunction<? super K, ? super V, Tuple2<K2, V2>> mapper)`: the
    /// lambda argument's own type carries `Tuple2<K2, Postponed>` while the
    /// candidate declares `Tuple2<K2, V2>`, and the whole overload read as
    /// inapplicable — `J11002` — purely from that outermost inequality.)
    ///
    /// An unresolved marker (`Error`, a bare `TypeParam`, a `Postponed`) is
    /// checked *first*, and unconditionally lenient — matching
    /// `check_type_args_compatible`'s own outermost `arg_is_unbound` exactly,
    /// including its indifference to nullability, since a type that is not
    /// known at all has no meaningful nullability to compare either.
    fn invariant_arg_compatible(&mut self, a: Type<'db>, b: Type<'db>) -> bool {
        let (a_kind, b_kind) = (a.kind(self.db), b.kind(self.db));
        let unresolved = |k: &TypeKind<'db>| {
            matches!(
                k,
                TypeKind::Error | TypeKind::TypeParam { .. } | TypeKind::InferVar { .. }
            )
        };
        if unresolved(a_kind) || unresolved(b_kind) {
            return true;
        }
        if !(a.nullability(self.db) == b.nullability(self.db)
            || a.nullability(self.db) == Nullability::Unknown
            || b.nullability(self.db) == Nullability::Unknown)
        {
            return false;
        }
        // Two parameterizations of the same generic declaration, both with a
        // real argument list: compare argument-wise. Gated on both lists
        // being non-empty so a *raw* type on either side still falls to the
        // exact-`kind` base case below rather than through
        // `check_type_args_compatible`'s own raw-type early return, which
        // would drop the nullability comparison this position still owes.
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
            && a_base == b_base
            && a_args.is_empty() == b_args.is_empty()
        {
            // A member class of a generic class is the same type only under
            // the same enclosing type (JLS 4.8, 4.10.2): `Outer<T>.Inner`
            // named in a body and in a signature is one type. A side naming
            // no enclosing type is raw there, as `check_subtype` reads it.
            let outers_equal = match (a_outer, b_outer) {
                (Some(a), Some(b)) => self.invariant_arg_compatible(*a, *b),
                _ => true,
            };
            return outers_equal
                && (a_args.is_empty() || self.check_type_args_compatible(*a_base, a_args, b_args));
        }
        if let (TypeKind::Array(a_elem), TypeKind::Array(b_elem)) = (&a_kind, &b_kind) {
            return self.invariant_arg_compatible(*a_elem, *b_elem);
        }
        a_kind == b_kind
    }

    /// Whether `t` is a type variable that is rigid where the check is made.
    fn is_rigid_var(&self, t: Type<'db>) -> bool {
        matches!(t.kind(self.db), TypeKind::TypeParam { owner, .. } if self.rigid.contains(owner))
    }

    /// Whether `t`, set in an invariant position against a rigid type
    /// variable, is a type that variable can't be: a class type, a capture,
    /// which is one unknown type of its own (JLS 5.1.10), or under
    /// `distinct_rigid` a rigid variable that isn't the same one.
    fn rigid_mismatch(&self, t: Type<'db>) -> bool {
        matches!(
            t.kind(self.db),
            TypeKind::Applied { .. } | TypeKind::Captured { .. }
        ) || self.distinct_rigid && self.is_rigid_var(t)
    }

    /// Whether `a` and `b` are the same type variable, whatever nullness
    /// either spells.
    fn same_type_variable(&self, a: Type<'db>, b: Type<'db>) -> bool {
        matches!(
            (a.kind(self.db), b.kind(self.db)),
            (
                TypeKind::TypeParam { owner: x, index: i },
                TypeKind::TypeParam { owner: y, index: j },
            ) if x == y && i == j
        )
    }

    // ── Type parameter bounds (Rule 9) ────────────────────────────────

    fn check_type_param_against(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        let TypeKind::TypeParam { owner, index } = sub.kind(self.db) else {
            return false;
        };
        // A type parameter `T : B` is a subtype of `sup` whenever one of its
        // upper bounds `B` is: `T <: B <: sup`. Bounds are resolved to their raw
        // nominal type (type arguments dropped), which keeps this sound — an
        // over-broad bound only makes subtyping *more* permissive, never
        // manufacturing a mismatch. A parameter with no resolvable bound has an
        // implicit `Any?`/`Object` bound, so only `Object`-like `sup` succeeds,
        // which Rule 4 already handles before dispatch.
        //
        // Under `strict`, with no unchecked conversion, a raw bound reaches no
        // parameterization, so the bound is first read with its arguments
        // where its declaration gives them, not null at the top like the bare
        // bound below: `W extends List<?>` is a `List<?>` and a
        // `Collection<?>` (JLS 4.10.2).
        if self.strict
            && let Some(bounds) =
                crate::declared_bounds::declared_bound_types(self.db, self.view, *owner, *index)
            && bounds.iter().any(|bound| {
                let bound = Type::new(self.db, bound.kind(self.db).clone(), Nullability::NotNull);
                self.check_subtype(bound, sup)
            })
        {
            return true;
        }
        let bounds =
            crate::declared_bounds::type_param_bound_classes(self.db, self.view, *owner, *index);
        if bounds.iter().any(|&bound_id| {
            let bound_ty = Type::new(
                self.db,
                TypeKind::Applied {
                    base: bound_id,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            self.check_subtype(bound_ty, sup)
        }) {
            return true;
        }
        // Transitive bounds: `<T : Animal, U : T>` gives `U <: T`, so `U`
        // inherits `T`'s bounds. Recurse through each sibling-parameter bound as
        // its own `TypeParam` — `check_subtype`'s cycle detection makes a mutual
        // bound (`<T : U, U : T>`) terminate rather than loop.
        let var_bounds =
            crate::declared_bounds::type_param_bound_siblings(self.db, self.view, *owner, *index);
        if var_bounds.iter().any(|&var_index| {
            let bound_ty = Type::new(
                self.db,
                TypeKind::TypeParam {
                    owner: *owner,
                    index: var_index,
                },
                Nullability::NotNull,
            );
            self.check_subtype(bound_ty, sup)
        }) {
            return true;
        }
        // A bound that is a type variable of another owner, a method's
        // `<T extends B>` bounded by its class's `B`, gives `T <: B` as a
        // sibling's does (JLS 4.10.2).
        let written =
            crate::declared_bounds::declared_bounds_as_written(self.db, self.view, *owner, *index);
        written.is_some_and(|bounds| {
            bounds.iter().any(|bound| {
                matches!(bound.kind(self.db), TypeKind::TypeParam { owner: o, .. } if o != owner)
                    && self.check_subtype(*bound, sup)
            })
        })
    }

    /// Rule 9 (mirror): `T <: TypeParam` iff `T <: every one of the type
    /// parameter's own upper bounds` (implicit `Object`/`Any?` when
    /// unbounded, so almost anything qualifies). This is the
    /// overload-applicability direction — a candidate whose declared
    /// parameter is itself an unbound type variable (`<A> f(A a)`,
    /// considered before that candidate's own inference has run) must
    /// accept any argument its bound doesn't already rule out, not just an
    /// argument that happens to equal the same placeholder.
    fn check_type_param_mirror(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        let TypeKind::TypeParam { owner, index } = sup.kind(self.db) else {
            return false;
        };
        // A rigid variable is one unknown type: nothing else is a subtype of
        // it through its bound (JLS 4.10.2). `String` is no `S` in
        // `<S> S make() { return "x"; }`.
        if self.rigid.contains(owner) {
            return match sub.kind(self.db) {
                TypeKind::Never | TypeKind::Error => true,
                // The variable itself, whatever nullness either side spells,
                // which Rule 5 has already compared.
                TypeKind::TypeParam {
                    owner: sub_owner,
                    index: sub_index,
                } => sub_owner == owner && sub_index == index,
                TypeKind::Intersection(parts) => {
                    let parts = parts.clone();
                    parts.iter().any(|p| self.check_subtype(*p, sup))
                }
                _ => false,
            };
        }
        let bounds =
            crate::declared_bounds::type_param_bound_classes(self.db, self.view, *owner, *index);
        bounds.iter().all(|&bound_id| {
            let bound_ty = Type::new(
                self.db,
                TypeKind::Applied {
                    base: bound_id,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            self.check_subtype(sub, bound_ty)
        })
    }

    // ── Function types (Rule 11) ──────────────────────────────────────

    fn check_function_subtype(
        &mut self,
        sub_kind: &TypeKind<'db>,
        sup_kind: &TypeKind<'db>,
    ) -> bool {
        let TypeKind::Function {
            receiver: sub_recv,
            params: sub_params,
            ret: sub_ret,
            suspend: sub_suspend,
        } = sub_kind
        else {
            return false;
        };
        let TypeKind::Function {
            receiver: sup_recv,
            params: sup_params,
            ret: sup_ret,
            suspend: sup_suspend,
        } = sup_kind
        else {
            return false;
        };

        // Suspend modifier must match
        if sub_suspend != sup_suspend {
            return false;
        }

        // Receiver: contravariant (sub's receiver must be a supertype of sup's)
        match (sub_recv, sup_recv) {
            (Some(sr), Some(sup_r)) => {
                if !self.check_subtype(*sup_r, *sr) {
                    return false;
                }
            }
            (None, Some(_)) => return false, // sub has no receiver, sup does
            _ => {}
        }

        // Parameters: contravariant (must match in arity, then each param is contravariant)
        if sub_params.len() != sup_params.len() {
            return false;
        }
        for (sp, sup_p) in sub_params.iter().zip(sup_params.iter()) {
            if !self.check_subtype(*sup_p, *sp) {
                return false;
            }
        }

        // Return type: covariant
        self.check_subtype(*sub_ret, *sup_ret)
    }

    // ── Assignability ─────────────────────────────────────────────────

    fn check_assignable(&mut self, source: Type<'db>, target: Type<'db>) -> bool {
        // 1. Subtyping — always a valid assignment
        if self.check_subtype(source, target) {
            return true;
        }

        let src_kind = source.kind(self.db);
        let tgt_kind = target.kind(self.db);

        // 2. Primitive widening: byte→short→int→long→float→double, char→int
        if let (TypeKind::Primitive(src_p), TypeKind::Primitive(tgt_p)) = (&src_kind, &tgt_kind)
            && can_widen_primitive(*src_p, *tgt_p)
        {
            return true;
        }

        // 3. Boxing: Primitive(Int) → Applied(Integer)
        if let TypeKind::Primitive(src_p) = &src_kind
            && let TypeKind::Applied { base, .. } = &tgt_kind
            && is_boxed_class(*src_p, base, self.db)
        {
            return true;
        }

        // 3b. Boxing then widening reference conversion: `int` → box to
        // `Integer` → upcast to whatever `Integer` itself is assignable to
        // (`Object`, `Number`, `Comparable<Integer>`, …) — JLS §5.2's boxing
        // conversion composes with a following widening reference
        // conversion, so an assignment target need not be the exact wrapper
        // class. Only the direct-match case above was modeled; passing a
        // primitive where a supertype of its wrapper is expected (e.g. an
        // `int` argument in an `Object...` vararg position) read as
        // unassignable.
        // An intersection target, the lub of a boxed result and another a
        // lambda returns, takes the box the same way (JLS 5.2, 4.9).
        if let TypeKind::Primitive(src_p) = &src_kind
            && matches!(
                tgt_kind,
                TypeKind::Applied { .. } | TypeKind::Intersection(_)
            )
            && self.check_subtype(boxed_type(*src_p, self.db, self.view), target)
        {
            return true;
        }

        // 3c. Boxing to satisfy a bare type-parameter target: a primitive
        // argument passed where an unbound-or-bounded `<T>` is expected
        // needs boxing first too, exactly like 3b's concrete-class target —
        // `check_subtype`'s own `TypeParam`-mirror rule deliberately never
        // admits a primitive `sub` (a primitive can never satisfy a bare
        // type variable via subtyping alone; that always requires
        // autoboxing, a loose-invocation-only conversion, JLS
        // §15.12.2.2/.3), so this loose-only path re-checks with the boxed
        // type explicitly instead of relying on that stricter rule.
        // A captured variable takes a boxed primitive the same way: `int` to
        // `CAP of ? super Integer` boxes to `Integer`, which reaches the
        // capture through its lower bound.
        if let TypeKind::Primitive(src_p) = &src_kind
            && matches!(
                tgt_kind,
                TypeKind::TypeParam { .. } | TypeKind::Captured { .. }
            )
            && self.check_subtype(boxed_type(*src_p, self.db, self.view), target)
        {
            return true;
        }

        // A capture unboxes as its upper bound does (javac's
        // `Types.unboxedType` reads it through `asSuper`), so `int x =
        // b.get()` on a `Box<? extends Integer>` assigns.
        if matches!(tgt_kind, TypeKind::Primitive(_))
            && matches!(src_kind, TypeKind::Captured { .. })
        {
            let upper = source.capture_upper_bound(self.db);
            return self.check_assignable(upper, target);
        }

        // 4. Unboxing: Applied(Integer) → Primitive(Int) (warn: possible NPE)
        if let TypeKind::Primitive(tgt_p) = &tgt_kind
            && let TypeKind::Applied { base, .. } = &src_kind
            && is_boxed_class(*tgt_p, base, self.db)
        {
            // The source's nullability determines whether NPE is possible
            return true;
        }

        // 4a. Unboxing then widening primitive conversion (JLS §5.3): method
        // invocation conversion permits "an unboxing conversion optionally
        // followed by a widening primitive conversion", so an `Integer`
        // argument satisfies a `long`, `float`, or `double` parameter — not
        // only its own `int`. Rule 4 modeled just the exact-primitive case,
        // so vavr's `nameScore(String, long)` called with a boxed `Integer`
        // read as a type mismatch. `Boolean` and `Double` are absent because
        // neither widens to any primitive but itself, which rule 4 covers.
        if let TypeKind::Primitive(tgt_p) = &tgt_kind
            && let TypeKind::Applied { base, .. } = &src_kind
            && [
                PrimitiveType::Byte,
                PrimitiveType::Short,
                PrimitiveType::Char,
                PrimitiveType::Int,
                PrimitiveType::Long,
                PrimitiveType::Float,
            ]
            .iter()
            .any(|src_p| {
                is_boxed_class(*src_p, base, self.db) && can_widen_primitive(*src_p, *tgt_p)
            })
        {
            return true;
        }

        // 4b. Kotlin builtin identity: a JVM primitive and the Kotlin class it
        // denotes are the same type (`kotlin.Int` ≡ `int`, etc.). A Kotlin
        // parameter/property `x: Int` resolves to `Applied { kotlin.Int }` while an
        // integer literal produces `Primitive(Int)`; bridge both directions. Keyed on
        // the `kotlin.*` fqn, so Java types are unaffected.
        if let TypeKind::Primitive(src_p) = &src_kind
            && let TypeKind::Applied { base, .. } = &tgt_kind
            && is_kotlin_builtin_primitive_class(*src_p, base, self.db)
        {
            return true;
        }
        if let TypeKind::Primitive(tgt_p) = &tgt_kind
            && let TypeKind::Applied { base, .. } = &src_kind
            && is_kotlin_builtin_primitive_class(*tgt_p, base, self.db)
        {
            return true;
        }

        // 5. Platform coercion: Unknown(T) → NotNull(T) (warn: possible NPE).
        // Java's null type is `Never` with the platform nullability, which is
        // its identity rather than a platform reading: read as not-null, it
        // would become Kotlin's `Nothing` and convert to a primitive, which
        // `null` never does (JLS 5.2), so `f(null)` would meet `f(boolean)`.
        if source.nullability(self.db) == Nullability::Unknown
            && !matches!(src_kind, TypeKind::Never)
            && target.nullability(self.db) == Nullability::NotNull
            && self.check_subtype(
                Type::new(self.db, src_kind.clone(), Nullability::NotNull),
                Type::new(self.db, tgt_kind.clone(), Nullability::NotNull),
            )
        {
            return true;
        }

        // 6. Raw type coercion (JLS §5.1.9): parameterized type assignable to its raw supertype.
        // e.g. `ArrayList<String>` → `List` (raw).
        if let TypeKind::Applied {
            base: src_base,
            args: src_args,
            ..
        } = &src_kind
            && !src_args.is_empty()
            && let TypeKind::Applied { args: tgt_args, .. } = &tgt_kind
            && tgt_args.is_empty()
        {
            let src_raw = Type::new(
                self.db,
                TypeKind::Applied {
                    base: *src_base,
                    args: Box::new([]),
                    outer: None,
                },
                source.nullability(self.db),
            );
            if self.check_subtype(src_raw, target) {
                return true;
            }
        }

        // 7. SAM conversion: Function type → functional interface (structural)
        if let TypeKind::Function { params, .. } = &src_kind
            && let TypeKind::Applied { base, .. } = &tgt_kind
        {
            // A method-reference/lambda value's own concrete parameter count
            // must match the target SAM's single abstract method — without
            // this, e.g. `Tuple2::_2` (a real 1-param `TypeKind::Function`)
            // structurally "converted" to *any* single-abstract-method
            // interface regardless of its arity, making a 1-arg
            // `Function<T,R>` overload and an unrelated 2-arg
            // `BiFunction<T,U,R>` overload both look applicable to the same
            // method-reference argument — spuriously ambiguous (J11006)
            // between overloads that a real arity check would leave only one
            // of applicable.
            if functional_arity(self.db, self.view, *base, 0) == Some(params.len()) {
                return true;
            }
        }

        false
    }
}

/// Whether `base` is a functional interface (JLS 9.9): `Some(false)` for a
/// class, an enum, a record, an annotation interface, or an interface whose
/// abstract methods, declared and inherited, are not exactly one, and
/// `None` when the hierarchy can't be read, a member's arity unknown, so a
/// caller reporting the answer reports only one it knows.
/// A library class is read through `view` (ADR-0620).
pub fn is_functional_interface<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> Option<bool> {
    functional_shape(db, view, base)
        .map(|shape| matches!(shape, FunctionalShape::Functional { .. }))
}

/// The parameter count of the one abstract method that makes `base` a
/// functional interface (JLS 9.9), or `None` when it is none: the abstract
/// methods it declares and inherits, one per override-equivalent signature,
/// less those it declares a default for, must be exactly one.
pub(crate) fn functional_arity<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    base: TypeId<'db>,
    depth: u8,
) -> Option<usize> {
    if !matches!(
        vlie_def::type_decl_in(db, view, base).kind(db),
        vlie_def::DeclKind::Interface | vlie_def::DeclKind::FunInterface
    ) {
        return None;
    }
    let mut methods: Vec<AbstractMethod<'_>> = Vec::new();
    abstract_signatures(db, view, base, base, depth, &mut methods)?;
    match methods.as_slice() {
        [method] => Some(method.arity),
        _ => None,
    }
}

/// What the abstract methods of an interface make it (JLS 9.8): a functional
/// interface, or the reason it is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FunctionalShape<'db> {
    /// One abstract method, up to override-equivalence: the member
    /// `method` of its declaring interface, with every other member of the
    /// same signature the interface inherits along with it, whose return
    /// types one of them must be substitutable for (JLS 9.9).
    Functional {
        method: (TypeId<'db>, u32),
        merged: Vec<(TypeId<'db>, u32)>,
    },
    /// A class, an enum, a record or an annotation interface.
    NotInterface,
    /// An interface with no abstract method.
    NoAbstracts,
    /// An interface with abstract methods of more than one signature.
    SeveralAbstracts,
}

/// What `base` is as a target of a lambda or method reference (JLS 9.8),
/// or `None` when its hierarchy or a member's arity can't be read, so a
/// caller reporting the answer reports only one it knows.
pub(crate) fn functional_shape<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    base: TypeId<'db>,
) -> Option<FunctionalShape<'db>> {
    match vlie_def::type_decl_in(db, view, base).kind(db) {
        vlie_def::DeclKind::Interface | vlie_def::DeclKind::FunInterface => {
            let mut methods: Vec<AbstractMethod<'db>> = Vec::new();
            abstract_signatures(db, view, base, base, 0, &mut methods)?;
            Some(match methods.as_slice() {
                [] => FunctionalShape::NoAbstracts,
                [method] => FunctionalShape::Functional {
                    method: (method.owner, method.member_index),
                    merged: method.merged.clone(),
                },
                _ => FunctionalShape::SeveralAbstracts,
            })
        }
        vlie_def::DeclKind::Class
        | vlie_def::DeclKind::Enum
        | vlie_def::DeclKind::Record
        | vlie_def::DeclKind::AnnotationDecl
        | vlie_def::DeclKind::Object
        | vlie_def::DeclKind::CompanionObject
        | vlie_def::DeclKind::ValueClass => Some(FunctionalShape::NotInterface),
        _ => None,
    }
}

/// One method an interface declares or inherits, known by its name and
/// arity and by the declaration and member that declare it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AbstractMethod<'db> {
    name: SmolStr,
    arity: usize,
    owner: TypeId<'db>,
    member_index: u32,
    /// The members of other declarations whose signatures are
    /// override-equivalent to this one's, inherited along with it.
    merged: Vec<(TypeId<'db>, u32)>,
}

impl<'db> AbstractMethod<'db> {
    /// Whether `self` and `other`, read as members of `root`, are one
    /// method: the same member reached twice, or methods of two
    /// declarations whose signatures are override-equivalent, the
    /// erasures of their parameter types the same once the superinterface
    /// type arguments `root` gives are substituted (JLS 8.4.2, 9.4.1). Two
    /// members of one declaration are two methods. A pair whose erasures
    /// can't be read is taken by name and arity alone.
    fn same_method(
        &self,
        db: &'db dyn vlie_salsa::Db,
        view: vlie_def::ClassViewKey<'db>,
        root: TypeId<'db>,
        other: &AbstractMethod<'db>,
    ) -> bool {
        if self.name != other.name || self.arity != other.arity {
            return false;
        }
        if self.owner == other.owner {
            return self.member_index == other.member_index;
        }
        let erased = |m: &AbstractMethod<'db>| {
            crate::member_parameters::erased_parameter_names(
                db,
                view,
                root,
                m.owner,
                m.member_index,
            )
        };
        match (erased(self), erased(other)) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }
}

/// Adds to `out` every abstract method `base` declares or inherits through
/// its superinterfaces, read as members of `root`, once each, less those
/// `base` declares a default or static method of the same signature for.
/// `None` when a member's arity is unknown or the hierarchy runs past
/// `depth` 16, a cycle only broken code has.
fn abstract_signatures<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    root: TypeId<'db>,
    base: TypeId<'db>,
    depth: u8,
    out: &mut Vec<AbstractMethod<'db>>,
) -> Option<()> {
    if depth > 16 {
        return None;
    }
    let decl = vlie_def::type_decl_in(db, view, base);
    let mut own_abstract: Vec<AbstractMethod<'db>> = Vec::new();
    let mut own_concrete: Vec<AbstractMethod<'db>> = Vec::new();
    for m in decl.members(db).iter() {
        if !matches!(m.kind, vlie_def::MemberDeclKind::Method { .. })
            || redeclares_object_method(db, view, base, m.name.as_str(), m.member_index)
        {
            continue;
        }
        let name = SmolStr::new(m.name.as_str());
        let arity = decl.member_param_count(db, m.member_index);
        if m.modifiers.contains(vlie_def::Modifiers::ABSTRACT) {
            own_abstract.push(AbstractMethod {
                name,
                arity: arity?,
                owner: base,
                member_index: m.member_index,
                merged: Vec::new(),
            });
        } else if let Some(arity) = arity {
            own_concrete.push(AbstractMethod {
                name,
                arity,
                owner: base,
                member_index: m.member_index,
                merged: Vec::new(),
            });
        }
    }
    let mut inherited: Vec<AbstractMethod<'db>> = Vec::new();
    for iface in decl.interfaces(db).iter() {
        abstract_signatures(db, view, root, *iface, depth + 1, &mut inherited)?;
    }
    // A method `base` declares overrides the inherited ones of its
    // signature, which are then no members of it; methods inherited from two
    // superinterfaces are both members, so each is kept to be weighed
    // (JLS 9.9).
    inherited.retain(|k| {
        !own_concrete
            .iter()
            .chain(&own_abstract)
            .any(|c| c.same_method(db, view, root, k))
    });
    for method in own_abstract.into_iter().chain(inherited) {
        match out
            .iter_mut()
            .find(|o| o.same_method(db, view, root, &method))
        {
            Some(existing) => {
                let keys =
                    std::iter::once((method.owner, method.member_index)).chain(method.merged);
                for key in keys {
                    if key != (existing.owner, existing.member_index)
                        && !existing.merged.contains(&key)
                    {
                        existing.merged.push(key);
                    }
                }
            }
            None => out.push(method),
        }
    }
    Some(())
}

/// Whether the method `name` at `member_index` of `owner` has the signature
/// of one of `Object`'s public instance methods that an interface can
/// redeclare, `equals(Object)`, `hashCode()` or `toString()`, so it doesn't
/// count toward a functional interface's one abstract method (JLS 9.8):
/// every class implements it already, as `Comparator` redeclares
/// `equals(Object)`. `equals(String)` is no such method. An `equals` whose
/// parameter type can't be read is taken to be one.
pub(crate) fn redeclares_object_method<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    member_index: u32,
) -> bool {
    let decl = vlie_def::type_decl_in(db, view, owner);
    match (name, decl.member_param_count(db, member_index)) {
        ("hashCode" | "toString", Some(0)) => true,
        ("equals", Some(1)) => {
            crate::member_parameters::erased_parameter_names(db, view, owner, owner, member_index)
                .is_none_or(|names| names.first().is_some_and(|n| n == "java.lang.Object"))
        }
        _ => false,
    }
}
