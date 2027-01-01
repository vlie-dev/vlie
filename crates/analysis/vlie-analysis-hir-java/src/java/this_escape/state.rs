// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit worklist, call-frame, and per-class analysis state for Java
//! `this`-escape analysis (`J24011`).

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_item_tree::ItemTree;
use vlie_hir_queries::{BindingId, DefKind, Expr, ExprId, ForEachOp, FunctionLoc, StmtId};
use vlie_salsa::{Db, FileId, TypeId};

use super::refs::{RefSet, RefVal};
use super::{CstRoot, StackFrame, SupertypeCache, WarningOrigin};

/// A candidate warning recorded during abstract evaluation.
#[derive(Clone, Debug)]
pub(super) struct Warning<'db> {
    pub(super) origin: WarningOrigin<'db>,
    pub(super) stack: Vec<StackFrame<'db>>,
}

/// Active call-stack signature used to break interprocedural recursion.
pub(super) struct ActiveCall<'db> {
    pub(super) func: FunctionLoc<'db>,
    pub(super) this_refs: Vec<RefVal<'db>>,
    pub(super) var_refs: Vec<(BindingId<'db>, RefVal<'db>)>,
}

/// Resolved target for an in-scope method or constructor invocation.
#[derive(Copy, Clone, Debug)]
pub(super) struct InScopeCallee<'db> {
    pub(super) func: FunctionLoc<'db>,
    pub(super) owner: TypeId<'db>,
    pub(super) is_constructor: bool,
}

/// What a callee frame does with its return value when [`Step::ExitBody`] runs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ReturnMode {
    /// Push the callee's return references onto the caller's value stack.
    PushToCaller,
    /// Discard the callee's return references.
    Discard,
}

/// Loop shape repeated to fixed-point convergence by [`Step::LoopEnd`].
#[derive(Copy, Clone, Debug)]
pub(super) enum LoopKind<'db> {
    /// Basic `for` statement lowered as a block (`SyntaxKind::FOR_STMT`).
    ForBlock(ExprId<'db>),
    /// `while`, `do-while`, or enhanced `for` `Expr::Loop`.
    Loop {
        body: ExprId<'db>,
        step: Option<ExprId<'db>>,
    },
}

/// Saved state for deferred evaluation of a lambda or method reference.
pub(super) struct DeferredState<'db> {
    pub(super) prev_warnings: usize,
    pub(super) prev_refs: RefSet<'db>,
}

/// Deferred work item for running one field initializer or initializer block.
pub(super) struct InitializerTask<'db> {
    pub(super) init_func: FunctionLoc<'db>,
    pub(super) class_id: TypeId<'db>,
    pub(super) this_refs: Vec<RefVal<'db>>,
    pub(super) super_site: rowan::TextRange,
    pub(super) suppressible: bool,
}

/// One step on the explicit evaluator worklist.
pub(super) enum Step<'db> {
    Expr(ExprId<'db>),
    Stmt(StmtId<'db>),
    PushEmpty,
    Discard,
    BindLocal(BindingId<'db>),
    FinishAssign(ExprId<'db>),
    FinishIf {
        has_else: bool,
        is_ternary: bool,
    },
    LoopEnd {
        kind: LoopKind<'db>,
        before: (usize, usize, usize, usize),
    },
    MatchArmEnd {
        is_expression: bool,
    },
    FinishMatch {
        outer_yields: Vec<RefVal<'db>>,
    },
    FinishYield,
    FinishReturn,
    FinishThrow(ExprId<'db>),
    FinishArrayInit {
        count: usize,
    },
    FinishIndex(ExprId<'db>),
    FinishForEach {
        id: ExprId<'db>,
        source: ExprId<'db>,
        op: ForEachOp,
    },
    FinishDeferred(Box<DeferredState<'db>>),
    FinishMethodRef {
        id: ExprId<'db>,
        has_receiver: bool,
    },
    FinishCall {
        id: ExprId<'db>,
        has_receiver: bool,
        arg_count: usize,
    },
    FinishNew {
        id: ExprId<'db>,
        has_outer: bool,
        arg_count: usize,
    },
    FinishNewAnonymous {
        id: ExprId<'db>,
        anonymous_type_id: TypeId<'db>,
        has_outer: bool,
        arg_count: usize,
    },
    RunInitializer(Box<InitializerTask<'db>>),
    ExitBody,
}

const _: () = assert!(std::mem::size_of::<Step<'_>>() <= 48);

/// One active body frame on the explicit call stack.
pub(super) struct CallFrame<'db> {
    pub(super) func: FunctionLoc<'db>,
    pub(super) bwsm: Arc<vlie_hir_queries::BodyWithSourceMap<'db>>,
    pub(super) inference: Arc<vlie_hir_queries::InferenceResult<'db>>,
    pub(super) class: TypeId<'db>,
    pub(super) is_constructor: bool,
    pub(super) is_initializer: bool,
    pub(super) ran_initializers: bool,
    pub(super) refs: RefSet<'db>,
    pub(super) values: Vec<Vec<RefVal<'db>>>,
    pub(super) pushed_call_stack: bool,
    pub(super) pushed_active: bool,
    pub(super) return_mode: ReturnMode,
}

impl<'db> CallFrame<'db> {
    pub(super) fn local(&self, id: ExprId<'db>) -> Option<BindingId<'db>> {
        match &self.bwsm.body.exprs[id] {
            Expr::LocalRef(binding) => Some(*binding),
            Expr::Path(_) => match self.inference.path_resolutions.get(id)?.kind {
                DefKind::Local {
                    body_owner,
                    binding,
                } if body_owner == self.func => Some(binding),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn suppressible(&self, target_class: Option<TypeId<'db>>) -> bool {
        self.is_initializer || (self.is_constructor && Some(self.class) == target_class)
    }

    pub(super) fn push_val(&mut self, value: Vec<RefVal<'db>>) {
        self.values.push(value);
    }

    pub(super) fn pop_val(&mut self) -> Vec<RefVal<'db>> {
        self.values.pop().unwrap_or_default()
    }
}

/// Parameters for entering a body frame on the explicit call stack.
pub(super) struct BodyEntry<'db> {
    pub(super) func: FunctionLoc<'db>,
    pub(super) class: TypeId<'db>,
    pub(super) is_constructor: bool,
    pub(super) is_initializer: bool,
    pub(super) refs: RefSet<'db>,
    pub(super) pushed_call_stack: bool,
    pub(super) pushed_active: bool,
    pub(super) return_mode: ReturnMode,
}

/// Cached per-class overridden-method map from `vlie_inference_bodies::overridden_methods`.
pub(super) type OverridesCache<'db> =
    FxHashMap<TypeId<'db>, Option<FxHashMap<u32, Vec<(TypeId<'db>, u32)>>>>;

/// Analysis state for one top-level class.
pub(super) struct Scope<'a, 'db> {
    pub(super) db: &'db dyn Db,
    pub(super) file_id: FileId,
    pub(super) tree: &'a ItemTree,
    pub(super) root: CstRoot<'a>,
    pub(super) top_name: SmolStr,
    pub(super) target_class: Option<TypeId<'db>>,
    pub(super) frames: Vec<CallFrame<'db>>,
    pub(super) steps: Vec<Step<'db>>,
    pub(super) call_stack: Vec<StackFrame<'db>>,
    pub(super) active: Vec<ActiveCall<'db>>,
    pub(super) warnings: Vec<Warning<'db>>,
    pub(super) supertypes: SupertypeCache<'db>,
    pub(super) non_public_cache: FxHashMap<TypeId<'db>, bool>,
    pub(super) overrides_cache: OverridesCache<'db>,
}

impl<'a, 'db> Scope<'a, 'db> {
    pub(super) fn new(
        db: &'db dyn Db,
        file_id: FileId,
        tree: &'a ItemTree,
        root: CstRoot<'a>,
        top_name: SmolStr,
    ) -> Self {
        Self {
            db,
            file_id,
            tree,
            root,
            top_name,
            target_class: None,
            frames: Vec::new(),
            steps: Vec::new(),
            call_stack: Vec::new(),
            active: Vec::new(),
            warnings: Vec::new(),
            supertypes: FxHashMap::default(),
            non_public_cache: FxHashMap::default(),
            overrides_cache: FxHashMap::default(),
        }
    }

    pub(super) fn into_warnings(self) -> Vec<Warning<'db>> {
        self.warnings
    }
}
