// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR type inference result and compact immutable side tables (ADR-0774).

use vlie_common::Diagnostic;
use vlie_types::{Type, TypeKind};

use crate::{
    BindingId, DefId, ExprId, FunctionLoc, InnerClass, ParameterlessLambda, PatId, ScopeIdx,
};

/// A copyable integer-backed key usable in [`SparseMap`] and [`SparseSet`].
pub trait SparseKey: Copy + Eq {
    /// Returns the sortable 32-bit key representation.
    fn key_u32(self) -> u32;
}

impl<T> SparseKey for la_arena::Idx<T> {
    #[inline]
    fn key_u32(self) -> u32 {
        self.into_raw().into_u32()
    }
}

impl SparseKey for u32 {
    #[inline]
    fn key_u32(self) -> u32 {
        self
    }
}

/// Exact-fit, sorted key-value slice keyed by [`SparseKey`].
///
/// Replaces dense `ArenaMap<ExprId, Option<V>>` vectors and `FxHashMap`s on
/// long-lived `InferenceResult` memos: occupies 16 bytes inline, allocates
/// zero bytes when empty, stores no `None` slots, and has deterministic
/// `PartialEq` for Salsa backdating.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SparseMap<K, V> {
    entries: Box<[(K, V)]>,
}

impl<K, V> Default for SparseMap<K, V> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<K, V> SparseMap<K, V> {
    /// Returns an empty map with no heap allocation.
    #[inline]
    pub fn empty() -> Self {
        Self {
            entries: Box::new([]),
        }
    }

    /// Returns the number of stored entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the map holds no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over all `(key, value)` pairs in ascending key order.
    #[inline]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (K, &V)>
    where
        K: Copy,
    {
        self.entries.iter().map(|(k, v)| (*k, v))
    }

    /// Iterates over all stored values in ascending key order.
    #[inline]
    pub fn values(&self) -> impl ExactSizeIterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }

    /// Returns the underlying sorted `(key, value)` slice.
    #[inline]
    pub fn as_slice(&self) -> &[(K, V)] {
        &self.entries
    }
}

impl<K: SparseKey, V> SparseMap<K, V> {
    /// Builds a sorted, deduplicated map (keeping the last value for duplicate
    /// keys) from an arbitrary vector of entries.
    pub fn from_entries(mut entries: Vec<(K, V)>) -> Self {
        if entries.is_empty() {
            return Self::empty();
        }
        entries.sort_by_key(|(k, _)| k.key_u32());
        let mut write = 0;
        for read in 0..entries.len() {
            if write > 0 && entries[write - 1].0.key_u32() == entries[read].0.key_u32() {
                entries.swap(write - 1, read);
            } else {
                if write != read {
                    entries.swap(write, read);
                }
                write += 1;
            }
        }
        entries.truncate(write);
        Self {
            entries: entries.into_boxed_slice(),
        }
    }

    /// Looks up `key` by binary search.
    #[inline]
    pub fn get(&self, key: K) -> Option<&V> {
        let needle = key.key_u32();
        self.entries
            .binary_search_by_key(&needle, |(k, _)| k.key_u32())
            .ok()
            .map(|idx| &self.entries[idx].1)
    }

    /// Returns `true` if `key` is present.
    #[inline]
    pub fn contains_key(&self, key: K) -> bool {
        let needle = key.key_u32();
        self.entries
            .binary_search_by_key(&needle, |(k, _)| k.key_u32())
            .is_ok()
    }
}

/// Exact-fit, sorted set of [`SparseKey`] values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SparseSet<K> {
    keys: Box<[K]>,
}

impl<K> Default for SparseSet<K> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<K> SparseSet<K> {
    /// Returns an empty set with no heap allocation.
    #[inline]
    pub fn empty() -> Self {
        Self { keys: Box::new([]) }
    }

    /// Returns the number of stored keys.
    #[inline]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Returns `true` when the set holds no keys.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Iterates over all stored keys in ascending order.
    #[inline]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = K> + '_
    where
        K: Copy,
    {
        self.keys.iter().copied()
    }

    /// Returns the underlying sorted slice of keys.
    #[inline]
    pub fn as_slice(&self) -> &[K] {
        &self.keys
    }
}

impl<K: SparseKey> SparseSet<K> {
    /// Builds a sorted, deduplicated set from an arbitrary vector of keys.
    pub fn from_keys(mut keys: Vec<K>) -> Self {
        if keys.is_empty() {
            return Self::empty();
        }
        keys.sort_by_key(|k| k.key_u32());
        keys.dedup_by_key(|k| k.key_u32());
        Self {
            keys: keys.into_boxed_slice(),
        }
    }

    /// Returns `true` if `key` is in the set.
    #[inline]
    pub fn contains(&self, key: K) -> bool {
        let needle = key.key_u32();
        self.keys
            .binary_search_by_key(&needle, |k| k.key_u32())
            .is_ok()
    }
}

/// Exact-fit dense table of inferred expression types (`4` bytes per slot).
///
/// Trailing `None` slots are trimmed before boxing so empty bodies allocate
/// nothing and populated bodies carry zero spare vector capacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprTypeMap<'db> {
    slots: Box<[Option<Type<'db>>]>,
}

impl<'db> Default for ExprTypeMap<'db> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<'db> ExprTypeMap<'db> {
    /// Returns an empty expression-type table with no heap allocation.
    #[inline]
    pub fn empty() -> Self {
        Self {
            slots: Box::new([]),
        }
    }

    /// Builds a trimmed, exact-fit table from an indexed slot vector.
    pub fn from_slots(mut slots: Vec<Option<Type<'db>>>) -> Self {
        while slots.last().is_some_and(Option::is_none) {
            slots.pop();
        }
        if slots.is_empty() {
            return Self::empty();
        }
        Self {
            slots: slots.into_boxed_slice(),
        }
    }

    /// Returns the inferred type of `id`, if recorded.
    #[inline]
    pub fn get(&self, id: ExprId<'db>) -> Option<Type<'db>> {
        self.slots
            .get(id.into_raw().into_u32() as usize)
            .copied()
            .flatten()
    }

    /// Iterates over every `(ExprId, Type)` that has a recorded type.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (ExprId<'db>, Type<'db>)> + '_ {
        self.slots.iter().enumerate().filter_map(|(i, ty)| {
            let ty = (*ty)?;
            let id = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(i as u32));
            Some((id, ty))
        })
    }

    /// Iterates over every recorded expression type.
    #[inline]
    pub fn values(&self) -> impl Iterator<Item = Type<'db>> + '_ {
        self.slots.iter().copied().flatten()
    }

    /// Returns `true` when no expression types are recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

/// The function or property body that supplies an expression's implicit type.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImplicitReturnRead<'db> {
    pub function: FunctionLoc<'db>,
    /// Whether the expression reads a local a smart cast applies to, which
    /// gives the read a type of its own.
    pub smart_cast: bool,
}

/// The type arguments inference solved at one call.
#[derive(Clone, Debug, PartialEq)]
pub struct SolvedTypeArgs<'db> {
    /// The owner of the instantiated type parameters: the callee's own, or
    /// the class of an anonymous diamond creation.
    pub owner: vlie_salsa::TypeId<'db>,
    /// One argument per parameter, in declaration order. An argument
    /// inference couldn't decide is the error type.
    pub args: Box<[Type<'db>]>,
}

/// The kind of a Kotlin loop jump.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LoopJump {
    /// Leave the loop.
    Break,
    /// Resume the loop at its next iteration.
    Continue,
}

/// A reachable jump from an inline argument into the enclosing loop's graph.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NonLocalLoopJump<'db> {
    /// The source jump in the inner callback.
    pub source: ExprId<'db>,
    /// The loop the jump targets.
    pub target: ExprId<'db>,
    /// Whether the jump leaves the loop or enters its next iteration.
    pub kind: LoopJump,
}

/// Rare side tables boxed behind `Option<Box<InferenceExtras<'db>>>` so bodies
/// without method references, constructors, type refs, anonymous classes, or
/// record patterns pay 8 bytes inline and zero heap allocations (ADR-0774).
#[derive(Clone, PartialEq)]
pub struct InferenceExtras<'db> {
    /// A Kotlin untyped integer constant's concrete contextual type, when
    /// it differs from the constant's default standalone type.
    pub contextual_integer_types: SparseMap<ExprId<'db>, Type<'db>>,
    /// The type arguments inferred for each generic call, with the owner of
    /// the type parameters they instantiate.
    pub method_type_args: SparseMap<ExprId<'db>, SolvedTypeArgs<'db>>,
    /// Overload candidates of calls without a uniquely selected overload.
    pub call_candidates: SparseMap<ExprId<'db>, Box<[DefId<'db>]>>,
    /// Method reference expression resolutions.
    pub method_ref_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The constructor a Java creation or explicit constructor invocation,
    /// or a Kotlin constructor call, invokes when overload selection picks one.
    pub constructor_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The constructor a Kotlin superclass or `this(...)` call runs on the
    /// instance under construction, when overload selection picks one. It
    /// creates nothing, so it is no [`InferenceExtras::constructor_resolutions`]
    /// entry.
    pub delegated_constructors: SparseMap<ExprId<'db>, DefId<'db>>,
    /// Resolved types of explicit type references, sorted by [`TypeRefSource`].
    pub type_ref_resolutions: Box<[(TypeRefSource<'db>, Type<'db>)]>,
    /// The type each expression that names a type names (ADR-0762): a bare
    /// type name, each type segment of a qualified one, `JsonFormat.Shape`
    /// in `JsonFormat.Shape.ARRAY`, and the type of a class literal.
    pub type_names: SparseMap<ExprId<'db>, TypeName<'db>>,
    /// Call expressions structurally resolved to the function that contains
    /// them — the self-recursion fact `KRecursionInInline` (K11001) and
    /// `KTailRecursionInTry` (K11010) both key off.
    pub self_recursive_calls: SparseSet<ExprId<'db>>,
    /// The Java locals final because a processor plugin names their written
    /// type as a final inferred local, Lombok's `val`, which flow checks as
    /// it checks a `final` declaration (ADR-0688, REQ-1496).
    pub final_bindings: SparseSet<BindingId<'db>>,
    /// The type of the record component each nested pattern of a Java
    /// record pattern matches, keyed by the nested pattern, for a record
    /// pattern whose record and arity resolve.
    pub record_component_types: SparseMap<PatId<'db>, Type<'db>>,
    /// The checked exceptions the creation of each anonymous class of the
    /// body may throw where it is written, by the class's index in
    /// `Body.anonymous_classes` (JLS 11.2.3, 15.9.5.1).
    pub anonymous_creation_throws: SparseMap<u32, Option<Box<[vlie_salsa::TypeId<'db>]>>>,
    /// The class type a Java anonymous class creation of the body gives its
    /// class as its supertype where only inference knows it, by the class's
    /// index in `Body.anonymous_classes` (JLS 15.9.3, 15.9.5).
    pub anonymous_supertypes: SparseMap<u32, Type<'db>>,
    /// The Java lambdas and method references of the body whose target type
    /// is serializable (filled only where the `serial` lint can report).
    pub serializable_functions: SparseSet<ExprId<'db>>,
    /// The Kotlin reads of a name whose type a smart cast narrows at that
    /// read. A cast that is impossible, or that tells the type nothing new,
    /// is none.
    pub smart_casts: SparseSet<ExprId<'db>>,
    /// The local each Kotlin call of a local value names, `g()` or
    /// `x.block()`. Such a call has no expression for its callee, and
    /// `call_resolutions` holds functions and members alone.
    pub value_callees: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The Kotlin function and property bodies whose omitted types the walk
    /// reads, each once, sorted by interned id.
    pub implicit_returns_read: Box<[FunctionLoc<'db>]>,
    /// The Kotlin expressions that read an omitted type, keyed by expression.
    /// Each records the function or property body that supplies the type for
    /// a call, operator, callable reference, property read, or propagated local read.
    pub implicit_return_calls: SparseMap<ExprId<'db>, ImplicitReturnRead<'db>>,
    /// The operator each Kotlin compound assignment selects, keyed by the
    /// assignment, for one whose selection is decided.
    pub compound_assign_operators: SparseMap<ExprId<'db>, CompoundAssignOperator>,
    /// The function each Kotlin operator calls whose result isn't the
    /// expression's type: the `compareTo` of a comparison, the `inc` or `dec`
    /// of an increment or a decrement, the function a compound assignment
    /// selects, and the `set` of an indexed assignment, keyed by the indexed
    /// target. It also holds the `provideDelegate`, `getValue` and `setValue`
    /// of a delegated property, keyed by the delegate expression, and the
    /// `invoke` that a call naming a value reaches. An operator typed as the
    /// call it stands for is in [`InferenceResult::call_resolutions`].
    /// Sorted by expression, which can call several functions.
    pub operator_resolutions: Box<[(ExprId<'db>, DefId<'db>)]>,
    /// The Java setter each Kotlin `++`, `--` or compound assignment that
    /// writes back calls, keyed by the property it targets. The target's own
    /// call resolution is the getter the write reads first.
    pub update_setters: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The Kotlin calls of the value of a Java getter's property,
    /// `r.callback(1)`, whose call resolution is the getter.
    pub java_property_calls: SparseSet<ExprId<'db>>,
    /// The Kotlin lambda arguments a `callsInPlace` contract of the chosen
    /// callee runs at least once, `EXACTLY_ONCE` or `AT_LEAST_ONCE`, before
    /// the call completes.
    pub lambdas_called_in_place: SparseSet<ExprId<'db>>,
    /// Non-local Kotlin loop exits reached from a lambda, keyed by the
    /// crossed literals, each of which passes the jump to its parent.
    pub nonlocal_loop_jumps: SparseMap<ExprId<'db>, Box<[NonLocalLoopJump<'db>]>>,
    /// The receiver of each Kotlin function literal that has one, by the
    /// scope of the literal's body, together with its effective label (explicit
    /// `label@`, local function name, or enclosing call name). A member of a
    /// class declared inside the literal has it for a receiver too, and
    /// completion offers its members.
    pub lambda_receivers: SparseMap<ScopeIdx<'db>, LambdaReceiverEntry<'db>>,
    /// The Kotlin lambdas that give no value: their function type, or the
    /// method of the interface they convert to, returns `Unit` or `void`.
    pub discarded_lambda_values: SparseSet<ExprId<'db>>,
    /// The type of the implicit parameter `it` of each Kotlin lambda
    /// converted to a functional interface, whose own type, the interface,
    /// doesn't say it as a function type does.
    pub converted_lambda_params: SparseMap<ExprId<'db>, Type<'db>>,
    /// The smart casts in force where a Kotlin body declares each of its
    /// classes that has any, which its members' bodies start from.
    pub class_facts: Box<[(InnerClass, Facts<'db>)]>,
    /// What `it` names where a Kotlin body declares each of its classes that
    /// a lambda without a parameter list surrounds, and so what an `it` in
    /// the class's members names.
    pub class_implicit_params: Box<[(InnerClass, ImplicitParam<'db>)]>,
}

/// The implicit parameter `it` of the Kotlin lambdas written without a
/// parameter list around a place.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ImplicitParam<'db> {
    /// A lambda whose target takes one parameter names it `it`, and it has
    /// this type.
    Typed(Type<'db>),
    /// No target gives a lambda one parameter, so `it` is no lambda's.
    Absent,
    /// The target of a lambda isn't known, so `it` may be its parameter.
    Unknown,
}

/// One fact a type test or a null check establishes about a place.
#[derive(Clone, Debug, PartialEq)]
pub enum Narrowing<'db> {
    /// The place was proven to hold an instance of this type (`is T`).
    IsType(Type<'db>),
    /// The type test excluded this type on this path.
    IsNotType(Type<'db>),
    /// The place was proven non-null.
    NotNull,
    /// The place was proven null, which leaves its type as it is.
    Null,
}

/// The solved receiver type and effective label of one Kotlin function literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LambdaReceiverEntry<'db> {
    /// The solved receiver type.
    pub ty: Type<'db>,
    /// The label `this@label` names this receiver by: an explicit `label@`, a
    /// local function's name, or the enclosing call's name.
    pub label: Option<smol_str::SmolStr>,
}

/// Which implicit receiver a narrowed property belongs to.
///
/// Two receivers of the same class — such as nested `with(a) { with(b) { ... } }`
/// or an extension `fun P.ext(b: P) { with(b) { ... } }` — can refer to
/// different objects, so facts about one never carry over to another.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropertyReceiver<'db> {
    /// A class dispatch receiver (`this`, `this@Class`, or an enclosing class).
    Dispatch(vlie_salsa::TypeId<'db>),
    /// The extension receiver of a Kotlin function or property body.
    Extension(FunctionLoc<'db>),
    /// The implicit receiver of a Kotlin function literal (`scope` in `owner`).
    Lambda {
        /// The body declaring the function literal.
        owner: FunctionLoc<'db>,
        /// The `ScopeKind::Lambda` scope of that literal.
        scope: ScopeIdx<'db>,
    },
}

/// The non-qualified root place of a [`NarrowTarget::Qualified`] chain.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NarrowRoot<'db> {
    /// A local of the body under inference.
    Local(BindingId<'db>),
    /// A local of `owner`, the body around the class the body under
    /// inference is a member of.
    Captured {
        /// The body that declares the local.
        owner: FunctionLoc<'db>,
        /// The local in that body.
        binding: BindingId<'db>,
    },
    /// The implicit parameter `it` of a Kotlin lambda.
    ImplicitIt(ParameterlessLambda<'db>),
    /// A property on a specific implicit or explicit `this` receiver.
    Property {
        /// Which receiver holds the property.
        receiver: PropertyReceiver<'db>,
        /// The property's name.
        name: smol_str::SmolStr,
    },
}
/// A place whose type a [`Narrowing`] refines.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NarrowTarget<'db> {
    /// A local of the body under inference.
    Local(BindingId<'db>),
    /// A local of `owner`, the body around the class the body under
    /// inference is a member of.
    Captured {
        /// The body that declares the local.
        owner: FunctionLoc<'db>,
        /// The local in that body.
        binding: BindingId<'db>,
    },
    /// The implicit parameter `it` of a Kotlin lambda.
    ImplicitIt(ParameterlessLambda<'db>),
    /// A property, whose name identifies one slot only within a specific
    /// implicit receiver.
    Property {
        /// Which receiver holds the property.
        receiver: PropertyReceiver<'db>,
        /// The property's name.
        name: smol_str::SmolStr,
    },
    /// A property read through a flat root place and non-empty property
    /// segment chain, as `a.b` or `this.a.b.c` reads one. Storing the segments
    /// flat keeps `Clone`, `Eq`, `Hash`, `Debug`, and `Drop` non-recursive for
    /// arbitrarily long chains (`REQ-9889`).
    Qualified {
        /// The non-qualified place the chain starts from.
        root: Box<NarrowRoot<'db>>,
        /// One or more property names read in order from `root`.
        segments: Box<[smol_str::SmolStr]>,
    },
}

impl<'db> NarrowTarget<'db> {
    /// Build a target reading `extra` property segments off `base`. When
    /// `extra` is empty, returns `base` unchanged.
    pub fn qualified(
        base: NarrowTarget<'db>,
        extra: impl IntoIterator<Item = smol_str::SmolStr>,
    ) -> NarrowTarget<'db> {
        let mut iter = extra.into_iter().peekable();
        if iter.peek().is_none() {
            return base;
        }
        match base {
            NarrowTarget::Qualified { root, segments } => {
                let mut combined = segments.into_vec();
                combined.extend(iter);
                NarrowTarget::Qualified {
                    root,
                    segments: combined.into_boxed_slice(),
                }
            }
            non_qualified => {
                let root = match non_qualified {
                    NarrowTarget::Local(b) => NarrowRoot::Local(b),
                    NarrowTarget::Captured { owner, binding } => {
                        NarrowRoot::Captured { owner, binding }
                    }
                    NarrowTarget::ImplicitIt(it) => NarrowRoot::ImplicitIt(it),
                    NarrowTarget::Property { receiver, name } => {
                        NarrowRoot::Property { receiver, name }
                    }
                    NarrowTarget::Qualified { .. } => unreachable!(),
                };
                NarrowTarget::Qualified {
                    root: Box::new(root),
                    segments: iter.collect::<Vec<_>>().into_boxed_slice(),
                }
            }
        }
    }

    /// Reconstruct a non-qualified [`NarrowTarget`] from a [`NarrowRoot`].
    pub fn from_root(root: NarrowRoot<'db>) -> NarrowTarget<'db> {
        match root {
            NarrowRoot::Local(b) => NarrowTarget::Local(b),
            NarrowRoot::Captured { owner, binding } => NarrowTarget::Captured { owner, binding },
            NarrowRoot::ImplicitIt(it) => NarrowTarget::ImplicitIt(it),
            NarrowRoot::Property { receiver, name } => NarrowTarget::Property { receiver, name },
        }
    }

    /// Borrow the root and trailing segments of this target without allocating.
    fn root_matches(&self, other: &NarrowTarget<'db>) -> bool {
        match (self, other) {
            (NarrowTarget::Local(a), NarrowTarget::Local(b)) => a == b,
            (
                NarrowTarget::Captured {
                    owner: ao,
                    binding: ab,
                },
                NarrowTarget::Captured {
                    owner: bo,
                    binding: bb,
                },
            ) => ao == bo && ab == bb,
            (NarrowTarget::ImplicitIt(a), NarrowTarget::ImplicitIt(b)) => a == b,
            (
                NarrowTarget::Property {
                    receiver: ar,
                    name: an,
                },
                NarrowTarget::Property {
                    receiver: br,
                    name: bn,
                },
            ) => ar == br && an == bn,
            (NarrowTarget::Qualified { root: a, .. }, NarrowTarget::Qualified { root: b, .. }) => {
                a == b
            }
            (NarrowTarget::Qualified { root, .. }, non_qualified)
            | (non_qualified, NarrowTarget::Qualified { root, .. }) => {
                root_equals_target(root, non_qualified)
            }
            _ => false,
        }
    }

    /// The trailing property segments of a qualified place, or empty for a
    /// non-qualified root place.
    pub fn segments(&self) -> &[smol_str::SmolStr] {
        match self {
            NarrowTarget::Qualified { segments, .. } => segments,
            _ => &[],
        }
    }

    /// Whether this place is `other` or is read through it, so that a write
    /// to `other` changes it.
    pub fn is_within(&self, other: &NarrowTarget<'db>) -> bool {
        self.root_matches(other) && self.segments().starts_with(other.segments())
    }

    /// The local binding this place starts at, if its root is
    /// [`NarrowRoot::Local`].
    pub fn root_local(&self) -> Option<BindingId<'db>> {
        match self {
            NarrowTarget::Local(local) => Some(*local),
            NarrowTarget::Qualified { root, .. } => match root.as_ref() {
                NarrowRoot::Local(local) => Some(*local),
                _ => None,
            },
            _ => None,
        }
    }

    /// This place read through `map(root)` in place of its root, or `None`
    /// when `map` gives none.
    pub fn map_root(
        &self,
        map: impl FnOnce(&NarrowRoot<'db>) -> Option<NarrowRoot<'db>>,
    ) -> Option<NarrowTarget<'db>> {
        match self {
            NarrowTarget::Qualified { root, segments } => {
                let mapped = map(root)?;
                Some(NarrowTarget::Qualified {
                    root: Box::new(mapped),
                    segments: segments.clone(),
                })
            }
            non_qualified => {
                let root = match non_qualified {
                    NarrowTarget::Local(b) => NarrowRoot::Local(*b),
                    NarrowTarget::Captured { owner, binding } => NarrowRoot::Captured {
                        owner: *owner,
                        binding: *binding,
                    },
                    NarrowTarget::ImplicitIt(it) => NarrowRoot::ImplicitIt(*it),
                    NarrowTarget::Property { receiver, name } => NarrowRoot::Property {
                        receiver: *receiver,
                        name: name.clone(),
                    },
                    NarrowTarget::Qualified { .. } => unreachable!(),
                };
                map(&root).map(NarrowTarget::from_root)
            }
        }
    }
}

fn root_equals_target<'db>(root: &NarrowRoot<'db>, target: &NarrowTarget<'db>) -> bool {
    match (root, target) {
        (NarrowRoot::Local(a), NarrowTarget::Local(b)) => a == b,
        (
            NarrowRoot::Captured {
                owner: ao,
                binding: ab,
            },
            NarrowTarget::Captured {
                owner: bo,
                binding: bb,
            },
        ) => ao == bo && ab == bb,
        (NarrowRoot::ImplicitIt(a), NarrowTarget::ImplicitIt(b)) => a == b,
        (
            NarrowRoot::Property {
                receiver: ar,
                name: an,
            },
            NarrowTarget::Property {
                receiver: br,
                name: bn,
            },
        ) => ar == br && an == bn,
        _ => false,
    }
}

/// The facts that hold at one point of a body.
pub type Facts<'db> = Box<[(NarrowTarget<'db>, Narrowing<'db>)]>;

/// The operator a Kotlin compound assignment `a op= b` selects (Kotlin
/// specification, "Compound assignments").
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompoundAssignOperator {
    /// The assignment operator, `a.plusAssign(b)`: it mutates the value `a`
    /// holds and writes nothing to `a`.
    Assign,
    /// The value operator, `a = a.plus(b)`: it writes a new value to `a`.
    Value,
}

impl<'db> InferenceExtras<'db> {
    /// Returns `true` when every rare table is empty.
    pub fn is_empty(&self) -> bool {
        self.contextual_integer_types.is_empty()
            && self.method_type_args.is_empty()
            && self.call_candidates.is_empty()
            && self.method_ref_resolutions.is_empty()
            && self.constructor_resolutions.is_empty()
            && self.delegated_constructors.is_empty()
            && self.type_ref_resolutions.is_empty()
            && self.type_names.is_empty()
            && self.self_recursive_calls.is_empty()
            && self.final_bindings.is_empty()
            && self.record_component_types.is_empty()
            && self.anonymous_creation_throws.is_empty()
            && self.anonymous_supertypes.is_empty()
            && self.serializable_functions.is_empty()
            && self.smart_casts.is_empty()
            && self.value_callees.is_empty()
            && self.implicit_returns_read.is_empty()
            && self.implicit_return_calls.is_empty()
            && self.compound_assign_operators.is_empty()
            && self.operator_resolutions.is_empty()
            && self.update_setters.is_empty()
            && self.java_property_calls.is_empty()
            && self.lambdas_called_in_place.is_empty()
            && self.nonlocal_loop_jumps.is_empty()
            && self.lambda_receivers.is_empty()
            && self.discarded_lambda_values.is_empty()
            && self.converted_lambda_params.is_empty()
            && self.class_facts.is_empty()
            && self.class_implicit_params.is_empty()
    }
}

/// Immutable per-function type inference side tables (ADR-0312, ADR-0774).
#[derive(Clone, PartialEq)]
pub struct InferenceResult<'db> {
    /// Inferred types of expressions in the body.
    pub expr_types: ExprTypeMap<'db>,
    /// Resolved call targets.
    pub call_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// Resolved path targets.
    pub path_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// Resolved field access targets.
    pub field_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The type inferred for each local of the body, so a body that captures
    /// one (e.g. an anonymous class's method) reads it from the declaring body.
    pub binding_types: SparseMap<BindingId<'db>, Type<'db>>,
    /// Diagnostics emitted during type inference.
    pub diagnostics: Box<[Diagnostic]>,
    extras: Option<Box<InferenceExtras<'db>>>,
}

impl<'db> InferenceResult<'db> {
    /// Returns an empty `InferenceResult` with zero heap allocations.
    pub fn empty() -> Self {
        Self {
            expr_types: ExprTypeMap::empty(),
            call_resolutions: SparseMap::empty(),
            path_resolutions: SparseMap::empty(),
            field_resolutions: SparseMap::empty(),
            binding_types: SparseMap::empty(),
            diagnostics: Box::new([]),
            extras: None,
        }
    }

    /// Constructs a compact `InferenceResult`, dropping `extras` when all rare
    /// side tables are empty.
    pub fn new(
        expr_types: ExprTypeMap<'db>,
        call_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
        path_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
        field_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
        binding_types: SparseMap<BindingId<'db>, Type<'db>>,
        diagnostics: Vec<Diagnostic>,
        extras: InferenceExtras<'db>,
    ) -> Self {
        Self {
            expr_types,
            call_resolutions,
            path_resolutions,
            field_resolutions,
            binding_types,
            diagnostics: diagnostics.into_boxed_slice(),
            extras: (!extras.is_empty()).then(|| Box::new(extras)),
        }
    }

    /// Returns whether the boxed [`InferenceExtras`] allocation is present.
    #[inline]
    pub fn has_extras(&self) -> bool {
        self.extras.is_some()
    }

    /// The concrete integer type the context gives an untyped Kotlin
    /// constant, when it differs from its standalone type.
    pub fn contextual_integer_type(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .contextual_integer_types
            .get(expr)
            .copied()
    }

    /// Returns the type arguments inferred for the generic call `expr`.
    /// Check [`SolvedTypeArgs::owner`] before substituting them.
    #[inline]
    pub fn method_type_args(&self, expr: ExprId<'db>) -> Option<&SolvedTypeArgs<'db>> {
        self.extras.as_deref()?.method_type_args.get(expr)
    }

    /// Returns overload candidates when selection could not choose one.
    pub fn call_candidates(&self, expr: ExprId<'db>) -> &[DefId<'db>] {
        self.extras
            .as_deref()
            .and_then(|extras| extras.call_candidates.get(expr))
            .map_or(&[], Box::as_ref)
    }

    /// Returns the resolved target of method reference `expr`, if any.
    #[inline]
    pub fn method_ref_resolution(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.method_ref_resolutions.get(expr)
    }

    /// Returns the slice of all resolved method reference `(ExprId, DefId)` pairs.
    #[inline]
    pub fn method_ref_resolutions(&self) -> &[(ExprId<'db>, DefId<'db>)] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.method_ref_resolutions.as_slice())
    }

    /// Returns the resolved constructor for `expr`, if any.
    #[inline]
    pub fn constructor_resolution(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.constructor_resolutions.get(expr)
    }

    /// Returns the slice of all resolved constructor `(ExprId, DefId)` pairs.
    #[inline]
    pub fn constructor_resolutions(&self) -> &[(ExprId<'db>, DefId<'db>)] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.constructor_resolutions.as_slice())
    }

    /// Returns the resolved type for an explicit type reference source, if any.
    #[inline]
    pub fn type_ref_resolution(&self, src: &TypeRefSource<'db>) -> Option<Type<'db>> {
        let entries = &self.extras.as_deref()?.type_ref_resolutions;
        let needle = src.sort_key();
        entries
            .binary_search_by_key(&needle, |(k, _)| k.sort_key())
            .ok()
            .map(|idx| entries[idx].1)
    }

    /// Returns the [`TypeName`] recorded for `expr`, if any.
    #[inline]
    pub fn type_name(&self, expr: ExprId<'db>) -> Option<TypeName<'db>> {
        self.extras.as_deref()?.type_names.get(expr).copied()
    }

    /// The type `expr` stands for when the expression is a type name and
    /// not a value, as `P.Kind` is in `P.Kind.INT`. A class literal is a
    /// value, so it stands for no type.
    #[inline]
    pub fn named_type(&self, expr: ExprId<'db>) -> Option<vlie_salsa::TypeId<'db>> {
        match self.type_name(expr)? {
            TypeName::Type(tid) => Some(tid),
            TypeName::ClassLiteral(_) => None,
        }
    }

    /// Returns `true` if `expr` is a direct self-recursive call.
    #[inline]
    pub fn is_self_recursive_call(&self, expr: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|e| e.self_recursive_calls.contains(expr))
    }

    /// Returns `true` if `binding` is marked final by an extension plugin.
    #[inline]
    pub fn is_final_binding(&self, binding: BindingId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|e| e.final_bindings.contains(binding))
    }

    /// Returns the record component type matched by nested pattern `pat`, if any.
    #[inline]
    pub fn record_component_type(&self, pat: PatId<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .record_component_types
            .get(pat)
            .copied()
    }

    /// Returns the checked exceptions recorded at anonymous class creation
    /// `anon_idx`: `None` if unrecorded, `Some(None)` if unknown, or
    /// `Some(Some(slice))` when known.
    #[inline]
    pub fn anonymous_creation_throws(
        &self,
        anon_idx: u32,
    ) -> Option<Option<&[vlie_salsa::TypeId<'db>]>> {
        self.extras
            .as_deref()?
            .anonymous_creation_throws
            .get(anon_idx)
            .map(|opt| opt.as_deref())
    }

    /// Returns the smart casts in force where the body declares `class`.
    #[inline]
    pub fn class_facts(&self, class: InnerClass) -> &[(NarrowTarget<'db>, Narrowing<'db>)] {
        self.extras
            .as_deref()
            .and_then(|extras| extras.class_facts.iter().find(|(of, _)| *of == class))
            .map_or(&[], |(_, facts)| facts)
    }

    /// What `it` names where the body declares `class`, narrowed by the smart
    /// casts in force there. Unknown for a class the walk never reached.
    pub fn class_implicit_param(&self, class: InnerClass) -> ImplicitParam<'db> {
        self.extras
            .as_deref()
            .and_then(|extras| {
                let mut recorded = extras.class_implicit_params.iter();
                recorded.find(|(of, _)| *of == class)
            })
            .map_or(ImplicitParam::Unknown, |&(_, param)| param)
    }

    /// Returns the inferred supertype of anonymous class `anon_idx`, if any.
    #[inline]
    pub fn anonymous_supertype(&self, anon_idx: u32) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .anonymous_supertypes
            .get(anon_idx)
            .copied()
    }

    /// Returns the sorted slice of lambda/method-reference expressions whose
    /// target type is serializable.
    #[inline]
    pub fn serializable_functions(&self) -> &[ExprId<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.serializable_functions.as_slice())
    }

    /// Returns the sorted slice of reads whose type a smart cast narrows
    /// (see [`InferenceExtras::smart_casts`]).
    #[inline]
    pub fn smart_casts(&self) -> &[ExprId<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.smart_casts.as_slice())
    }

    /// Returns the constructor the superclass or `this(...)` call `expr`
    /// runs, if selection picked one (see
    /// [`InferenceExtras::delegated_constructors`]).
    #[inline]
    pub fn delegated_constructor(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.delegated_constructors.get(expr)
    }

    /// Returns the local whose value the call `expr` calls, if it calls one.
    #[inline]
    pub fn value_callee(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.value_callees.get(expr)
    }

    /// The Kotlin function and property bodies whose omitted types the walk
    /// reads, each once (see [`InferenceExtras::implicit_returns_read`]).
    #[inline]
    pub fn implicit_returns_read(&self) -> &[FunctionLoc<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |e| &e.implicit_returns_read[..])
    }

    /// The Kotlin expressions that read an omitted type and the bodies that
    /// supply those types, in ascending expression order (see
    /// [`InferenceExtras::implicit_return_calls`]).
    pub fn implicit_return_calls(
        &self,
    ) -> impl Iterator<Item = (ExprId<'db>, ImplicitReturnRead<'db>)> + '_ {
        self.extras
            .as_deref()
            .into_iter()
            .flat_map(|e| e.implicit_return_calls.iter().map(|(call, f)| (call, *f)))
    }

    /// The implicit function or property type this expression reads.
    pub fn implicit_return_read(&self, expr: ExprId<'db>) -> Option<ImplicitReturnRead<'db>> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.implicit_return_calls.get(expr).copied())
    }

    /// Whether a `callsInPlace` contract runs the lambda `lambda` at least
    /// once before the call it is passed to completes.
    #[inline]
    pub fn is_called_in_place(&self, lambda: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.lambdas_called_in_place.contains(lambda))
    }

    /// Reachable Kotlin jumps that cross this literal into its enclosing CFG.
    pub fn nonlocal_loop_jumps(&self, lambda: ExprId<'db>) -> &[NonLocalLoopJump<'db>] {
        self.extras
            .as_ref()
            .and_then(|extras| extras.nonlocal_loop_jumps.get(lambda))
            .map_or(&[], |jumps| jumps.as_ref())
    }

    /// The operator selected for `expr`, when inference can determine one.
    #[inline]
    pub fn compound_assign_operator(&self, expr: ExprId<'db>) -> Option<CompoundAssignOperator> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.compound_assign_operators.get(expr).copied())
    }

    /// Whether the Kotlin lambda `lambda` gives no value (see
    /// [`InferenceExtras::discarded_lambda_values`]).
    #[inline]
    pub fn discards_lambda_value(&self, lambda: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.discarded_lambda_values.contains(lambda))
    }

    /// The type of the implicit parameter `it` of the Kotlin lambda `lambda`,
    /// whether it is a function or converts to a functional interface. `None`
    /// for a lambda whose type is a function of no parameter or of several.
    pub fn implicit_lambda_param(
        &self,
        lambda: ExprId<'db>,
        db: &'db dyn vlie_salsa::Db,
    ) -> Option<Type<'db>> {
        if let TypeKind::Function { params, .. } = self.expr_types.get(lambda)?.kind(db) {
            return match params[..] {
                [only] => Some(only),
                _ => None,
            };
        }
        let extras = self.extras.as_deref()?;
        extras.converted_lambda_params.get(lambda).copied()
    }

    /// Returns the functions the Kotlin expression `expr` calls by convention
    /// without taking its type from them (see
    /// [`InferenceExtras::operator_resolutions`]).
    pub fn operator_resolutions_of(&self, expr: ExprId<'db>) -> impl Iterator<Item = &DefId<'db>> {
        let all = self.operator_resolutions();
        let key = expr.key_u32();
        let start = all.partition_point(|(id, _)| id.key_u32() < key);
        all[start..]
            .iter()
            .take_while(move |(id, _)| *id == expr)
            .map(|(_, def)| def)
    }

    /// Returns every `(ExprId, DefId)` pair [`Self::operator_resolutions_of`]
    /// answers from, in ascending expression order.
    #[inline]
    pub fn operator_resolutions(&self) -> &[(ExprId<'db>, DefId<'db>)] {
        self.extras
            .as_deref()
            .map_or(&[], |e| &e.operator_resolutions)
    }

    /// The Java setter a Kotlin `++`, `--` or compound assignment calls
    /// through its target `expr` (see [`InferenceExtras::update_setters`]).
    #[inline]
    pub fn update_setter(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.update_setters.get(expr))
    }

    /// Whether the Kotlin call `expr` names the property of a Java getter
    /// and calls its value (see [`InferenceExtras::java_property_calls`]).
    #[inline]
    pub fn calls_java_property(&self, expr: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.java_property_calls.contains(expr))
    }

    /// The receiver of the function literal whose body's scope is `scope`
    /// (see [`InferenceExtras::lambda_receivers`]).
    #[inline]
    pub fn lambda_receiver(&self, scope: ScopeIdx<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.lambda_receivers.get(scope).map(|entry| entry.ty))
    }

    /// The receiver and effective label of the function literal whose body's
    /// scope is `scope` (see [`InferenceExtras::lambda_receivers`]).
    #[inline]
    pub fn lambda_receiver_with_label(
        &self,
        scope: ScopeIdx<'db>,
    ) -> Option<(Type<'db>, Option<&str>)> {
        self.extras.as_deref().and_then(|extras| {
            extras
                .lambda_receivers
                .get(scope)
                .map(|entry| (entry.ty, entry.label.as_deref()))
        })
    }
}

/// The type an expression names, and how it names it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TypeName<'db> {
    /// The expression is the type's name, so it stands for the type.
    Type(vlie_salsa::TypeId<'db>),
    /// A class literal, `Foo.class`, whose value is the `Class` of the type
    /// its name names, the element type of an array class.
    ClassLiteral(vlie_salsa::TypeId<'db>),
}

impl<'db> TypeName<'db> {
    /// The type the name names.
    pub fn type_id(self) -> vlie_salsa::TypeId<'db> {
        match self {
            TypeName::Type(tid) | TypeName::ClassLiteral(tid) => tid,
        }
    }
}

/// The introducing expression of a resolved explicit type reference.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TypeRefSource<'db> {
    /// Type cast expression `(T) x`.
    Cast { expr: ExprId<'db> },
    /// Type test expression `x instanceof T` or `x is T`.
    TypeCheck { expr: ExprId<'db> },
    /// Class instance creation `new T(...)`.
    New { expr: ExprId<'db> },
    /// Array creation `new T[...]`.
    ArrayNew { expr: ExprId<'db> },
    /// Explicit lambda return type.
    LambdaReturn { expr: ExprId<'db> },
    /// Qualified static field access type qualifier.
    FieldAccess { expr: ExprId<'db> },
}

impl<'db> TypeRefSource<'db> {
    /// Deterministic `(discriminant, expr_raw_u32)` key for sorted storage.
    #[inline]
    pub fn sort_key(self) -> (u8, u32) {
        match self {
            Self::Cast { expr } => (0, expr.key_u32()),
            Self::TypeCheck { expr } => (1, expr.key_u32()),
            Self::New { expr } => (2, expr.key_u32()),
            Self::ArrayNew { expr } => (3, expr.key_u32()),
            Self::LambdaReturn { expr } => (4, expr.key_u32()),
            Self::FieldAccess { expr } => (5, expr.key_u32()),
        }
    }
}
