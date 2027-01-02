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
//! let mut checker = SubtypeChecker::new(db, view);
//! assert!(checker.is_subtype(string_type, object_type));
//! assert!(checker.is_assignable(int_type, long_type));
//! let lub = checker.common_supertype(string_type, int_type); // → Object
//! ```

/// Functions.
pub mod functions;
/// Glb.
pub mod glb;
/// Integer literal.
pub mod integer_literal;
/// Lub.
pub mod lub;
/// Primitives.
pub mod primitives;

pub use crate::functional::{SamRule, SamTarget};
pub use vlie_type_views::function_class::{
    function_class, is_kotlin_function_class, is_kotlin_function_type,
    is_kotlin_reflection_callable_class, reflected_function_class, reflected_property_class,
};

pub use self::functions::{function_value_signature, function_value_signature_in_view};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::Variance;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Promote a use-site type argument by its type parameter's declaration-site
/// variance. A `class Producer<out T>` makes every bare (invariant-written)
/// argument behave covariantly, and `class Consumer<in T>` contravariantly, so a
/// bare argument in such a position is lifted to the matching projection before
/// the pairwise variance check, and before the constraint reducer's
/// containment under subtyping. Arguments that already carry a use-site
/// projection, star projections, and invariant declarations are returned
/// unchanged.
pub fn promote_by_declared_variance<'db>(
    declared: Option<Variance>,
    arg: &TypeArg<'db>,
) -> TypeArg<'db> {
    match (declared, arg) {
        (Some(Variance::Covariant), TypeArg::Invariant(t)) => TypeArg::Covariant(*t),
        (Some(Variance::Contravariant), TypeArg::Invariant(t)) => TypeArg::Contravariant(*t),
        _ => arg.clone(),
    }
}

/// The lower bound of the captured type `ty`, with the null `ty` has: what a
/// type other than the capture itself is below to be below the capture.
fn captured_lower<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<Type<'db>> {
    let TypeKind::Captured { lower, .. } = ty.kind(db) else {
        return None;
    };
    if ty.nullability(db) == Nullability::Nullable {
        lower.map(|lower| lower.or_null(db))
    } else {
        *lower
    }
}

/// The class whose type parameters' declaration-site variance governs the
/// argument-wise comparison of `sub <: sup`, two parameterizations of one class
/// or of the two classes of a JVM mapped-type pair
/// ([`vlie_declaration_types::same_mapped_type`]).
///
/// The supertype's parameters decide containment, so a `MutableList<Cat>` and
/// a `java.util.List<Cat>` are each a `List<Animal>` under
/// `kotlin.collections.List<out E>`. The JVM class of a pair declares no
/// variance, so when it is the supertype the subtype's class governs instead,
/// and a Kotlin `List<Cat>` stays an argument for a `java.util.List<Animal>`.
pub fn variance_owner<'db>(
    db: &'db dyn Db,
    platform: vlie_core::TargetPlatform,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> TypeId<'db> {
    if sub != sup && !vlie_declaration_types::is_kotlin_mapped_type(db, platform, sup) {
        sub
    } else {
        sup
    }
}

/// The interfaces, as package and class name, that the JVM class of the
/// Kotlin class `class` implements and its declaration doesn't say: every
/// array is `Cloneable` and `java.io.Serializable`, and a few other builtins,
/// `String` among them, are `Serializable`. None where `view` reads Java or
/// targets another platform.
pub fn undeclared_jvm_interfaces<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> &'static [(&'static str, &'static str)] {
    if !vlie_type_views::kotlin_view::is_kotlin(view)
        || !view.target_platform(db).uses_jvm()
        || !is_serializable_builtin(db, class)
    {
        return &[];
    }
    let array = (class.fqn_ref(db).class_path.last()).is_some_and(|name| name.ends_with("Array"));
    if array {
        &ARRAY_INTERFACES
    } else {
        &ARRAY_INTERFACES[..1]
    }
}

/// The interfaces of every array (JLS 4.10.3), `Cloneable` under its Java and
/// its Kotlin name.
const ARRAY_INTERFACES: [(&str, &str); 3] = [
    ("java.io", "Serializable"),
    ("java.lang", "Cloneable"),
    ("kotlin", "Cloneable"),
];

/// Whether `class` is one of `interfaces`, given as package and class name.
fn is_one_of(db: &dyn Db, class: TypeId<'_>, interfaces: &[(&str, &str)]) -> bool {
    let fqn = class.fqn_ref(db);
    matches!(&fqn.class_path[..], [name]
        if interfaces.contains(&(fqn.package.as_str(), name.as_str())))
}

/// Whether `class` is a Kotlin builtin whose JVM class is `Serializable`.
fn is_serializable_builtin<'db>(db: &'db dyn Db, class: vlie_salsa::TypeId<'db>) -> bool {
    let fqn = class.fqn_ref(db);
    matches!(&fqn.class_path[..], [name] if vlie_declaration_types::is_serializable_builtin(&fqn.package, name))
}

use self::primitives::{boxed_type, can_widen_primitive, is_boxed_class};
use vlie_type_hierarchy::supertypes;

/// Maximum active recursion depth for [`SubtypeChecker::check_subtype`].
/// Bounds expanding contravariant recursive generics (whose `(sub, sup)` pairs
/// grow without repeating) so they reject conservatively instead of overflowing
/// the stack.
const MAX_SUBTYPE_DEPTH: usize = 64;

/// Maximum enclosing-class steps inspected by [`has_type_args`].
const MAX_ENCLOSING_TYPE_ARG_DEPTH: u8 = 16;

/// Upper bound on entries retained in `SubtypeChecker::subtype_memo` and
/// `SubtypeChecker::invariant_memo`; reaching the limit clears the map before
/// inserting so a long-lived checker cannot grow unboundedly while fresh
/// comparisons stay memoized.
pub const MAX_SUBTYPE_MEMO: usize = 2048;

/// Canonicalize an unordered pair of interned types for symmetric memo lookup.
fn canonical_type_pair<'db>(a: Type<'db>, b: Type<'db>) -> (Type<'db>, Type<'db>) {
    use salsa::plumbing::AsId as _;
    if a.as_id() <= b.as_id() {
        (a, b)
    } else {
        (b, a)
    }
}

/// Whether `ty` (or any enclosing outer class in its chain) carries at least
/// one type argument.
fn has_type_args<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> bool {
    let mut depth = 0u8;
    while depth < MAX_ENCLOSING_TYPE_ARG_DEPTH {
        match ty.kind(db) {
            TypeKind::Applied { args, outer, .. } => {
                if !args.is_empty() {
                    return true;
                }
                match outer {
                    Some(o) => ty = *o,
                    None => return false,
                }
            }
            _ => return false,
        }
        depth += 1;
    }
    false
}

/// Subtype, assignability, and LUB checker.
///
/// All three operations are defined on the same `(sub, sup)` relation and
/// share cycle-detection state, so a single `SubtypeChecker` handles them
/// together.
pub struct SubtypeChecker<'db> {
    db: &'db dyn Db,
    /// The view every read of a library class's shape takes: the
    /// compilation the checked code belongs to (ADR-0620).
    view: vlie_declaration_index::ClassViewKey<'db>,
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
    /// depends on the sets on `Self::lub_in_progress`, so it is neither
    /// read from nor written to the memo.
    pub lub_memo: FxHashMap<Box<[Type<'db>]>, Type<'db>>,
    /// Whether two different rigid type variables are two types in an
    /// invariant argument position (see [`Self::with_distinct_rigid`]).
    distinct_rigid: bool,
    /// Whether every type variable is treated as rigid regardless of
    /// [`Self::rigid`], used while checking subtyping inside LUB so an
    /// unrelated type never counts as a subtype of an arbitrary type variable.
    all_type_params_rigid: bool,
    /// Whether the check takes subtyping alone, with no unchecked conversion
    /// and with exact containment (see [`Self::strict`]).
    strict: bool,
    /// Kotlin overload specificity compares platform nullability as flexible.
    flexible_platform: bool,
    /// The rule deciding which interfaces a function-typed value converts to
    /// (see [`Self::with_sam_rule`]).
    sam_rule: SamRule,
    /// Cached pure results of `check_subtype`, keyed by `(sub, sup, mode)`.
    /// Both top-level and nested results are cached whenever the frame did not
    /// consult an active `visited` pair or hit `MAX_SUBTYPE_DEPTH`. Clears on
    /// reaching `MAX_SUBTYPE_MEMO` so active comparisons on reused checkers
    /// stay memoized without unbounded growth.
    pub subtype_memo: FxHashMap<(Type<'db>, Type<'db>, u8), bool>,
    /// Cached pure results of `invariant_arg_compatible`, keyed by
    /// canonicalized unordered pair `(lo, hi, mode)`. Both top-level and
    /// nested non-cycle-dependent results are cached, and the map clears on
    /// reaching `MAX_SUBTYPE_MEMO` so active comparisons on reused checkers
    /// stay linear when comparing deeply nested generic types symmetrically.
    pub invariant_memo: FxHashMap<(Type<'db>, Type<'db>, u8), bool>,
    /// Whether the active subtyping recursion encountered a cycle or
    /// [`MAX_SUBTYPE_DEPTH`], preventing the current frame from memoizing its
    /// conservative result.
    hit_cycle_or_limit: bool,
    /// Step counter for `Self::invariant_arg_compatible` complexity tests.
    #[cfg(feature = "test-utils")]
    pub invariant_steps: usize,
}

impl<'db> SubtypeChecker<'db> {
    /// A checker for code of the compilation `view` names, which reads each
    /// library class from that compilation's copy (ADR-0620).
    pub fn new(db: &'db dyn Db, view: vlie_declaration_index::ClassViewKey<'db>) -> Self {
        Self {
            db,
            view,
            visited: FxHashSet::default(),
            rigid: std::sync::Arc::default(),
            lub_in_progress: Vec::new(),
            lub_memo: FxHashMap::default(),
            distinct_rigid: false,
            all_type_params_rigid: false,
            strict: false,
            flexible_platform: false,
            sam_rule: SamRule::Java,
            subtype_memo: FxHashMap::default(),
            invariant_memo: FxHashMap::default(),
            hit_cycle_or_limit: false,
            #[cfg(feature = "test-utils")]
            invariant_steps: 0,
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
        view: vlie_declaration_index::ClassViewKey<'db>,
        rigid: impl Into<std::sync::Arc<FxHashSet<vlie_salsa::TypeId<'db>>>>,
    ) -> Self {
        Self {
            db,
            view,
            visited: FxHashSet::default(),
            rigid: rigid.into(),
            lub_in_progress: Vec::new(),
            lub_memo: FxHashMap::default(),
            distinct_rigid: false,
            all_type_params_rigid: false,
            strict: false,
            flexible_platform: false,
            sam_rule: SamRule::Java,
            subtype_memo: FxHashMap::default(),
            invariant_memo: FxHashMap::default(),
            hit_cycle_or_limit: false,
            #[cfg(feature = "test-utils")]
            invariant_steps: 0,
        }
    }

    /// Pack the subtyping mode flags that affect [`Self::check_subtype`] and
    /// `Self::invariant_arg_compatible` into a memo-key tag.
    fn mode_bits(&self) -> u8 {
        u8::from(self.distinct_rigid)
            | (u8::from(self.all_type_params_rigid) << 1)
            | (u8::from(self.strict) << 2)
            | (u8::from(self.flexible_platform) << 3)
    }

    /// [`Self::with_rigid`] for types in which each type variable has one
    /// representation, so two rigid variables of different owners or
    /// indices are two types: `List<T>` is then no `List<U>` (JLS 4.10.2).
    /// A method body's types don't qualify yet: a local class's supertype
    /// clause reads an enclosing method's type variable as the enclosing
    /// class's one of that name.
    pub fn with_distinct_rigid(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        rigid: impl Into<std::sync::Arc<FxHashSet<vlie_salsa::TypeId<'db>>>>,
    ) -> Self {
        Self {
            distinct_rigid: true,
            ..Self::with_rigid(db, view, rigid)
        }
    }

    /// The view this checker reads library classes through.
    pub fn view(&self) -> vlie_declaration_index::ClassViewKey<'db> {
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

    /// Read a platform subtype at its lower, non-null bound, as Kotlin does
    /// for an extension receiver and in overload specificity. The ordinary
    /// subtype relation keeps platform-to-non-null coercion separate.
    pub fn with_flexible_platform(self) -> Self {
        Self {
            flexible_platform: true,
            ..self
        }
    }

    /// This checker converting a function-typed value to an interface by
    /// `rule`, that of the language the checked code is written in. A checker
    /// takes Java's rule (JLS 9.8) until it is given another.
    pub fn with_sam_rule(self, rule: SamRule) -> Self {
        Self {
            sam_rule: rule,
            ..self
        }
    }

    // ── Public API ────────────────────────────────────────────────────

    /// Whether a Kotlin override's parameter has the type of its inherited
    /// Java parameter. Read the Java type through the Kotlin view first so
    /// primitives, boxed platform types and arrays use their Kotlin types.
    /// A platform type permits either compatible nullability.
    pub fn kotlin_override_parameter_matches(
        &mut self,
        kotlin: Type<'db>,
        java: Type<'db>,
    ) -> bool {
        let kotlin = vlie_type_views::platform_reading::canonicalize_type_in_view(
            self.db, self.view, kotlin,
        );
        let java =
            vlie_type_views::platform_reading::canonicalize_type_in_view(self.db, self.view, java);
        self.invariant_arg_compatible(kotlin, java)
    }

    /// Returns `true` if `sub` is a subtype of `sup`.
    ///
    /// Checks the 13 rules in order, returning on the first match.
    pub fn is_subtype(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        vlie_inference_interface::counters::record_subtype_check();
        vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::Subtype, || {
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
    /// includes primitive widening, boxing/unboxing, raw type coercion,
    /// platform coercion, and SAM conversion.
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

        let mode = self.mode_bits();
        if let Some(&cached) = self.subtype_memo.get(&(sub, sup, mode)) {
            return cached;
        }

        // Depth cap + cycle detection: expanding contravariant recursive
        // generics can generate fresh `(sub, sup)` pairs without repeating.
        // Mark `hit_cycle_or_limit` so neither this frame nor its callers
        // memoize a depth- or cycle-dependent rejection.
        if self.visited.len() >= MAX_SUBTYPE_DEPTH || !self.visited.insert((sub, sup)) {
            self.hit_cycle_or_limit = true;
            return false;
        }

        let prev_cycle = self.hit_cycle_or_limit;
        self.hit_cycle_or_limit = false;
        let result = self.check_subtype_impl(sub, sup);
        let frame_hit_cycle = self.hit_cycle_or_limit;
        self.hit_cycle_or_limit = prev_cycle || frame_hit_cycle;

        // Clean up visited set on backtrack
        self.visited.remove(&(sub, sup));
        if !frame_hit_cycle {
            if self.subtype_memo.len() >= MAX_SUBTYPE_MEMO {
                self.subtype_memo.clear();
            }
            self.subtype_memo.insert((sub, sup, mode), result);
        }
        result
    }

    fn check_subtype_impl(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        let sub_kind = sub.kind(self.db);
        let sup_kind = sup.kind(self.db);
        // A flexible type's appropriate end determines subtyping, including
        // comparisons against rigid variables, captures, and bottom types.
        if let TypeKind::Flexible { lower, .. } = sub_kind {
            return self.check_subtype(*lower, sup);
        }
        if let TypeKind::Flexible { upper, .. } = sup_kind {
            return self.check_subtype(sub, *upper);
        }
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
            return sub_null.is_subtype_of(sup_null);
        }

        // Rule 3a: Kotlin bottom — a declared `Nothing` resolves to
        // `Applied{kotlin.Nothing}`, the same type `Never` is, so
        // `val i: Int = error("")` type-checks. `Nothing?` holds `null`.
        if sub.is_bare(self.db, WellKnownType::KotlinNothing) {
            return sub_null.is_subtype_of(sup_null);
        }

        // Rule 3b: a Kotlin integer constant is each integer type that holds
        // it, and otherwise what its default type is.
        if let TypeKind::IntegerLiteral(constant) = sub_kind {
            return self.check_integer_literal_subtype(*constant, sup);
        }

        // Rule 4: Top — T <: Object for all non-primitive reference types.
        // Deliberately not nullability-sensitive (that is Rule 5, below): a
        // `String?` is still an `Object` for the reference/primitive split.
        if sup.is_bare(self.db, WellKnownType::JavaLangObject) {
            // All reference types (Applied, Array, Function, TypeParam, Intersection,
            // Flexible, Never) are subtypes of Object. Primitives and Unit are not.
            if !matches!(sub_kind, TypeKind::Primitive(_) | TypeKind::Unit) {
                return true;
            }
        }

        // Rule 4b: Kotlin top — every Kotlin type is an `Any`: a class with no
        // declared supertype, a primitive (Kotlin's `Int` is a class), and
        // `Unit` alike. A source class's supertype chain need not reach the
        // `kotlin.Any` builtin at all, so without this `val x: Any = Foo()`
        // reported a type mismatch. Unlike Rule 4, nullability counts:
        // `String?` is an `Any?`, not an `Any`.
        // So is a type variable whose bounds hold null.
        let nullability_compatible = sub_null.is_subtype_of(sup_null)
            || (self.flexible_platform && sub_null == Nullability::Unknown);
        if sup.is_bare(self.db, WellKnownType::KotlinAny) {
            return nullability_compatible
                && (sub_null != Nullability::NotNull
                    || sup_null != Nullability::NotNull
                    || !vlie_type_hierarchy::kotlin_nullability::holds_null(
                        self.db, self.view, sub,
                    ));
        }

        // Rule 5: Nullability — check nullability compatibility
        if !nullability_compatible {
            return false;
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
                    (None, Some(b)) if a_base == b_base => !self.strict || !has_type_args(db, *b),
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
                is_one_of(self.db, *base, &ARRAY_INTERFACES)
            }

            // Rule 8b: captured type variables (JLS 4.10.2). A captured
            // variable reaches a supertype only through its upper bound, and
            // is reached only from its lower bound's subtypes: never vacuously,
            // the way an unbound declared type variable is, because a capture
            // stands for one unknown type. Null reached it through Rule 3.
            // A capture below another capture's lower bound lies below that
            // capture too, whichever its own upper bound reaches. The lower
            // bound of `CAP?` takes the null too: K2's `AbstractTypeChecker`
            // checks `Foo? <: Captured(in Foo)?` against `Foo?`.
            // The intersection is below each of its components, including
            // a capture with no lower bound. Conversely a captured value
            // reaches an intersection by satisfying every component.
            (TypeKind::Intersection(parts), TypeKind::Captured { .. }) => {
                self.check_captured_lower(sub, sup)
                    || self.check_intersection_subtype(sub, sub_null, parts, sup)
            }
            (TypeKind::Captured { .. }, TypeKind::Intersection(parts)) => {
                parts.iter().all(|part| self.check_subtype(sub, *part))
            }
            (TypeKind::Captured { upper, .. }, _) => {
                let upper = sub.captured_upper(self.db).unwrap_or(*upper);
                self.check_subtype(upper, sup) || self.check_captured_lower(sub, sup)
            }
            (_, TypeKind::Captured { .. }) => self.check_captured_lower(sub, sup),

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
                parts.iter().all(|part| self.check_subtype(sub, *part))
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
            ) => {
                (a_owner == b_owner && a_index == b_index)
                    || self.check_type_param_against(sub, sup)
                    || self.check_type_param_mirror(sub, sup)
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
            //
            // A Kotlin function type is a class type like any other, a
            // `Function1<A, B>`, so a value of one is a `T`.
            (TypeKind::Function { .. }, TypeKind::TypeParam { .. })
                if !vlie_type_views::kotlin_view::is_kotlin(self.view) =>
            {
                false
            }
            (_, TypeKind::TypeParam { .. }) => self.check_type_param_mirror(sub, sup),

            // Rule 10: Intersection — Intersection([A,B]) <: A, T <: Intersection iff T <: all.
            // The right-hand intersection decomposes first, so `A & B <: A & B`
            // asks `A & B <: A` and `A & B <: B` (JLS 4.10.2), each of which a
            // component of the left answers; read the other way round, a single
            // component had to reach the whole right-hand intersection.
            (TypeKind::Intersection(_), TypeKind::Intersection(parts)) => {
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
                self.check_intersection_subtype(sub, sub_null, parts, sup)
            }
            (_, TypeKind::Intersection(parts)) => {
                // T <: Intersection([A,B]) iff T <: every component
                parts.iter().all(|part| self.check_subtype(sub, *part))
            }

            // Rule 11: Function types — contravariant params, covariant return
            (TypeKind::Function { .. }, TypeKind::Function { .. }) => {
                self.check_function_subtype(sub_kind, sup_kind)
            }
            (TypeKind::Function { .. }, TypeKind::Applied { .. }) => {
                self.check_function_against_class(sub, sup)
            }
            (TypeKind::Applied { .. }, TypeKind::Function { .. }) => {
                self.check_class_against_function(sub, sup)
            }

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
            && !vlie_hir_queries::class_type_params(self.db, self.view, a_base).is_empty();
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
            || vlie_declaration_types::same_mapped_type(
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
                if *base == b_base || vlie_declaration_types::same_mapped_type(self.db,self.view.target_platform(self.db), *base, b_base))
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
            || vlie_declaration_types::same_mapped_type(
                self.db,
                self.view.target_platform(self.db),
                a_base,
                b_base,
            )
        {
            return source_is_raw
                || self.check_type_args_compatible(a_base, b_base, a_args, b_args);
        }

        // Walk the supertype chain of A. A `?` keeps its parameter's declared
        // bound on the way up, as capture gives it (JLS 5.1.10): with
        // `interface Parameters<T extends Description> extends List<T>`, a
        // `Parameters<?>` is a `List<? extends Description>`, where projecting
        // the bare `?` would leave a `List<?>`.
        let a_args = self
            .stars_with_declared_bounds(a_base, a_args)
            .unwrap_or_else(|| Box::from(a_args));
        let a_ty = Type::new(
            self.db,
            TypeKind::Applied {
                base: a_base,
                args: a_args,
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
                    || vlie_declaration_types::same_mapped_type(
                        self.db,
                        self.view.target_platform(self.db),
                        *base,
                        b_base,
                    ))
                && (source_is_raw || self.check_type_args_compatible(*base, b_base, args, b_args))
            {
                return true;
            }
        }

        self.is_java_interface_of_builtin(a_base, &chain, b_base)
    }

    /// Whether `target` is `java.io.Serializable` or `Cloneable` and the
    /// Kotlin class `class`, or one of its `supertypes`, is a builtin whose
    /// JVM class implements it: `String` and every array are `Serializable`,
    /// and an array is `Cloneable` too.
    fn is_java_interface_of_builtin(
        &self,
        class: TypeId<'db>,
        supertypes: &[Type<'db>],
        target: TypeId<'db>,
    ) -> bool {
        // Most classes are neither interface, which one comparison shows.
        if !is_one_of(self.db, target, &ARRAY_INTERFACES) {
            return false;
        }
        std::iter::once(class)
            .chain(supertypes.iter().filter_map(|ty| match ty.kind(self.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            }))
            .any(|class| {
                let interfaces = undeclared_jvm_interfaces(self.db, self.view, class);
                is_one_of(self.db, target, interfaces)
            })
    }

    /// Check that type arguments are compatible per variance rules.
    ///
    /// `base` is the subtype's class and `sup_base` the supertype's: the same
    /// class, or the two classes of a JVM mapped-type pair. Each side's
    /// use-site argument is first promoted by the declared variance of
    /// [`variance_owner`]'s class ([`promote_by_declared_variance`]) so that,
    /// e.g., `Producer<Cat> <: Producer<Animal>` holds for
    /// `class Producer<out T>` even though both arguments are written
    /// invariantly, and `MutableList<Cat> <: List<Animal>` holds under
    /// `List<out E>`.
    fn check_type_args_compatible(
        &mut self,
        base: TypeId<'db>,
        sup_base: TypeId<'db>,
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

        let platform = self.view.target_platform(self.db);
        let declared = vlie_hir_queries::class_type_params(
            self.db,
            self.view,
            variance_owner(self.db, platform, base, sup_base),
        );
        sub_args.iter().zip(sup_args.iter()).enumerate().all(|(i, (sub_raw, sup_raw))| {
            let decl_variance = declared.get(i).map(|tp| tp.variance);
            let sub_owned = promote_by_declared_variance(decl_variance, sub_raw);
            let sup_owned = promote_by_declared_variance(decl_variance, sup_raw);
            let sub = &sub_owned;
            let sup = &sup_owned;
            // A Kotlin `in Nothing` projection has the least possible lower
            // bound: every type argument, including an out or star projection,
            // supplies at least that bound.
            if vlie_type_views::kotlin_view::is_kotlin(self.view)
                && matches!(sup, TypeArg::Contravariant(ty) if ty.is_nothing(self.db))
            {
                return true;
            }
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
                // bottom type, so `Class<?>` is no `Class<Class<?>>`.
                (TypeArg::Star, TypeArg::Invariant(_) | TypeArg::Contravariant(_)) => false,
                // `?` contains every argument (JLS 4.5.1).
                (_, TypeArg::Star) => true,

                // A `? extends A` or `? super A` captures to a fresh type
                // variable too, which equals no type (JLS 4.10.2, 5.1.10), so
                // `List<? extends Integer>` is no `List<Number>`.
                (TypeArg::Covariant(_) | TypeArg::Contravariant(_), TypeArg::Invariant(_)) => false,
                // Mixed bounds (JLS 4.5.1): `? super A` is contained only by
                // `? extends Object` / `out Any?` (or a bound satisfied by the
                // parameter's declared upper bound), and `? extends A` by no
                // `? super B`.
                (TypeArg::Contravariant(_), TypeArg::Covariant(b)) => {
                    b.is_bare(self.db, WellKnownType::JavaLangObject)
                        || (b.is_bare(self.db, WellKnownType::KotlinAny)
                            && b.nullability(self.db) == Nullability::Nullable)
                        || (!matches!(base.origin_ref(self.db), vlie_salsa::DeclOrigin::Error)
                            && self.star_within_upper_bound(base, i, *b))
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
    /// Returns `None` when no `Star` is rewritten, avoiding allocation on the
    /// common path.
    fn stars_with_declared_bounds(
        &mut self,
        base: TypeId<'db>,
        args: &[TypeArg<'db>],
    ) -> Option<Box<[TypeArg<'db>]>> {
        if !args.iter().any(|a| matches!(a, TypeArg::Star))
            || !matches!(
                base.origin_ref(self.db),
                vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
            )
        {
            return None;
        }
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, base);
        let mut rewritten: Option<Vec<TypeArg<'db>>> = None;
        for (index, arg) in args.iter().enumerate() {
            if matches!(arg, TypeArg::Star)
                && decl.type_param_bound_vars(self.db, index).is_empty()
                && let [bound] = decl.type_param_bounds(self.db, index).as_ref()
                && vlie_hir_queries::class_type_params(self.db, self.view, *bound).is_empty()
            {
                let vec = rewritten.get_or_insert_with(|| args.to_vec());
                vec[index] = TypeArg::Covariant(Type::new(
                    self.db,
                    TypeKind::Applied {
                        base: *bound,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                ));
            }
        }
        rewritten.map(Vec::into_boxed_slice)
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
    /// that does not resolve, and an unavailable declaration are accepted.
    /// A modeled Kotlin builtin supplies its own type parameters and
    /// explicit bounds, including the recursive bound of `Enum<E>`.
    pub fn star_within_upper_bound(
        &mut self,
        base: TypeId<'db>,
        index: usize,
        sup: Type<'db>,
    ) -> bool {
        let mut work = vec![sup];
        let mut steps = 0usize;
        while let Some(current) = work.pop() {
            steps += 1;
            if steps > MAX_SUBTYPE_DEPTH {
                return false;
            }
            if self.is_rigid_var(current) {
                return false;
            }
            match current.kind(self.db) {
                TypeKind::Flexible { upper, .. } => work.push(*upper),
                TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
                // Only the bottom type is below it, and no declared bound is.
                TypeKind::Never => return false,
                TypeKind::Captured { .. } => match captured_lower(self.db, current) {
                    Some(lower) => work.push(lower),
                    None => return false,
                },
                TypeKind::Applied { base: sup_base, .. }
                    if !self.star_within_applied_upper_bound(base, index, current, *sup_base) =>
                {
                    return false;
                }
                TypeKind::Array(_)
                | TypeKind::Function { .. }
                | TypeKind::Primitive(_)
                | TypeKind::Unit
                | TypeKind::IntegerLiteral(_)
                    if !self.star_within_non_applied_upper_bound(base, index, current) =>
                {
                    return false;
                }
                _ => {}
            }
        }
        true
    }

    fn star_within_applied_upper_bound(
        &mut self,
        base: TypeId<'db>,
        index: usize,
        sup: Type<'db>,
        sup_base: TypeId<'db>,
    ) -> bool {
        if sup.is_bare(self.db, WellKnownType::JavaLangObject)
            || (sup.is_bare(self.db, WellKnownType::KotlinAny)
                && (!vlie_type_views::kotlin_view::is_kotlin(self.view)
                    || sup.nullability(self.db) == Nullability::Nullable))
        {
            return true;
        }
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, base);
        let type_params = decl.type_params(self.db);
        let Some(declared) = type_params.get(index) else {
            return true;
        };
        if !decl.type_param_bound_vars(self.db, index).is_empty() {
            return true;
        }
        if sup.is_bare(self.db, WellKnownType::KotlinAny)
            && vlie_type_views::kotlin_view::is_kotlin(self.view)
            && sup.nullability(self.db) != Nullability::Nullable
            && let Ok(idx) = u16::try_from(index)
            && let Some(bound_types) = vlie_type_hierarchy::declared_bounds::declared_bound_types(
                self.db, self.view, base, idx,
            )
            && !bound_types.is_empty()
        {
            return bound_types
                .iter()
                .any(|&bound| self.check_subtype(bound, sup));
        }
        let bounds = decl.type_param_bounds(self.db, index);
        if bounds.is_empty() {
            // No declared bound means `Object` or `Any?`, neither of which
            // reaches a narrower class. An unresolved bound proves nothing.
            return !declared.bounds.is_empty();
        }
        bounds
            .iter()
            .any(|bound| self.check_nominal_subtype(*bound, &[], None, sup_base, &[]))
    }

    fn star_within_non_applied_upper_bound(
        &mut self,
        base: TypeId<'db>,
        index: usize,
        sup: Type<'db>,
    ) -> bool {
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, base);
        let type_params = decl.type_params(self.db);
        let Some(declared) = type_params.get(index) else {
            return true;
        };
        if !decl.type_param_bound_vars(self.db, index).is_empty() {
            return true;
        }
        if declared.bounds.is_empty() {
            return false;
        }
        if let Ok(idx) = u16::try_from(index)
            && let Some(bound_types) =
                vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                    self.db, self.view, base, idx,
                )
            && !bound_types.is_empty()
        {
            return bound_types.iter().any(|&bound| {
                !matches!(bound.kind(self.db), TypeKind::Error) && self.check_subtype(bound, sup)
            });
        }
        let bounds = decl.type_param_bounds(self.db, index);
        if bounds.is_empty() {
            return true;
        }
        bounds.iter().any(|&bound| {
            let bound_ty = Type::new(
                self.db,
                TypeKind::Applied {
                    base: bound,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            self.check_subtype(bound_ty, sup)
        })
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
    /// system and never `Unknown`) is unaffected. Kotlin gives the leeway to
    /// the platform components alone: a `(Mutable)List<String?>!` is no
    /// `List<String>`, as an argument just as by itself.
    fn bounded_arg_subtype(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        if self.check_subtype(sub, sup) {
            return true;
        }
        if !sub.contains_platform_nullability(self.db)
            && !sup.contains_platform_nullability(self.db)
        {
            return false;
        }
        if vlie_type_views::kotlin_view::is_kotlin(self.view) {
            let outer = std::mem::replace(&mut self.flexible_platform, true);
            let compatible = self.check_subtype(sub, sup);
            self.flexible_platform = outer;
            return compatible;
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
    /// A Kotlin type and the JVM class it maps to are one declaration here, as
    /// they are for [`Self::check_subtype`]: Java's `Map<String, List<String>>`
    /// is a `MutableMap<String, List<String>>` and a `MutableMap<String,
    /// MutableList<String>>`.
    ///
    /// The rigid-variable guard applies at every invariant position, including
    /// array elements.
    /// Unresolved markers retain the applicability leniency, including its
    /// indifference to nullability.
    fn invariant_arg_compatible(&mut self, a: Type<'db>, b: Type<'db>) -> bool {
        #[cfg(feature = "test-utils")]
        {
            self.invariant_steps += 1;
        }
        if a == b {
            return true;
        }
        let mode = self.mode_bits();
        let (lo, hi) = canonical_type_pair(a, b);
        if let Some(&cached) = self.invariant_memo.get(&(lo, hi, mode)) {
            return cached;
        }
        let prev_cycle = self.hit_cycle_or_limit;
        self.hit_cycle_or_limit = false;
        let result = self.invariant_arg_compatible_impl(a, b);
        let frame_hit_cycle = self.hit_cycle_or_limit;
        self.hit_cycle_or_limit = prev_cycle || frame_hit_cycle;
        if !frame_hit_cycle {
            if self.invariant_memo.len() >= MAX_SUBTYPE_MEMO {
                self.invariant_memo.clear();
            }
            self.invariant_memo.insert((lo, hi, mode), result);
        }
        result
    }

    fn invariant_arg_compatible_impl(&mut self, a: Type<'db>, b: Type<'db>) -> bool {
        // A rigid type variable names one unknown type and cannot equal a
        // concrete type: `List<T>` is no `List<String[]>` (JLS 4.10.2).
        // Under `distinct_rigid`, `List<T>` is no `List<U>` either. Check
        // before unresolved-marker absorption at every recursive level.
        if (self.is_rigid_var(a) && self.rigid_mismatch(b)
            || self.is_rigid_var(b) && self.rigid_mismatch(a))
            && !self.same_type_variable(a, b)
        {
            return false;
        }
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
        // A flexible type `(L..U)` fits an invariant position alongside `B`
        // when `L <: B <: U` (symmetric when `B` is flexible, because
        // `check_subtype` unpacks flexible bounds on both sides).
        if matches!(a_kind, TypeKind::Flexible { .. })
            || matches!(b_kind, TypeKind::Flexible { .. })
        {
            return self.check_subtype(a, b) && self.check_subtype(b, a);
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
            && vlie_declaration_types::same_mapped_type(
                self.db,
                self.view.target_platform(self.db),
                *a_base,
                *b_base,
            )
        {
            let kotlin_raw_matches_star = !self.strict
                && vlie_type_views::kotlin_view::is_kotlin(self.view)
                && ((a_args.is_empty()
                    && !b_args.is_empty()
                    && b_args.iter().all(|arg| matches!(arg, TypeArg::Star)))
                    || (b_args.is_empty()
                        && !a_args.is_empty()
                        && a_args.iter().all(|arg| matches!(arg, TypeArg::Star))));
            if a_args.is_empty() == b_args.is_empty() || kotlin_raw_matches_star {
                // A member class of a generic class is the same type only under
                // the same enclosing type (JLS 4.8, 4.10.2): `Outer<T>.Inner`
                // named in a body and in a signature is one type. A side naming
                // no enclosing type is raw there, as `check_subtype` reads it.
                let outers_equal = match (a_outer, b_outer) {
                    (Some(a), Some(b)) => self.invariant_arg_compatible(*a, *b),
                    (Some(o), None) | (None, Some(o)) if self.strict => !has_type_args(self.db, *o),
                    _ => true,
                };
                return outers_equal
                    && (a_args.is_empty()
                        || b_args.is_empty()
                        || (self.check_type_args_compatible(*a_base, *b_base, a_args, b_args)
                            && self.check_type_args_compatible(*b_base, *a_base, b_args, a_args)));
            }
        }
        if let (TypeKind::Array(a_elem), TypeKind::Array(b_elem)) = (&a_kind, &b_kind) {
            return self.invariant_arg_compatible(*a_elem, *b_elem);
        }
        // Kotlin's `(String) -> Int` is the class `Function1<String, Int>`,
        // whichever way either side writes it.
        if (matches!(a_kind, TypeKind::Function { .. })
            || matches!(b_kind, TypeKind::Function { .. }))
            && vlie_type_views::kotlin_view::is_kotlin(self.view)
        {
            let class = |ty: Type<'db>| functions::function_class(self.db, self.view, ty);
            let (a_class, b_class) = (class(a), class(b));
            return (a_class.is_some() || b_class.is_some())
                && self.invariant_arg_compatible(a_class.unwrap_or(a), b_class.unwrap_or(b));
        }
        a_kind == b_kind
    }

    /// Whether `t` is a type variable that is rigid where the check is made.
    fn is_rigid_var(&self, t: Type<'db>) -> bool {
        matches!(
            t.kind(self.db),
            TypeKind::TypeParam { owner, .. }
                if self.all_type_params_rigid || self.rigid.contains(owner)
        )
    }

    /// Whether `t` can mismatch a rigid variable in an invariant position.
    /// Concrete types and captures cannot equal a rigid variable. Under
    /// `distinct_rigid`, a rigid variable must also have the same identity.
    fn rigid_mismatch(&self, t: Type<'db>) -> bool {
        !matches!(
            t.kind(self.db),
            TypeKind::Error | TypeKind::InferVar { .. } | TypeKind::TypeParam { .. }
        ) || self.distinct_rigid && self.is_rigid_var(t)
    }

    /// Whether `a` and `b` are the same type variable. A platform variable
    /// also matches its definitely non-null occurrence, including in an
    /// invariant signature position.
    fn same_type_variable(&self, a: Type<'db>, b: Type<'db>) -> bool {
        let db = self.db;
        let variable = |ty: Type<'db>, other: Type<'db>| {
            if other.nullability(db) == Nullability::Unknown
                && let TypeKind::Intersection(parts) = ty.kind(db)
                && let [variable, any] = parts.as_ref()
                && any.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
            {
                *variable
            } else {
                ty
            }
        };
        let (a, b) = (variable(a, b), variable(b, a));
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
        // upper bounds `B` is: `T <: B <: sup` (JLS 4.10.2). Read the written
        // bounds with their arguments and nullability first so parameterized
        // bounds (`T extends List<String>`) do not widen to raw `List`, and
        // Kotlin nullable bounds (`T : Animal?`) do not strip to non-null.
        // Fall back to erased bound classes / siblings only when the written
        // declaration cannot be read.
        let db = self.db;
        let is_kotlin = vlie_type_views::kotlin_view::is_kotlin(self.view);
        let normalize_bound = |bound: Type<'db>| {
            let null = bound.nullability(db);
            let strip = if is_kotlin {
                null == Nullability::Unknown
            } else {
                null != Nullability::NotNull
            };
            if strip
                && !matches!(
                    bound.kind(db),
                    TypeKind::Error
                        | TypeKind::Unit
                        | TypeKind::Primitive(_)
                        | TypeKind::IntegerLiteral(_)
                )
            {
                Type::new(db, bound.kind(db).clone(), Nullability::NotNull)
            } else {
                bound
            }
        };
        if let Some(written) = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
            self.db, self.view, *owner, *index,
        ) {
            for bound in written {
                let matched = match bound.kind(self.db) {
                    TypeKind::Error => false,
                    TypeKind::Intersection(parts) => parts.iter().any(|&part| {
                        !matches!(part.kind(self.db), TypeKind::Error)
                            && self.check_subtype(normalize_bound(part), sup)
                    }),
                    _ => self.check_subtype(normalize_bound(bound), sup),
                };
                if matched {
                    return true;
                }
            }
        } else {
            let bounds = vlie_type_hierarchy::declared_bounds::type_param_bound_classes(
                self.db, self.view, *owner, *index,
            );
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
            let var_bounds = vlie_type_hierarchy::declared_bounds::type_param_bound_siblings(
                self.db, self.view, *owner, *index,
            );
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
        }
        // A bound that leads back into itself is an error at the variable's
        // declaration and unknown here, so no use of the variable is a
        // mismatch.
        vlie_type_hierarchy::declared_bounds::bound_is_cyclic(self.db, self.view, *owner, *index)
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
        if self.all_type_params_rigid || self.rigid.contains(owner) {
            return match sub.kind(self.db) {
                TypeKind::Never | TypeKind::Error => true,
                // The variable itself, whatever nullness either side spells,
                // which Rule 5 has already compared.
                TypeKind::TypeParam {
                    owner: sub_owner,
                    index: sub_index,
                } => sub_owner == owner && sub_index == index,
                TypeKind::Intersection(parts) => {
                    self.check_intersection_subtype(sub, sub.nullability(self.db), parts, sup)
                }
                _ => false,
            };
        }
        let bounds = vlie_type_hierarchy::declared_bounds::type_param_bound_classes(
            self.db, self.view, *owner, *index,
        );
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

    /// Whether `sub` lies below the lower bound of the captured type `sup`.
    fn check_captured_lower(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        captured_lower(self.db, sup).is_some_and(|lower| self.check_subtype(sub, lower))
    }

    /// Checks `Intersection(parts) <: sup`.
    ///
    /// In Kotlin, an intersection that does not hold null (because at least
    /// one component is non-null, e.g. `I1? & I2`, `T & Any`, or
    /// `CAP(out String?) & Any`) cannot be null, so each nullable component,
    /// type parameter with nullable bounds, or captured component with a
    /// nullable upper bound also satisfies its non-null counterpart.
    fn check_intersection_subtype(
        &mut self,
        sub: Type<'db>,
        sub_null: Nullability,
        parts: &[Type<'db>],
        sup: Type<'db>,
    ) -> bool {
        let non_null_kotlin = vlie_type_views::kotlin_view::is_kotlin(self.view)
            && sub_null == Nullability::NotNull
            && !vlie_type_hierarchy::kotlin_nullability::holds_null(self.db, self.view, sub);
        parts.iter().any(|part| {
            let effective = if non_null_kotlin && part.nullability(self.db) == Nullability::Nullable
            {
                part.with_top_nullability(self.db, Nullability::NotNull)
            } else {
                *part
            };
            if self.check_subtype(effective, sup) {
                return true;
            }
            if non_null_kotlin && let TypeKind::Captured { upper, .. } = effective.kind(self.db) {
                let upper = effective.captured_upper(self.db).unwrap_or(*upper);
                let non_null_upper =
                    vlie_type_hierarchy::kotlin_nullability::non_null(self.db, self.view, upper);
                if non_null_upper != upper && self.check_subtype(non_null_upper, sup) {
                    return true;
                }
            }
            if non_null_kotlin
                && let TypeKind::TypeParam { owner, index } = effective.kind(self.db)
                && self.check_non_null_type_param_bounds(*owner, *index, sup)
            {
                return true;
            }
            false
        })
    }

    /// Checks whether any upper bound of `TypeParam { owner, index }`, made
    /// definitely non-null in Kotlin, is a subtype of `sup`. Used when the
    /// type parameter appears inside a non-null Kotlin intersection (`T & Any`).
    fn check_non_null_type_param_bounds(
        &mut self,
        owner: TypeId<'db>,
        index: u16,
        sup: Type<'db>,
    ) -> bool {
        let check_bound = |checker: &mut Self, bound: Type<'db>| {
            if matches!(bound.kind(checker.db), TypeKind::Error) {
                return false;
            }
            let non_null_bound =
                vlie_type_hierarchy::kotlin_nullability::non_null(checker.db, checker.view, bound);
            non_null_bound != bound && checker.check_subtype(non_null_bound, sup)
        };
        if let Some(written) = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
            self.db, self.view, owner, index,
        ) {
            for bound in written {
                let matched = match bound.kind(self.db) {
                    TypeKind::Intersection(bound_parts) => {
                        bound_parts.iter().any(|&part| check_bound(self, part))
                    }
                    _ => check_bound(self, bound),
                };
                if matched {
                    return true;
                }
            }
            return false;
        }
        let siblings = vlie_type_hierarchy::declared_bounds::type_param_bound_siblings(
            self.db, self.view, owner, index,
        );
        siblings.iter().any(|&var_index| {
            let bound_ty = Type::new(
                self.db,
                TypeKind::TypeParam {
                    owner,
                    index: var_index,
                },
                Nullability::NotNull,
            );
            check_bound(self, bound_ty)
        })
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

        // A type variable unboxes through its upper bounds, including
        // a bound that is another type variable (JLS 5.1.8).
        if let TypeKind::Primitive(target_primitive) = tgt_kind
            && matches!(src_kind, TypeKind::TypeParam { .. })
            && PrimitiveType::ALL.iter().any(|&primitive| {
                if primitive != *target_primitive
                    && !can_widen_primitive(primitive, *target_primitive)
                {
                    return false;
                }
                let boxed = boxed_type(primitive, self.db, self.view);
                !boxed.has_error(self.db)
                    && self.check_subtype(
                        source.with_nullability_stripped(self.db),
                        boxed.with_nullability_stripped(self.db),
                    )
            })
        {
            return true;
        }

        // 4 + 4a. Unboxing (JLS §5.1.8) optionally followed by widening
        // primitive conversion (JLS §5.3): e.g. `Integer` → `int` or `long`.
        // The source's nullability determines whether NPE is possible.
        if let TypeKind::Primitive(tgt_p) = &tgt_kind
            && let TypeKind::Applied { base, .. } = &src_kind
            && let Some(src_p) = crate::castability::boxed_primitive_of(self.db, *base)
            && (src_p == *tgt_p || can_widen_primitive(src_p, *tgt_p))
        {
            return true;
        }

        // 5. Platform coercion: Unknown(T) → NotNull(T) (warn: possible NPE),
        // including nested platform components in Kotlin (such as
        // `(Context) -> String!` assigned to `(Context) -> String` or
        // `() -> Map<String!, String!>!` assigned to `() -> Map<String, String>`).
        // Java's null type is `Never` with the platform nullability, which is
        // its identity rather than a platform reading: read as not-null, it
        // would become Kotlin's `Nothing` and convert to a primitive, which
        // `null` never does (JLS 5.2), so `f(null)` would meet `f(boolean)`.
        if vlie_type_views::kotlin_view::is_kotlin(self.view)
            && !self.flexible_platform
            && !matches!(src_kind, TypeKind::Never)
        {
            let prev = self.flexible_platform;
            self.flexible_platform = true;
            let ok = self.check_subtype(source, target);
            self.flexible_platform = prev;
            if ok {
                return true;
            }
        }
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

        // 7. SAM conversion: Function value (`TypeKind::Function`, or in
        // Kotlin a `FunctionN` / `KFunctionN` applied type) → functional
        // interface (structural). In Kotlin, a `kotlin.FunctionN` class is the
        // function type itself (compared by subtyping); in Java, `FunctionN` is
        // a normal functional interface that Java lambdas SAM-convert to.
        let src_fn = match &src_kind {
            TypeKind::Function {
                receiver,
                params,
                suspend,
                ..
            } => Some((usize::from(receiver.is_some()) + params.len(), *suspend)),
            TypeKind::Applied { .. } | TypeKind::TypeParam { .. }
                if vlie_type_views::kotlin_view::is_kotlin(self.view) =>
            {
                functions::function_value_signature_in_view(self.db, self.view, source, true)
                    .map(|(params, _, suspend)| (params.len(), suspend))
            }
            _ => None,
        };
        if let Some((arity, src_suspend)) = src_fn
            && let TypeKind::Applied { base, .. } = &tgt_kind
            && !((self.sam_rule.is_kotlin() || vlie_type_views::kotlin_view::is_kotlin(self.view))
                && is_kotlin_function_class(self.db, *base))
        {
            // A method-reference/lambda value's own concrete parameter count
            // must match the target SAM's single abstract method, and a
            // `suspend` function cannot SAM-convert to a non-suspend SAM.
            match crate::functional::sam_target(self.db, self.view, *base, self.sam_rule) {
                SamTarget::Known {
                    arity: known,
                    suspend: tgt_suspend,
                } if known == arity && (!src_suspend || tgt_suspend) => return true,
                SamTarget::Unknown if !src_suspend || self.sam_rule.is_kotlin() => {
                    return true;
                }
                _ => {}
            }
        }

        false
    }
}

/// How a functional interface's abstract method descriptor types are adapted
/// for a target application `owner<args>` (JLS 9.9, 4.8).
///
/// Shared between inference's functional-interface descriptor extraction and
/// lowering-fact SAM coercion verification so raw erasure and wildcard bound
/// handling never diverge.
pub struct SamDescriptorAdaptation<'db> {
    owner: TypeId<'db>,
    outer: Option<Type<'db>>,
    is_raw: bool,
    owner_args: Vec<Type<'db>>,
}

impl<'db> SamDescriptorAdaptation<'db> {
    /// Prepare descriptor adaptation for functional interface `owner` applied
    /// to `args` with enclosing type `outer`.
    pub fn new(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        owner: TypeId<'db>,
        args: &[TypeArg<'db>],
        outer: Option<Type<'db>>,
    ) -> Option<Self> {
        let is_raw =
            args.is_empty() && !vlie_hir_queries::class_type_params(db, view, owner).is_empty();
        // For a raw functional interface (JLS 9.9, 4.8), the function type is
        // the erasure of the declared method signature (erasing both class
        // type parameters and parameterized types such as `Iterator<T>` ->
        // `Iterator`). Otherwise, a wildcard argument stands for its bound in
        // the function type; an unbounded one for its type parameter's
        // declared bound, or `Object` where that bound names the interface's
        // own type parameters (JLS 9.9): `(Listener<?>) (message, session) ->
        // ...` for `Listener<M extends Message>` takes `message` as a
        // `Message`.
        let owner_args = if is_raw {
            Vec::new()
        } else {
            args.iter()
                .enumerate()
                .map(|(index, a)| match a {
                    TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                        Some(*t)
                    }
                    TypeArg::Star => Some(unbounded_wildcard_parameter(
                        db,
                        view,
                        owner,
                        u16::try_from(index).ok()?,
                    )),
                })
                .collect::<Option<Vec<_>>>()?
        };
        Some(Self {
            owner,
            outer,
            is_raw,
            owner_args,
        })
    }

    /// Whether the target functional interface is raw.
    pub fn is_raw(&self) -> bool {
        self.is_raw
    }

    /// Adapt one descriptor type (parameter, receiver, return, or thrown type)
    /// to the target functional interface application.
    pub fn adapt(
        &self,
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        if self.is_raw {
            erase_sam_descriptor_type(db, view, ty, 0)
        } else {
            let ty = vlie_type_hierarchy::type_resolve::substitute_enclosing(db, self.outer, ty);
            vlie_type_hierarchy::type_resolve::substitute_owner_type_params(
                db,
                self.owner,
                ty,
                &self.owner_args,
                Some(Type::new_error(db)),
            )
        }
    }
}

/// The type an unbounded wildcard argument of `owner`'s `index`-th type
/// parameter stands for in a function type (JLS 9.9): the parameter's
/// declared bound, or `Object` / `Any` when it has none, is itself `Error`,
/// or names a type parameter. Partially resolved bounds such as
/// `List<Missing>` are preserved.
pub fn unbounded_wildcard_parameter<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Type<'db> {
    let bounds = sam_type_param_bound_types(db, view, owner, index);
    match bounds.as_slice() {
        [bound] if !matches!(bound.kind(db), TypeKind::Error) && !bound.has_type_param(db) => {
            *bound
        }
        _ => vlie_type_views::kotlin_view::top_class(db, view),
    }
}

fn sam_type_param_bound_types<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    if !matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error) {
        if let Some(types) =
            vlie_type_hierarchy::declared_bounds::declared_bound_types(db, view, owner, index)
        {
            return types;
        }
        return vlie_type_hierarchy::declared_bounds::type_param_bound_classes(
            db, view, owner, index,
        )
        .iter()
        .map(|&base| {
            Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        })
        .collect();
    }
    Vec::new()
}

fn erase_sam_descriptor_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    depth: u8,
) -> Type<'db> {
    const MAX_BOUND_CHAIN: u8 = 32;
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            supertypes::erased_class_type(db, view, *base, ty.nullability(db))
        }
        TypeKind::Array(elem) if depth < MAX_BOUND_CHAIN => Type::new(
            db,
            TypeKind::Array(erase_sam_descriptor_type(db, view, *elem, depth + 1)),
            ty.nullability(db),
        ),
        TypeKind::TypeParam { owner, index } => {
            let bound = vlie_type_hierarchy::declared_bounds::leftmost_declared_bound(
                db, view, *owner, *index,
            )
            .or_else(|| {
                sam_type_param_bound_types(db, view, *owner, *index)
                    .first()
                    .copied()
            })
            .filter(|_| depth < MAX_BOUND_CHAIN);
            let erased = match bound {
                Some(bound) => erase_sam_descriptor_type(db, view, bound, depth + 1),
                None => vlie_type_views::kotlin_view::top_class(db, view),
            };
            erased.with_top_nullability(db, ty.nullability(db))
        }
        TypeKind::Captured { upper, .. } => {
            if depth < MAX_BOUND_CHAIN {
                let upper = ty.captured_upper(db).unwrap_or(*upper);
                erase_sam_descriptor_type(db, view, upper, depth + 1)
            } else {
                vlie_type_views::kotlin_view::top_class(db, view)
                    .with_top_nullability(db, ty.nullability(db))
            }
        }
        TypeKind::Intersection(parts) => {
            if depth < MAX_BOUND_CHAIN {
                match parts.first() {
                    Some(first) => erase_sam_descriptor_type(db, view, *first, depth + 1),
                    None => vlie_type_views::kotlin_view::top_class(db, view),
                }
            } else {
                vlie_type_views::kotlin_view::top_class(db, view)
                    .with_top_nullability(db, ty.nullability(db))
            }
        }
        TypeKind::Flexible { lower, .. } => {
            if depth < MAX_BOUND_CHAIN {
                erase_sam_descriptor_type(db, view, *lower, depth + 1)
            } else {
                vlie_type_views::kotlin_view::top_class(db, view)
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } if depth < MAX_BOUND_CHAIN => {
            if let Some(class) = function_class(db, view, ty) {
                erase_sam_descriptor_type(db, view, class, depth + 1)
            } else {
                Type::new(
                    db,
                    TypeKind::Function {
                        receiver: receiver
                            .map(|r| erase_sam_descriptor_type(db, view, r, depth + 1)),
                        params: params
                            .iter()
                            .map(|p| erase_sam_descriptor_type(db, view, *p, depth + 1))
                            .collect(),
                        ret: erase_sam_descriptor_type(db, view, *ret, depth + 1),
                        suspend: *suspend,
                    },
                    ty.nullability(db),
                )
            }
        }
        _ => ty,
    }
}
