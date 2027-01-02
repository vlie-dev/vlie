// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolved representation of an expanded Kotlin typealias.
//!
//! [`ExpandedAliasType`] preserves resolved class and enclosing identities,
//! their type arguments, nullability, and any remaining lexical type
//! parameters. Children are held in [`Arc`] so repeated occurrences of type
//! parameters and nested aliases share subgraphs as a DAG.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use vlie_salsa::{Db, TypeId};
use vlie_type_model::Nullability;

use vlie_item_tree::item_tree::{Name, PrimitiveType, TypeRef};

use super::type_ref::project_type_ref;

/// Maximum nested alias expansion depth before expansion stops with
/// [`AliasError::LimitExceeded`]. Deep enough for legitimate alias chains
/// while preventing runaway work on adversarial inputs.
pub const MAX_ALIAS_EXPANSION_DEPTH: usize = 64;

/// Maximum unique DAG nodes created during a single alias expansion or
/// substitution before stopping with [`AliasError::LimitExceeded`].
pub const MAX_ALIAS_EXPANSION_NODES: usize = 4_096;

/// Maximum tree nodes materialized when projecting an [`ExpandedAliasType`]
/// DAG into a [`TypeRef`] tree.
pub const MAX_TYPE_REF_NODES: usize = 4_096;

/// Why expanding a Kotlin typealias produced a recovery error node.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum AliasError {
    /// A classifier on the alias's right-hand side did not resolve, was
    /// ambiguous, or was malformed.
    Unresolved,
    /// Expanding the alias encountered a cycle (direct, mutual, or through a
    /// supertype, import, or nested alias).
    Recursive,
    /// Expanding the alias exceeded [`MAX_ALIAS_EXPANSION_DEPTH`] or
    /// [`MAX_ALIAS_EXPANSION_NODES`].
    LimitExceeded,
}

/// One type argument inside an [`ExpandedAliasType`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum ExpandedTypeArg<'db> {
    /// Invariant argument (`T`).
    Invariant(Arc<ExpandedAliasType<'db>>),
    /// Covariant projection (`out T`).
    Covariant(Arc<ExpandedAliasType<'db>>),
    /// Contravariant projection (`in T`).
    Contravariant(Arc<ExpandedAliasType<'db>>),
    /// Star projection (`*`).
    Star,
}

impl<'db> ExpandedTypeArg<'db> {
    /// The projected type, `None` for a star projection.
    pub(super) fn ty(&self) -> Option<&Arc<ExpandedAliasType<'db>>> {
        match self {
            Self::Invariant(ty) | Self::Covariant(ty) | Self::Contravariant(ty) => Some(ty),
            Self::Star => None,
        }
    }

    /// This projection of `ty`. A star projection has no type to replace.
    pub(super) fn with_ty(&self, ty: Arc<ExpandedAliasType<'db>>) -> Self {
        match self {
            Self::Invariant(_) => Self::Invariant(ty),
            Self::Covariant(_) => Self::Covariant(ty),
            Self::Contravariant(_) => Self::Contravariant(ty),
            Self::Star => Self::Star,
        }
    }
}

/// A Kotlin function type inside an [`ExpandedAliasType`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct ExpandedFunctionType<'db> {
    /// Context parameter types.
    pub context: Arc<[Arc<ExpandedAliasType<'db>>]>,
    /// Extension receiver type, if any.
    pub receiver: Option<Arc<ExpandedAliasType<'db>>>,
    /// Value parameter types.
    pub params: Arc<[Arc<ExpandedAliasType<'db>>]>,
    /// Return type.
    pub ret: Arc<ExpandedAliasType<'db>>,
    /// Whether the function type is `suspend`.
    pub suspend: bool,
    /// Nullability of the function type itself.
    pub nullable: Nullability,
}

/// Resolved structural representation of an expanded Kotlin typealias.
///
/// Retains resolved class identities (`TypeId`) and inner-class enclosing
/// identities (`outer`), type arguments at every level, three-state
/// nullability, and remaining lexical type parameters.
///
/// `PartialEq`, `Eq`, and `Hash` are implemented with DAG memoization so
/// comparing or hashing a shared DAG with exponentially many paths runs in
/// time linear in its unique node count.
#[derive(Clone, Debug, Eq, salsa::SalsaValue)]
pub enum ExpandedAliasType<'db> {
    /// A resolved nominal classifier, with its own arguments and its resolved
    /// enclosing class type when it is an `inner` class.
    Class {
        /// Resolved class identity.
        type_id: TypeId<'db>,
        /// Type arguments applied to `type_id` itself.
        args: Arc<[ExpandedTypeArg<'db>]>,
        /// Resolved enclosing class type when `type_id` is an inner class
        /// (from a written qualifier, a renamed/qualified qualifier, or an
        /// implicit enclosing substitution inherited from a generic supertype).
        outer: Option<Arc<ExpandedAliasType<'db>>>,
        /// Three-state nullability.
        nullable: Nullability,
    },
    /// A lexical type parameter declared on the alias itself.
    AliasParam {
        /// Zero-based position in the alias's parameter list.
        index: u16,
        /// Declared name of the parameter.
        name: Name,
        /// Nullability at this occurrence.
        nullable: Nullability,
    },
    /// A lexical type parameter declared on an enclosing class.
    EnclosingTypeParam {
        /// The enclosing class declaring the parameter.
        owner: TypeId<'db>,
        /// Zero-based position in `owner`'s type parameter list.
        index: u16,
        /// Declared name of the parameter.
        name: Name,
        /// Nullability at this occurrence.
        nullable: Nullability,
    },
    /// A Kotlin function type.
    Function(Arc<ExpandedFunctionType<'db>>),
    /// A JVM array type.
    Array {
        /// Element type.
        element: Arc<ExpandedAliasType<'db>>,
        /// Array nullability.
        nullable: Nullability,
    },
    /// A JVM primitive type.
    Primitive(PrimitiveType),
    /// Kotlin's definitely non-null type (`T & Any`).
    DefinitelyNonNull(Arc<ExpandedAliasType<'db>>),
    /// Recovery node for an unresolved, cyclic, or budget-exceeded expansion.
    Error(AliasError),
}

const _: () = assert!(std::mem::size_of::<ExpandedAliasType<'_>>() <= 64);

impl<'db> PartialEq for ExpandedAliasType<'db> {
    fn eq(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        let mut seen: FxHashSet<(*const Self, *const Self)> = FxHashSet::default();
        let mut stack: Vec<(&Self, &Self)> = vec![(self, other)];
        while let Some((lhs, rhs)) = stack.pop() {
            if std::ptr::eq(lhs, rhs) || !seen.insert((lhs, rhs)) {
                continue;
            }
            match (lhs, rhs) {
                (
                    Self::Class {
                        type_id: a_id,
                        args: a_args,
                        outer: a_outer,
                        nullable: a_null,
                    },
                    Self::Class {
                        type_id: b_id,
                        args: b_args,
                        outer: b_outer,
                        nullable: b_null,
                    },
                ) => {
                    if a_id != b_id || a_null != b_null || a_args.len() != b_args.len() {
                        return false;
                    }
                    match (a_outer, b_outer) {
                        (Some(ao), Some(bo)) => stack.push((ao.as_ref(), bo.as_ref())),
                        (None, None) => {}
                        _ => return false,
                    }
                    for (aa, ba) in a_args.iter().zip(b_args.iter()) {
                        match (aa, ba) {
                            (ExpandedTypeArg::Invariant(a), ExpandedTypeArg::Invariant(b))
                            | (ExpandedTypeArg::Covariant(a), ExpandedTypeArg::Covariant(b))
                            | (
                                ExpandedTypeArg::Contravariant(a),
                                ExpandedTypeArg::Contravariant(b),
                            ) => stack.push((a.as_ref(), b.as_ref())),
                            (ExpandedTypeArg::Star, ExpandedTypeArg::Star) => {}
                            _ => return false,
                        }
                    }
                }
                (
                    Self::AliasParam {
                        index: a_idx,
                        name: a_name,
                        nullable: a_null,
                    },
                    Self::AliasParam {
                        index: b_idx,
                        name: b_name,
                        nullable: b_null,
                    },
                ) => {
                    if a_idx != b_idx || a_name != b_name || a_null != b_null {
                        return false;
                    }
                }
                (
                    Self::EnclosingTypeParam {
                        owner: a_owner,
                        index: a_idx,
                        name: a_name,
                        nullable: a_null,
                    },
                    Self::EnclosingTypeParam {
                        owner: b_owner,
                        index: b_idx,
                        name: b_name,
                        nullable: b_null,
                    },
                ) => {
                    if a_owner != b_owner || a_idx != b_idx || a_name != b_name || a_null != b_null
                    {
                        return false;
                    }
                }
                (Self::Function(af), Self::Function(bf)) => {
                    if af.suspend != bf.suspend
                        || af.nullable != bf.nullable
                        || af.context.len() != bf.context.len()
                        || af.params.len() != bf.params.len()
                    {
                        return false;
                    }
                    match (&af.receiver, &bf.receiver) {
                        (Some(ar), Some(br)) => stack.push((ar.as_ref(), br.as_ref())),
                        (None, None) => {}
                        _ => return false,
                    }
                    for (ac, bc) in af.context.iter().zip(bf.context.iter()) {
                        stack.push((ac.as_ref(), bc.as_ref()));
                    }
                    for (ap, bp) in af.params.iter().zip(bf.params.iter()) {
                        stack.push((ap.as_ref(), bp.as_ref()));
                    }
                    stack.push((af.ret.as_ref(), bf.ret.as_ref()));
                }
                (
                    Self::Array {
                        element: ae,
                        nullable: an,
                    },
                    Self::Array {
                        element: be,
                        nullable: bn,
                    },
                ) => {
                    if an != bn {
                        return false;
                    }
                    stack.push((ae.as_ref(), be.as_ref()));
                }
                (Self::Primitive(a), Self::Primitive(b)) => {
                    if a != b {
                        return false;
                    }
                }
                (Self::DefinitelyNonNull(a), Self::DefinitelyNonNull(b)) => {
                    stack.push((a.as_ref(), b.as_ref()));
                }
                (Self::Error(a), Self::Error(b)) => {
                    if a != b {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

impl Hash for ExpandedAliasType<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        structural_hash(self).hash(state);
    }
}

fn structural_hash(root: &ExpandedAliasType<'_>) -> u64 {
    enum Step<'a, 'db> {
        Enter(&'a ExpandedAliasType<'db>),
        Leave(&'a ExpandedAliasType<'db>),
    }
    let mut memo: FxHashMap<*const ExpandedAliasType<'_>, u64> = FxHashMap::default();
    let mut stack: Vec<Step<'_, '_>> = vec![Step::Enter(root)];

    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(node) => {
                if memo.contains_key(&std::ptr::from_ref(node)) {
                    continue;
                }
                stack.push(Step::Leave(node));
                node.for_each_child(|child| stack.push(Step::Enter(child)));
            }
            Step::Leave(node) => {
                let ptr: *const ExpandedAliasType<'_> = node;
                let child_hash = |c: &ExpandedAliasType<'_>,
                                  memo: &FxHashMap<*const ExpandedAliasType<'_>, u64>|
                 -> u64 {
                    memo.get(&(c as *const _)).copied().unwrap_or(0)
                };
                let mut h = FxHasher::default();
                std::mem::discriminant(node).hash(&mut h);
                match node {
                    ExpandedAliasType::Class {
                        type_id,
                        args,
                        outer,
                        nullable,
                    } => {
                        type_id.hash(&mut h);
                        nullable.hash(&mut h);
                        outer.is_some().hash(&mut h);
                        if let Some(o) = outer {
                            child_hash(o, &memo).hash(&mut h);
                        }
                        args.len().hash(&mut h);
                        for arg in args.iter() {
                            std::mem::discriminant(arg).hash(&mut h);
                            if let ExpandedTypeArg::Invariant(t)
                            | ExpandedTypeArg::Covariant(t)
                            | ExpandedTypeArg::Contravariant(t) = arg
                            {
                                child_hash(t, &memo).hash(&mut h);
                            }
                        }
                    }
                    ExpandedAliasType::AliasParam {
                        index,
                        name,
                        nullable,
                    } => {
                        index.hash(&mut h);
                        name.hash(&mut h);
                        nullable.hash(&mut h);
                    }
                    ExpandedAliasType::EnclosingTypeParam {
                        owner,
                        index,
                        name,
                        nullable,
                    } => {
                        owner.hash(&mut h);
                        index.hash(&mut h);
                        name.hash(&mut h);
                        nullable.hash(&mut h);
                    }
                    ExpandedAliasType::Function(func) => {
                        func.suspend.hash(&mut h);
                        func.nullable.hash(&mut h);
                        func.context.len().hash(&mut h);
                        for c in func.context.iter() {
                            child_hash(c, &memo).hash(&mut h);
                        }
                        func.receiver.is_some().hash(&mut h);
                        if let Some(r) = &func.receiver {
                            child_hash(r, &memo).hash(&mut h);
                        }
                        func.params.len().hash(&mut h);
                        for p in func.params.iter() {
                            child_hash(p, &memo).hash(&mut h);
                        }
                        child_hash(&func.ret, &memo).hash(&mut h);
                    }
                    ExpandedAliasType::Array { element, nullable } => {
                        nullable.hash(&mut h);
                        child_hash(element, &memo).hash(&mut h);
                    }
                    ExpandedAliasType::Primitive(p) => p.hash(&mut h),
                    ExpandedAliasType::DefinitelyNonNull(inner) => {
                        child_hash(inner, &memo).hash(&mut h);
                    }
                    ExpandedAliasType::Error(err) => err.hash(&mut h),
                }
                memo.insert(ptr, h.finish());
            }
        }
    }
    memo.get(&(root as *const _)).copied().unwrap_or(0)
}

/// Resolved declaration of a Kotlin typealias: its declared type parameter
/// names paired with its expanded right-hand side.
#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct ExpandedAlias<'db> {
    /// Declared type parameter names of the alias.
    pub type_params: Arc<[Name]>,
    /// Expanded right-hand side with resolved class and enclosing identities.
    pub body: Arc<ExpandedAliasType<'db>>,
}

/// An expansion in progress. An exceeded bound is the only error: it halts the
/// whole expansion, where any other [`AliasError`] is a node of its result.
pub(super) type Expansion<'db> = Result<Arc<ExpandedAliasType<'db>>, AliasError>;

/// Shared node and depth budget for constructing or substituting an
/// [`ExpandedAliasType`] DAG.
pub(super) struct ExpansionBudget {
    remaining_nodes: usize,
    remaining_depth: usize,
}

impl ExpansionBudget {
    pub(super) fn new() -> Self {
        Self {
            remaining_nodes: MAX_ALIAS_EXPANSION_NODES,
            remaining_depth: MAX_ALIAS_EXPANSION_DEPTH,
        }
    }

    /// Takes one node, `false` when none is left.
    pub(super) fn allocate(&mut self) -> bool {
        take_one(&mut self.remaining_nodes)
    }

    /// Enters one nested alias application, `false` at the deepest one.
    pub(super) fn enter_depth(&mut self) -> bool {
        take_one(&mut self.remaining_depth)
    }

    pub(super) fn leave_depth(&mut self) {
        self.remaining_depth += 1;
    }
}

fn take_one(remaining: &mut usize) -> bool {
    let next = remaining.checked_sub(1);
    *remaining = next.unwrap_or(0);
    next.is_some()
}

impl<'db> ExpandedAliasType<'db> {
    /// Returns this type made nullable when `use_site` is
    /// [`Nullability::Nullable`], leaving primitive and error types as they
    /// are. `T & Any` made nullable is `T?`.
    pub fn or_nullable(self: &Arc<Self>, use_site: Nullability) -> Arc<Self> {
        if use_site != Nullability::Nullable {
            return Arc::clone(self);
        }
        match self.as_ref() {
            Self::Class {
                type_id,
                args,
                outer,
                nullable,
            } => {
                if *nullable == Nullability::Nullable {
                    return Arc::clone(self);
                }
                Arc::new(Self::Class {
                    type_id: *type_id,
                    args: Arc::clone(args),
                    outer: outer.as_ref().map(Arc::clone),
                    nullable: Nullability::Nullable,
                })
            }
            Self::AliasParam {
                index,
                name,
                nullable,
            } => {
                if *nullable == Nullability::Nullable {
                    return Arc::clone(self);
                }
                Arc::new(Self::AliasParam {
                    index: *index,
                    name: name.clone(),
                    nullable: Nullability::Nullable,
                })
            }
            Self::EnclosingTypeParam {
                owner,
                index,
                name,
                nullable,
            } => {
                if *nullable == Nullability::Nullable {
                    return Arc::clone(self);
                }
                Arc::new(Self::EnclosingTypeParam {
                    owner: *owner,
                    index: *index,
                    name: name.clone(),
                    nullable: Nullability::Nullable,
                })
            }
            Self::Function(func) => {
                if func.nullable == Nullability::Nullable {
                    return Arc::clone(self);
                }
                let mut cloned = func.as_ref().clone();
                cloned.nullable = Nullability::Nullable;
                Arc::new(Self::Function(Arc::new(cloned)))
            }
            Self::Array { element, nullable } => {
                if *nullable == Nullability::Nullable {
                    return Arc::clone(self);
                }
                Arc::new(Self::Array {
                    element: Arc::clone(element),
                    nullable: Nullability::Nullable,
                })
            }
            Self::DefinitelyNonNull(inner) => inner.or_nullable(use_site),
            Self::Primitive(_) | Self::Error(_) => Arc::clone(self),
        }
    }

    /// The class the type is of, whatever its nullability; `None` for a
    /// function type, a type parameter, and an error.
    pub fn class_id(&self) -> Option<TypeId<'db>> {
        match self {
            Self::Class { type_id, .. } => Some(*type_id),
            Self::DefinitelyNonNull(inner) => inner.class_id(),
            _ => None,
        }
    }

    /// Returns the error reason if this node is [`Self::Error`].
    pub fn error_kind(&self) -> Option<AliasError> {
        match self {
            Self::Error(err) => Some(*err),
            _ => None,
        }
    }

    /// Count the number of distinct `Arc` nodes reachable in this DAG.
    pub fn unique_node_count(self: &Arc<Self>) -> usize {
        let mut seen: FxHashSet<*const Self> = FxHashSet::default();
        let mut stack: Vec<&Arc<Self>> = vec![self];
        while let Some(node) = stack.pop() {
            if seen.insert(Arc::as_ptr(node)) {
                node.for_each_child(|child| stack.push(child));
            }
        }
        seen.len()
    }

    /// Compute the maximum nesting depth of this DAG in time linear in its
    /// unique node count.
    pub fn max_depth(self: &Arc<Self>) -> usize {
        dag_depth(self)
    }

    /// Returns `true` when this DAG fits within [`MAX_ALIAS_EXPANSION_NODES`]
    /// and [`MAX_ALIAS_EXPANSION_DEPTH`].
    pub(super) fn within_bounds(self: &Arc<Self>) -> bool {
        self.unique_node_count() <= MAX_ALIAS_EXPANSION_NODES
            && self.max_depth() <= MAX_ALIAS_EXPANSION_DEPTH
    }

    /// Project this resolved alias expansion into a [`TypeRef`] tree for
    /// callers that still consume [`TypeRef`], retaining enclosing type
    /// arguments in `qualifier_args` and enforcing [`MAX_TYPE_REF_NODES`].
    pub fn to_type_ref(&self, db: &dyn Db) -> TypeRef {
        let mut remaining = MAX_TYPE_REF_NODES;
        project_type_ref(db, self, &mut remaining).unwrap_or(TypeRef::Error)
    }

    /// This expansion, with the error of an exceeded bound taken out of the
    /// type, so that it halts the expansion that reads it.
    pub(super) fn or_halt(self: Arc<Self>) -> Expansion<'db> {
        match self.as_ref() {
            Self::Error(AliasError::LimitExceeded) => Err(AliasError::LimitExceeded),
            _ => Ok(self),
        }
    }

    /// Passes each type this one holds directly to `visit`.
    pub(super) fn for_each_child<'a>(&'a self, mut visit: impl FnMut(&'a Arc<Self>)) {
        match self {
            Self::Class { args, outer, .. } => {
                outer.iter().for_each(&mut visit);
                args.iter().filter_map(ExpandedTypeArg::ty).for_each(visit);
            }
            Self::Function(func) => {
                func.context.iter().for_each(&mut visit);
                func.receiver.iter().for_each(&mut visit);
                func.params.iter().for_each(&mut visit);
                visit(&func.ret);
            }
            Self::Array { element, .. } | Self::DefinitelyNonNull(element) => visit(element),
            Self::AliasParam { .. }
            | Self::EnclosingTypeParam { .. }
            | Self::Primitive(_)
            | Self::Error(_) => {}
        }
    }
}

fn dag_depth(root: &Arc<ExpandedAliasType<'_>>) -> usize {
    enum Step<'a, 'db> {
        Enter(&'a Arc<ExpandedAliasType<'db>>),
        Leave(&'a Arc<ExpandedAliasType<'db>>),
    }
    let mut memo: FxHashMap<*const ExpandedAliasType<'_>, usize> = FxHashMap::default();
    let mut stack: Vec<Step<'_, '_>> = vec![Step::Enter(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(node) => {
                if !memo.contains_key(&Arc::as_ptr(node)) {
                    stack.push(Step::Leave(node));
                    node.for_each_child(|child| stack.push(Step::Enter(child)));
                }
            }
            Step::Leave(node) => {
                let mut depth = 0;
                node.for_each_child(|child| {
                    depth = depth.max(1 + memo.get(&Arc::as_ptr(child)).copied().unwrap_or(0));
                });
                memo.insert(Arc::as_ptr(node), depth);
            }
        }
    }
    memo.get(&Arc::as_ptr(root)).copied().unwrap_or(0)
}
