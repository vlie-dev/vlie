// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Static single assignment (SSA) construction over the CFG.
//!
//! Builds pruned-ish SSA for the CFG's tracked locals using the classic Cytron
//! et al. algorithm: φ-functions are placed at the iterated dominance frontier
//! of each local's definition sites, then a dominator-tree walk renames every
//! read and write to a versioned [`SsaVar`].
//!
//! SSA gives every use exactly one reaching definition, which makes
//! def-use–based analyses (reaching definitions, sparse constant propagation,
//! redundant-null-check elimination) straightforward. [`reaching_definition`]
//! demonstrates the resulting sparse def-use lookup.

use std::fmt::Write as _;

use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};

use vlie_hir::{BindingId, ExprId};

use crate::cfg::{BasicBlockId, Cfg, CfgOp};
use crate::dominators::{DominanceFrontiers, Dominators};

/// A versioned local: `(local bit-index, SSA version)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SsaVar {
    pub local: usize,
    pub version: u32,
}

/// A φ-function merging a local's incoming versions at a control-flow join.
#[derive(Debug, Clone)]
pub struct Phi<'db> {
    pub local: BindingId<'db>,
    /// The SSA variable defined by this φ.
    pub dest: SsaVar,
    /// One `(predecessor, incoming version)` per predecessor block, in
    /// predecessor order.
    pub args: Vec<(BasicBlockId<'db>, SsaVar)>,
}

/// A renamed operation in SSA form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsaOp<'db> {
    Read(SsaVar, ExprId<'db>),
    Write(SsaVar, ExprId<'db>),
    /// A non-local operation, carried through unchanged.
    Other(ExprId<'db>),
}

/// One block's SSA contents.
#[derive(Debug, Clone, Default)]
pub struct SsaBlock<'db> {
    pub phis: Vec<Phi<'db>>,
    pub ops: Vec<SsaOp<'db>>,
}

/// SSA form of a [`Cfg`].
#[derive(Debug, Clone)]
pub struct SsaForm<'db> {
    pub doms: Dominators<'db>,
    pub frontiers: DominanceFrontiers<'db>,
    pub blocks: ArenaMap<BasicBlockId<'db>, SsaBlock<'db>>,
    /// All definitions of each SSA variable, for def-use queries: maps a
    /// versioned variable to the block that defines it.
    def_block: FxHashMap<SsaVar, BasicBlockId<'db>>,
}

impl<'db> SsaForm<'db> {
    /// Construct SSA for `cfg`.
    pub fn compute(cfg: &Cfg<'db>) -> Self {
        let doms = Dominators::compute(cfg);
        let frontiers = DominanceFrontiers::compute(cfg, &doms);
        let num_locals = cfg.num_locals();

        // ── 1. Definition sites per local ──
        let mut def_sites: Vec<FxHashSet<BasicBlockId<'db>>> =
            vec![FxHashSet::default(); num_locals];
        for (id, block) in cfg.blocks.iter() {
            if !doms.is_reachable(id) {
                continue;
            }
            for op in &block.ops {
                if let CfgOp::Write(b, _) = op
                    && let Some(i) = cfg.local_idx(*b)
                {
                    def_sites[i].insert(id);
                }
            }
        }
        // Parameters are defined at entry.
        for &p in cfg.params.iter() {
            def_sites[p].insert(cfg.entry);
        }

        // ── 2. φ placement at the iterated dominance frontier ──
        // phi_locals[block] = set of local indices needing a φ there.
        let mut phi_locals: ArenaMap<BasicBlockId<'db>, FxHashSet<usize>> = ArenaMap::default();
        for (local, sites) in def_sites.iter().enumerate() {
            let mut worklist: Vec<BasicBlockId<'db>> = sites.iter().copied().collect();
            let mut has_phi: FxHashSet<BasicBlockId<'db>> = FxHashSet::default();
            let mut processed = sites.clone();
            while let Some(x) = worklist.pop() {
                for y in frontiers.frontier(x) {
                    if has_phi.insert(y) {
                        phi_locals.entry(y).or_default().insert(local);
                        if processed.insert(y) {
                            worklist.push(y);
                        }
                    }
                }
            }
        }

        // ── 3. Rename ──
        let mut blocks: ArenaMap<BasicBlockId<'db>, SsaBlock<'db>> = ArenaMap::default();
        for (id, _) in cfg.blocks.iter() {
            let mut sb = SsaBlock::default();
            if let Some(locals) = phi_locals.get(id) {
                let mut locals: Vec<usize> = locals.iter().copied().collect();
                locals.sort_unstable();
                for &local in &locals {
                    // Only reachable predecessors carry a real definition into
                    // the φ. An unreachable predecessor is never visited by the
                    // dominator-tree renaming pass, so including it would leave a
                    // dangling version-0 operand referencing no definition.
                    let preds: Vec<(BasicBlockId<'db>, SsaVar)> = cfg
                        .predecessors(id)
                        .iter()
                        .filter(|&&p| doms.is_reachable(p))
                        .map(|&p| (p, SsaVar { local, version: 0 }))
                        .collect();
                    sb.phis.push(Phi {
                        local: cfg.locals[local],
                        dest: SsaVar { local, version: 0 },
                        args: preds,
                    });
                }
            }
            blocks.insert(id, sb);
        }

        // Dominator-tree children.
        let mut children: ArenaMap<BasicBlockId<'db>, Vec<BasicBlockId<'db>>> = ArenaMap::default();
        for (id, _) in cfg.blocks.iter() {
            if let Some(idom) = doms.immediate_dominator(id) {
                children.entry(idom).or_default().push(id);
            }
        }

        let mut state = RenameState {
            cfg,
            stacks: vec![vec![0u32]; num_locals], // version 0 = entry / param / undef
            counters: vec![1u32; num_locals],
            blocks: &mut blocks,
            children: &children,
            def_block: FxHashMap::default(),
        };
        // Parameters are defined at entry as version 0.
        for &p in cfg.params.iter() {
            state.def_block.insert(
                SsaVar {
                    local: p,
                    version: 0,
                },
                cfg.entry,
            );
        }
        state.rename(cfg.entry);
        let def_block = state.def_block;

        Self {
            doms,
            frontiers,
            blocks,
            def_block,
        }
    }

    /// The block that defines `var` (a φ or a write), if any.
    pub fn definition_block(&self, var: SsaVar) -> Option<BasicBlockId<'db>> {
        self.def_block.get(&var).copied()
    }

    /// Whether `var` is defined by a φ-function.
    pub fn is_phi(&self, var: SsaVar) -> bool {
        self.definition_block(var)
            .and_then(|b| self.blocks.get(b))
            .map(|sb| sb.phis.iter().any(|p| p.dest == var))
            .unwrap_or(false)
    }

    /// A deterministic textual dump for snapshot tests.
    pub fn display(&self) -> String {
        let mut out = String::new();
        let blocks: Vec<_> = {
            let mut v: Vec<_> = self.blocks.iter().map(|(b, _)| b).collect();
            v.sort_by_key(|b| b.into_raw().into_u32());
            v
        };
        for b in blocks {
            let sb = &self.blocks[b];
            let _ = writeln!(out, "bb{}:", b.into_raw().into_u32());
            for phi in &sb.phis {
                let args: Vec<String> = phi
                    .args
                    .iter()
                    .map(|(p, v)| format!("bb{}: {}", p.into_raw().into_u32(), fmt_var(*v)))
                    .collect();
                let _ = writeln!(out, "    {} = phi({})", fmt_var(phi.dest), args.join(", "));
            }
            for op in &sb.ops {
                match op {
                    SsaOp::Read(v, _) => {
                        let _ = writeln!(out, "    read {}", fmt_var(*v));
                    }
                    SsaOp::Write(v, _) => {
                        let _ = writeln!(out, "    write {}", fmt_var(*v));
                    }
                    SsaOp::Other(e) => {
                        let _ = writeln!(out, "    expr e{}", e.into_raw().into_u32());
                    }
                }
            }
        }
        out
    }
}

fn fmt_var(v: SsaVar) -> String {
    format!("v{}.{}", v.local, v.version)
}

struct RenameState<'a, 'db> {
    cfg: &'a Cfg<'db>,
    stacks: Vec<Vec<u32>>,
    counters: Vec<u32>,
    blocks: &'a mut ArenaMap<BasicBlockId<'db>, SsaBlock<'db>>,
    children: &'a ArenaMap<BasicBlockId<'db>, Vec<BasicBlockId<'db>>>,
    def_block: FxHashMap<SsaVar, BasicBlockId<'db>>,
}

impl<'a, 'db> RenameState<'a, 'db> {
    fn new_version(&mut self, local: usize, block: BasicBlockId<'db>) -> SsaVar {
        let version = self.counters[local];
        self.counters[local] += 1;
        self.stacks[local].push(version);
        let var = SsaVar { local, version };
        self.def_block.insert(var, block);
        var
    }

    fn top(&self, local: usize) -> SsaVar {
        SsaVar {
            local,
            version: *self.stacks[local].last().unwrap_or(&0),
        }
    }

    /// Dominator-tree walk, iterative with an explicit stack so a deeply
    /// nested body cannot overflow the native stack — the same rationale as
    /// [`Cfg::po`](crate::cfg::Cfg::po)'s existing iterative DFS. Each block is
    /// visited pre-order ([`Self::rename_block`]: rename its own phis/ops,
    /// queue its children) and then post-order (pop the versions it defined),
    /// which a plain recursive call gets from the call-stack unwind for free;
    /// the explicit `Exit` frame reproduces that ordering on the heap instead.
    fn rename(&mut self, root: BasicBlockId<'db>) {
        enum Frame<'db> {
            Enter(BasicBlockId<'db>),
            Exit(Vec<usize>),
        }

        let mut stack = vec![Frame::Enter(root)];
        while let Some(frame) = stack.pop() {
            match frame {
                Frame::Enter(block) => {
                    let defined_here = self.rename_block(block);

                    // Queue the post-order cleanup before the children so it runs
                    // after all of them (LIFO stack), then queue the children
                    // themselves in reverse so the first child is processed first —
                    // matching the original recursive left-to-right traversal order.
                    stack.push(Frame::Exit(defined_here));
                    if let Some(kids) = self.children.get(block) {
                        for &c in kids.iter().rev() {
                            stack.push(Frame::Enter(c));
                        }
                    }
                }
                Frame::Exit(defined_here) => {
                    for local in defined_here {
                        self.stacks[local].pop();
                    }
                }
            }
        }
    }

    /// The pre-order half of [`Self::rename`]'s dominator-tree walk: renames
    /// `block`'s own phis and ops in place, fills this block's slot in each
    /// successor's φ-operands, and returns the locals whose versions this
    /// block pushed — the caller pops them once `block`'s whole subtree
    /// (its dominator-tree children) has finished.
    fn rename_block(&mut self, block: BasicBlockId<'db>) -> Vec<usize> {
        let mut defined_here: Vec<usize> = Vec::new();

        // φ destinations define a fresh version.
        let phi_count = self.blocks[block].phis.len();
        for i in 0..phi_count {
            let local = self.blocks[block].phis[i].dest.local;
            let dest = self.new_version(local, block);
            self.blocks[block].phis[i].dest = dest;
            defined_here.push(local);
        }

        // Rename ordinary operations.
        let ops: Vec<CfgOp<'db>> = self.cfg.blocks[block].ops.to_vec();
        let mut ssa_ops: Vec<SsaOp<'db>> = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                CfgOp::Read(b, e) => match self.cfg.local_idx(b) {
                    Some(local) => ssa_ops.push(SsaOp::Read(self.top(local), e)),
                    None => ssa_ops.push(SsaOp::Other(e)),
                },
                CfgOp::Write(b, e) => match self.cfg.local_idx(b) {
                    Some(local) => {
                        let v = self.new_version(local, block);
                        defined_here.push(local);
                        ssa_ops.push(SsaOp::Write(v, e));
                    }
                    None => ssa_ops.push(SsaOp::Other(e)),
                },
                CfgOp::Expr(e) | CfgOp::Store(e) => ssa_ops.push(SsaOp::Other(e)),
                // Resource open/close carry no value expression; not yet emitted
                // by the builder, so they are carried through invisibly.
                CfgOp::ResourceOpen(_) | CfgOp::ResourceClose(_) => {}
                // A vacuous edge reads and writes nothing; definite
                // assignment gives it its meaning.
                CfgOp::Vacuous => {}
                // A declaration defines no version; its initializer's write does.
                CfgOp::Declare(_) | CfgOp::Unassign(_) => {}
                // A lambda's body is its own graph.
                CfgOp::Nested(_) | CfgOp::NestedLoopExit(..) => {}
            }
        }
        self.blocks[block].ops = ssa_ops;

        // Fill the φ-operands in each successor that correspond to this block.
        let succs = self.cfg.successors(block);
        for s in succs {
            let phi_count = self.blocks[s].phis.len();
            for i in 0..phi_count {
                let local = self.blocks[s].phis[i].dest.local;
                let cur = self.top(local);
                for arg in &mut self.blocks[s].phis[i].args {
                    if arg.0 == block {
                        arg.1 = cur;
                    }
                }
            }
        }

        defined_here
    }
}

/// The reaching definition of the use `var`: in SSA every use has exactly one,
/// namely the block that defines `var` (a φ or a write).
pub fn reaching_definition<'db>(ssa: &SsaForm<'db>, var: SsaVar) -> Option<BasicBlockId<'db>> {
    ssa.definition_block(var)
}
