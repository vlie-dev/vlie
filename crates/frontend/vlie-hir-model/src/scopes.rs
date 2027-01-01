// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope data structures for function-level name resolution.
//!
//! Defined here in `vlie-hir-queries` (where they are built by the lowering pass) and
//! re-exported by `vlie-name-resolution` so that resolution consumers have a single
//! dependency. This placement avoids a circular crate dependency:
//! `vlie-hir-queries` ← `vlie-name-resolution`, not the other way around.

use la_arena::Arena;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::TypeId;

use crate::scope_index::ScopeIndex;
use crate::{Binding, BindingId, ExprId, StmtId};

/// Index into the `BodyScopes::scopes` arena.
pub type ScopeIdx<'db> = la_arena::Idx<ScopeData<'db>>;

#[derive(Clone, PartialEq, Eq)]
/// Scope tree for a single function body.
///
/// Built during HIR lowering; returned inside `BodyWithSourceMap`.
/// Maps every `ExprId` and `StmtId` to the innermost scope that encloses it.
///
/// Scope indices are relative to this arena. Callers must supply indices from
/// this body. The same numeric index can name a different scope in another body.
///
/// The tree is indexed by binding name when it is built, by
/// [`BodyScopes::new`] or [`BodyScopes::without_bindings_of`], so
/// [`BodyScopes::bindings_named`] answers in time independent of the tree's
/// depth. The tree is read-only once built: a changed tree is a new one
/// built through those constructors, which index it again.
pub struct BodyScopes<'db> {
    /// Arena holding all scope nodes. Indexing an arena panics on an index
    /// of another body, so readers go through [`BodyScopes::get`],
    /// [`BodyScopes::enclosing`] and [`BodyScopes::iter`].
    scopes: Arena<ScopeData<'db>>,
    /// Maps each expression to the scope in which it appears.
    pub expr_scopes: FxHashMap<ExprId<'db>, ScopeIdx<'db>>,
    /// Maps each statement to the scope in which it appears.
    pub stmt_scopes: FxHashMap<StmtId<'db>, ScopeIdx<'db>>,
    /// The root (function) scope — always `ScopeKind::Function`.
    pub root: ScopeIdx<'db>,
    /// The scope each class of `Body::local_classes` is declared in, whose
    /// locals it can capture. A class declared inside another one or inside
    /// an anonymous class has the scope of the outermost.
    pub local_class_scopes: Box<[ScopeIdx<'db>]>,
    /// `scopes` indexed by binding name.
    index: ScopeIndex<'db>,
    /// The bindings the `TryResource` scopes hold, gathered with the index.
    try_resources: FxHashSet<BindingId<'db>>,
    /// The bindings that name Kotlin local functions, which are no
    /// variables. Lowering sets them.
    pub local_functions: FxHashSet<BindingId<'db>>,
}

impl<'db> BodyScopes<'db> {
    /// The scopes that are `scope` or enclose it and declare a binding
    /// named `name`, nearest first, each with the binding of that name it
    /// declares last, which shadows an earlier one in the same scope. This
    /// is the walk from `scope` to the root that keeps the scopes declaring
    /// `name`, answered from the name's declarations alone. An out-of-bounds
    /// index yields nothing.
    pub fn bindings_named(
        &self,
        scope: ScopeIdx<'db>,
        name: &str,
    ) -> impl Iterator<Item = (ScopeIdx<'db>, BindingId<'db>)> + '_ {
        self.index.bindings_named(scope, name)
    }

    /// [`BodyScopes::bindings_named`] without the Kotlin local functions:
    /// the declarations a name read or written with no call can mean, since
    /// a function of the name hides no variable.
    pub fn variables_named(
        &self,
        scope: ScopeIdx<'db>,
        name: &str,
    ) -> impl Iterator<Item = (ScopeIdx<'db>, BindingId<'db>)> + '_ {
        self.bindings_named(scope, name)
            .filter(|(_, binding)| !self.is_local_function(*binding))
    }

    /// Whether `binding` names a Kotlin local function.
    pub fn is_local_function(&self, binding: BindingId<'db>) -> bool {
        self.local_functions.contains(&binding)
    }

    /// The lambda-body scopes that are `scope` or enclose it, nearest first,
    /// read from the index, so the walk costs the lambdas around `scope` and
    /// never the scopes between them.
    pub fn lambda_scopes(&self, scope: ScopeIdx<'db>) -> impl Iterator<Item = ScopeIdx<'db>> + '_ {
        self.index.lambda_scopes(scope)
    }

    /// The nearest scope that is `scope` or encloses it and opens a block of
    /// its own, any kind but [`ScopeKind::Pattern`] and
    /// [`ScopeKind::Declaration`] and Kotlin declaration continuations, read from the index.
    pub fn block_scope(&self, scope: ScopeIdx<'db>) -> Option<ScopeIdx<'db>> {
        self.index.block_scope(scope)
    }

    /// Whether `outer` encloses `scope` and is not `scope` itself.
    pub fn strictly_encloses(&self, outer: ScopeIdx<'db>, scope: ScopeIdx<'db>) -> bool {
        outer != scope && self.encloses(outer, scope)
    }

    /// The scope at this arena index, or `None` if it is out of bounds.
    pub fn get(&self, scope: ScopeIdx<'db>) -> Option<&ScopeData<'db>> {
        let in_arena = (u32::from(scope.into_raw()) as usize) < self.scopes.len();
        in_arena.then(|| &self.scopes[scope])
    }

    /// The scopes that are `scope` or enclose it, nearest first. An
    /// out-of-bounds index yields nothing.
    pub fn enclosing(
        &self,
        scope: ScopeIdx<'db>,
    ) -> impl Iterator<Item = (ScopeIdx<'db>, &ScopeData<'db>)> + '_ {
        let at = |scope| Some((scope, self.get(scope)?));
        std::iter::successors(at(scope), move |(_, data)| at(data.parent()?))
            .take(self.scopes.len())
    }

    /// Every scope of the tree, in arena order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (ScopeIdx<'db>, &ScopeData<'db>)> + '_ {
        self.scopes.iter()
    }

    /// The scope `expr` sits in: the root for an expression the tree
    /// records no scope for.
    pub fn scope_of(&self, expr: ExprId<'db>) -> ScopeIdx<'db> {
        self.expr_scopes.get(&expr).copied().unwrap_or(self.root)
    }

    /// The local variable that `name` names at `expr`: the one declared last
    /// in the nearest scope declaring one of the name.
    pub fn local_named(&self, expr: ExprId<'db>, name: &str) -> Option<BindingId<'db>> {
        let (_, binding) = self.variables_named(self.scope_of(expr), name).next()?;
        Some(binding)
    }

    /// Whether `outer` is `scope` or one of the scopes enclosing it.
    pub fn encloses(&self, outer: ScopeIdx<'db>, scope: ScopeIdx<'db>) -> bool {
        self.index.encloses(outer, scope)
    }

    /// This tree with the bindings of each scope of `emptied` removed, as
    /// name resolution reads a tree some of whose scopes are out of force.
    /// `bindings` is the arena the tree's bindings index.
    pub fn without_bindings_of(
        &self,
        emptied: &[ScopeIdx<'db>],
        bindings: &Arena<Binding<'db>>,
    ) -> Self {
        if !emptied
            .iter()
            .any(|&scope| self.get(scope).is_some_and(|s| !s.bindings.is_empty()))
        {
            return self.clone();
        }
        let mut scopes = self.scopes.clone();
        for &scope in emptied {
            if self.get(scope).is_some() {
                scopes[scope].bindings.clear();
            }
        }
        Self {
            local_class_scopes: self.local_class_scopes.clone(),
            local_functions: self.local_functions.clone(),
            ..Self::new(
                scopes,
                self.expr_scopes.clone(),
                self.stmt_scopes.clone(),
                self.root,
                bindings,
            )
        }
    }

    /// Whether `binding` is a resource a Java try-with-resources statement
    /// declares in its header (JLS 14.20.3).
    pub fn is_try_resource(&self, binding: BindingId<'db>) -> bool {
        self.try_resources.contains(&binding)
    }

    /// The scope tree of `scopes`, rooted at `root`, whose bindings
    /// `bindings` holds, indexed by binding name.
    pub fn new(
        scopes: Arena<ScopeData<'db>>,
        expr_scopes: FxHashMap<ExprId<'db>, ScopeIdx<'db>>,
        stmt_scopes: FxHashMap<StmtId<'db>, ScopeIdx<'db>>,
        root: ScopeIdx<'db>,
        bindings: &Arena<Binding<'db>>,
    ) -> Self {
        let index = ScopeIndex::new(&scopes, bindings);
        let try_resources = scopes
            .iter()
            .filter(|(_, scope)| scope.kind == ScopeKind::TryResource)
            .flat_map(|(_, scope)| scope.bindings.iter().copied())
            .collect();
        Self {
            scopes,
            expr_scopes,
            stmt_scopes,
            root,
            local_class_scopes: Box::new([]),
            index,
            try_resources,
            local_functions: FxHashSet::default(),
        }
    }

    /// An empty scope tree — used for bodies that could not be lowered.
    pub fn empty() -> Self {
        let mut scopes: Arena<ScopeData<'db>> = Arena::new();
        let root = scopes.alloc(ScopeData {
            parent: None,
            kind: ScopeKind::Function,
            bindings: SmallVec::new(),
            introduced_by: None,
            declaration_continuation: false,
        });
        Self::new(
            scopes,
            FxHashMap::default(),
            FxHashMap::default(),
            root,
            &Arena::new(),
        )
    }
}

/// One scope node in the scope tree.
#[derive(Clone, PartialEq, Eq)]
pub struct ScopeData<'db> {
    /// Enclosing scope, or `None` for the root `Function` scope. Read
    /// outside this crate through [`ScopeData::parent`], which counts the
    /// step.
    pub parent: Option<ScopeIdx<'db>>,
    /// What kind of syntactic construct created this scope.
    pub kind: ScopeKind,
    /// Bindings introduced directly in this scope.
    pub bindings: SmallVec<[BindingId<'db>; 4]>,
    /// The scope introduces declarations in the current lexical block.
    /// Kotlin's statement scopes retain `Block` as their scope kind.
    pub declaration_continuation: bool,
    /// For a Java `Pattern` scope opened after a statement, the JLS 6.3.2
    /// rule that decides whether the statement introduces the scope's
    /// bindings into the rest of its block. `None` for a scope that is
    /// always in force.
    pub introduced_by: Option<PatternIntroduction<'db>>,
}

impl<'db> ScopeData<'db> {
    /// The enclosing scope, or `None` for the root `Function` scope. Each
    /// call is a step of a walk outward that the scope index doesn't answer,
    /// counted as `scope_steps`: a walk from each of a body's statements to
    /// its root costs the body's size squared, which the index's lookups
    /// avoid.
    pub fn parent(&self) -> Option<ScopeIdx<'db>> {
        crate::counters::SCOPE_STEPS.incr();
        self.parent
    }
}

/// When a Java statement introduces pattern variables into the statements
/// after it (JLS 6.3.2). The rule reads whether statements can complete
/// normally (JLS 14.22), which takes constant expressions and so name
/// resolution, so lowering records the rule and `vlie-name-resolution` decides it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternIntroduction<'db> {
    /// The rule of the statement itself.
    pub rule: IntroductionRule<'db>,
    /// The labeled statements wrapping it, innermost first: a labeled
    /// statement introduces what its statement does only when no reachable
    /// `break` targets it (JLS 6.3.2.7).
    pub labeled: SmallVec<[ExprId<'db>; 1]>,
}

/// The statement-specific half of a [`PatternIntroduction`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IntroductionRule<'db> {
    /// An `if` (JLS 6.3.2.2): in force when `abrupt` can't complete normally
    /// and `normal`, the other branch if there is one, can.
    If {
        /// The branch that must not complete normally.
        abrupt: ExprId<'db>,
        /// The branch that must complete normally, absent for an `if`
        /// without `else`.
        normal: Option<ExprId<'db>>,
    },
    /// A `while`, `do` or basic `for` loop (JLS 6.3.2.3 to 6.3.2.5): in
    /// force when no reachable `break` targets the loop.
    Loop(ExprId<'db>),
}

/// The syntactic construct that opened a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScopeKind {
    /// Top-level function or constructor scope (parameters live here).
    Function,
    /// `{ }` block: Java block statement, Kotlin block body, anonymous init block.
    Block,
    /// The rest of a Java block or switch block after a local variable
    /// declaration, where the local is in scope (JLS 6.3). It is no block of
    /// its own: a pattern variable declared in it beside a case label's or a
    /// condition's of its name is javac's `match.binding.exists`, not
    /// `already.defined`.
    Declaration,
    /// Java/Kotlin `for`-loop iteration variable scope.
    For,
    /// Kotlin lambda literal — may introduce an implicit `it` binding.
    Lambda,
    /// Kotlin `when` expression — the subject binding (if any) lives here.
    When,
    /// `catch` clause — the caught-exception binding lives here.
    Catch,
    /// Java `try`-with-resources — resource bindings live here.
    TryResource,
    /// Java pattern variable scope (JLS 6.3.1, 6.3.2): the bindings an
    /// operand, a branch, a loop body or the rest of a block sees. A
    /// pattern's own bindings are declared in one too, so no enclosing
    /// scope holds them until a rule puts them there.
    Pattern,
}

/// A Kotlin implicit `this` receiver a function's declaration gives its body.
/// A function literal's receiver is the type inference gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImplicitReceiver<'db> {
    /// The type of the receiver.
    pub type_id: TypeId<'db>,
    /// The `this@Label` label, if the receiver is labeled.
    pub label: Option<SmolStr>,
    /// Whether this is a dispatch receiver or extension receiver.
    pub kind: ImplicitReceiverKind,
}

/// Discriminates dispatch vs. extension implicit receivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImplicitReceiverKind {
    /// `this` inside a class body or dispatch lambda.
    Dispatch,
    /// `this` for extension functions or extension lambdas.
    Extension,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_body_scopes_has_function_root() {
        let scopes: BodyScopes<'_> = BodyScopes::empty();
        assert_eq!(scopes.scopes[scopes.root].kind, ScopeKind::Function);
        assert!(scopes.scopes[scopes.root].parent.is_none());
    }

    /// An expression looked up in the scopes of another body, as one of a
    /// lambda or local class can be, names a scope this tree doesn't have.
    #[test]
    fn a_scope_of_another_body_is_empty_not_a_panic() {
        let scopes: BodyScopes<'_> = BodyScopes::empty();
        let foreign = ScopeIdx::from_raw(la_arena::RawIdx::from(7));
        assert!(scopes.get(foreign).is_none());
        assert_eq!(scopes.enclosing(foreign).count(), 0);
        assert_eq!(scopes.bindings_named(foreign, "x").count(), 0);
        assert!(!scopes.encloses(scopes.root, foreign));
        assert_eq!(scopes.enclosing(scopes.root).count(), 1);
    }

    #[test]
    fn scope_kind_eq() {
        assert_eq!(ScopeKind::Block, ScopeKind::Block);
        assert_ne!(ScopeKind::Block, ScopeKind::Lambda);
    }

    #[test]
    fn cyclic_parent_scope_terminates() {
        let mut scopes: Arena<ScopeData<'_>> = Arena::new();
        let s0 = scopes.alloc(ScopeData {
            parent: None,
            kind: ScopeKind::Function,
            bindings: SmallVec::new(),
            introduced_by: None,
            declaration_continuation: false,
        });
        let s1 = scopes.alloc(ScopeData {
            parent: Some(s0),
            kind: ScopeKind::Block,
            bindings: SmallVec::new(),
            introduced_by: None,
            declaration_continuation: false,
        });
        scopes[s0].parent = Some(s1);
        let tree = BodyScopes::new(
            scopes,
            FxHashMap::default(),
            FxHashMap::default(),
            s0,
            &Arena::new(),
        );
        assert_eq!(tree.enclosing(s0).count(), 2);
    }
}
