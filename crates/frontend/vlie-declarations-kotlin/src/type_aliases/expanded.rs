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

use super::subst::subst_dag;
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
    /// An intersection type (`A & B`).
    Intersection(Arc<[Arc<ExpandedAliasType<'db>>]>),
    /// Recovery node for an unresolved, cyclic, or budget-exceeded expansion.
    Error(AliasError),
}

const _: () = assert!(std::mem::size_of::<ExpandedAliasType<'_>>() <= 64);

impl<'db> PartialEq for ExpandedAliasType<'db> {
    fn eq(&self, other: &Self) -> bool {
        self.compare(other, |a, b| a == b, false)
    }
}

impl<'db> ExpandedAliasType<'db> {
    pub(super) fn equivalent_in_view(
        &self,
        db: &dyn Db,
        view: vlie_declaration_index::decl_queries::ClassViewKey<'db>,
        other: &Self,
    ) -> bool {
        self.compare(
            other,
            |a, b| {
                vlie_declaration_index::canonical_in_view(db, view, a)
                    == vlie_declaration_index::canonical_in_view(db, view, b)
            },
            true,
        )
    }

    fn compare(
        &self,
        other: &Self,
        same_class: impl Fn(TypeId<'db>, TypeId<'db>) -> bool,
        signature: bool,
    ) -> bool {
        if !signature && std::ptr::eq(self, other) {
            return true;
        }
        let mut seen: FxHashSet<(*const Self, *const Self)> = FxHashSet::default();
        let mut stack: Vec<(&Self, &Self)> = vec![(self, other)];
        while let Some((lhs, rhs)) = stack.pop() {
            if (!signature && std::ptr::eq(lhs, rhs)) || !seen.insert((lhs, rhs)) {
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
                    if !same_class(*a_id, *b_id) || a_null != b_null || a_args.len() != b_args.len()
                    {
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
                    if !same_class(*a_owner, *b_owner)
                        || a_idx != b_idx
                        || a_name != b_name
                        || a_null != b_null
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
                (Self::Intersection(a), Self::Intersection(b)) => {
                    if a.len() != b.len() {
                        return false;
                    }
                    for (ap, bp) in a.iter().zip(b.iter()) {
                        stack.push((ap.as_ref(), bp.as_ref()));
                    }
                }
                (Self::Error(a), Self::Error(b)) => {
                    if signature || a != b {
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
    let mut in_progress: FxHashSet<*const ExpandedAliasType<'_>> = FxHashSet::default();

    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(node) => {
                let ptr: *const ExpandedAliasType<'_> = node;
                if memo.contains_key(&ptr) || !in_progress.insert(ptr) {
                    continue;
                }
                stack.push(Step::Leave(node));
                match node {
                    ExpandedAliasType::Class { args, outer, .. } => {
                        if let Some(o) = outer {
                            stack.push(Step::Enter(o));
                        }
                        for arg in args.iter().rev() {
                            if let ExpandedTypeArg::Invariant(t)
                            | ExpandedTypeArg::Covariant(t)
                            | ExpandedTypeArg::Contravariant(t) = arg
                            {
                                stack.push(Step::Enter(t));
                            }
                        }
                    }
                    ExpandedAliasType::Function(func) => {
                        stack.push(Step::Enter(&func.ret));
                        for p in func.params.iter().rev() {
                            stack.push(Step::Enter(p));
                        }
                        if let Some(r) = &func.receiver {
                            stack.push(Step::Enter(r));
                        }
                        for c in func.context.iter().rev() {
                            stack.push(Step::Enter(c));
                        }
                    }
                    ExpandedAliasType::Array { element, .. }
                    | ExpandedAliasType::DefinitelyNonNull(element) => {
                        stack.push(Step::Enter(element));
                    }
                    ExpandedAliasType::Intersection(parts) => {
                        for p in parts.iter().rev() {
                            stack.push(Step::Enter(p));
                        }
                    }
                    ExpandedAliasType::AliasParam { .. }
                    | ExpandedAliasType::EnclosingTypeParam { .. }
                    | ExpandedAliasType::Primitive(_)
                    | ExpandedAliasType::Error(_) => {}
                }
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
                    ExpandedAliasType::Intersection(parts) => {
                        parts.len().hash(&mut h);
                        for p in parts.iter() {
                            child_hash(p, &memo).hash(&mut h);
                        }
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

    pub(super) fn allocate(&mut self) -> bool {
        if let Some(next) = self.remaining_nodes.checked_sub(1) {
            self.remaining_nodes = next;
            true
        } else {
            false
        }
    }

    pub(super) fn enter_depth(&mut self) -> bool {
        if let Some(next) = self.remaining_depth.checked_sub(1) {
            self.remaining_depth = next;
            true
        } else {
            false
        }
    }

    pub(super) fn leave_depth(&mut self) {
        self.remaining_depth += 1;
    }
}

impl<'db> ExpandedAliasType<'db> {
    /// Returns this type made nullable when `use_site` is
    /// [`Nullability::Nullable`], `T & Any` as `T?`, leaving primitive,
    /// intersection and error types as they are.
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
            Self::Primitive(_) | Self::Intersection(_) | Self::Error(_) => Arc::clone(self),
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

    /// Substitute `alias_args` for [`Self::AliasParam`] occurrences throughout
    /// this DAG, preserving structural sharing through pointer memoization and
    /// enforcing [`MAX_ALIAS_EXPANSION_NODES`].
    pub fn substitute(
        self: &Arc<Self>,
        alias_args: &[ExpandedTypeArg<'db>],
        use_nullability: Nullability,
    ) -> Arc<Self> {
        let mut budget = ExpansionBudget::new();
        self.substitute_with_budget(alias_args, use_nullability, &mut budget)
    }

    pub(super) fn substitute_with_budget(
        self: &Arc<Self>,
        alias_args: &[ExpandedTypeArg<'db>],
        use_nullability: Nullability,
        budget: &mut ExpansionBudget,
    ) -> Arc<Self> {
        if alias_args.is_empty() && !self.contains_alias_param() {
            return self.or_nullable(use_nullability);
        }
        subst_dag(self, alias_args, use_nullability, budget)
    }

    /// Count the number of distinct `Arc` nodes reachable in this DAG.
    pub fn unique_node_count(self: &Arc<Self>) -> usize {
        let mut seen: FxHashSet<*const Self> = FxHashSet::default();
        let mut stack: Vec<Arc<Self>> = vec![Arc::clone(self)];
        while let Some(node) = stack.pop() {
            if !seen.insert(Arc::as_ptr(&node)) {
                continue;
            }
            push_children(&node, &mut stack);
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

    fn contains_alias_param(self: &Arc<Self>) -> bool {
        let mut seen: FxHashSet<*const Self> = FxHashSet::default();
        let mut stack: Vec<Arc<Self>> = vec![Arc::clone(self)];
        while let Some(node) = stack.pop() {
            if !seen.insert(Arc::as_ptr(&node)) {
                continue;
            }
            if matches!(node.as_ref(), Self::AliasParam { .. }) {
                return true;
            }
            push_children(&node, &mut stack);
        }
        false
    }
}

fn dag_depth<'db>(root: &Arc<ExpandedAliasType<'db>>) -> usize {
    enum Step<'db> {
        Enter(Arc<ExpandedAliasType<'db>>),
        Leave(Arc<ExpandedAliasType<'db>>),
    }
    let mut memo: FxHashMap<*const ExpandedAliasType<'db>, usize> = FxHashMap::default();
    let mut in_progress: FxHashSet<*const ExpandedAliasType<'db>> = FxHashSet::default();
    let mut stack: Vec<Step<'db>> = vec![Step::Enter(Arc::clone(root))];
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(node) => {
                let ptr = Arc::as_ptr(&node);
                if memo.contains_key(&ptr) || !in_progress.insert(ptr) {
                    continue;
                }
                let mut children = Vec::new();
                push_children(&node, &mut children);
                stack.push(Step::Leave(node));
                for child in children {
                    stack.push(Step::Enter(child));
                }
            }
            Step::Leave(node) => {
                let mut children = Vec::new();
                push_children(&node, &mut children);
                let depth = children
                    .iter()
                    .map(|c| 1 + memo.get(&Arc::as_ptr(c)).copied().unwrap_or(0))
                    .max()
                    .unwrap_or(0);
                memo.insert(Arc::as_ptr(&node), depth);
            }
        }
    }
    memo.get(&Arc::as_ptr(root)).copied().unwrap_or(0)
}

fn push_children<'db>(node: &ExpandedAliasType<'db>, stack: &mut Vec<Arc<ExpandedAliasType<'db>>>) {
    match node {
        ExpandedAliasType::Class { args, outer, .. } => {
            if let Some(outer) = outer {
                stack.push(Arc::clone(outer));
            }
            for arg in args.iter() {
                if let ExpandedTypeArg::Invariant(t)
                | ExpandedTypeArg::Covariant(t)
                | ExpandedTypeArg::Contravariant(t) = arg
                {
                    stack.push(Arc::clone(t));
                }
            }
        }
        ExpandedAliasType::Function(func) => {
            stack.extend(func.context.iter().cloned());
            if let Some(r) = &func.receiver {
                stack.push(Arc::clone(r));
            }
            stack.extend(func.params.iter().cloned());
            stack.push(Arc::clone(&func.ret));
        }
        ExpandedAliasType::Array { element, .. }
        | ExpandedAliasType::DefinitelyNonNull(element) => {
            stack.push(Arc::clone(element));
        }
        ExpandedAliasType::Intersection(parts) => {
            stack.extend(parts.iter().cloned());
        }
        ExpandedAliasType::AliasParam { .. }
        | ExpandedAliasType::EnclosingTypeParam { .. }
        | ExpandedAliasType::Primitive(_)
        | ExpandedAliasType::Error(_) => {}
    }
}
