// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Graphviz DOT and plain-text rendering of a [`Cfg`], for debugging and
//! snapshot tests.

use std::fmt::Write as _;

use crate::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};

fn block_index(id: BasicBlockId<'_>) -> u32 {
    id.into_raw().into_u32()
}

fn render_op(op: &CfgOp<'_>) -> String {
    match op {
        CfgOp::Read(b, _) => format!("read v{}", block_index_binding(*b)),
        CfgOp::Write(b, _) => format!("write v{}", block_index_binding(*b)),
        CfgOp::Store(e) => format!("store e{}", e.into_raw().into_u32()),
        CfgOp::Expr(e) => format!("expr e{}", e.into_raw().into_u32()),
        CfgOp::ResourceOpen(b) => format!("open v{}", block_index_binding(*b)),
        CfgOp::ResourceClose(b) => format!("close v{}", block_index_binding(*b)),
        CfgOp::Vacuous => "vacuous".to_string(),
        CfgOp::Declare(b) => format!("declare v{}", block_index_binding(*b)),
        CfgOp::Unassign(b) => format!("unassign v{}", block_index_binding(*b)),
        CfgOp::Nested(i) => format!("lambda #{i}"),
        CfgOp::NestedLoopExit(i, _) => format!("lambda #{i} loop exit"),
    }
}

fn block_index_binding(b: vlie_hir::BindingId<'_>) -> u32 {
    b.into_raw().into_u32()
}

fn render_terminator(t: &Terminator<'_>) -> String {
    match t {
        Terminator::Goto(b) => format!("goto bb{}", block_index(*b)),
        Terminator::Branch {
            then_block,
            else_block,
            ..
        } => format!(
            "branch -> bb{} | bb{}",
            block_index(*then_block),
            block_index(*else_block)
        ),
        Terminator::Switch { arms, default, .. } => {
            let mut s = String::from("switch -> ");
            for (i, (_, b)) in arms.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                let _ = write!(s, "bb{}", block_index(*b));
            }
            if let Some(d) = default {
                let _ = write!(s, ", default bb{}", block_index(*d));
            }
            s
        }
        Terminator::Return { .. } => "return".to_string(),
        Terminator::Throw { target } => format!("throw -> bb{}", block_index(*target)),
        Terminator::Unreachable => "unreachable".to_string(),
    }
}

fn render_block(out: &mut String, id: BasicBlockId<'_>, block: &BasicBlock<'_>) {
    let _ = writeln!(out, "bb{}:", block_index(id));
    for op in &block.ops {
        let _ = writeln!(out, "    {}", render_op(op));
    }
    let _ = writeln!(out, "    {}", render_terminator(&block.terminator));
    if let Some(h) = block.exception {
        let _ = writeln!(out, "    exc -> bb{}", block_index(h));
    }
    if let Some(d) = block.dead_successor {
        let _ = writeln!(out, "    dead -> bb{}", block_index(d));
    }
}

impl<'db> Cfg<'db> {
    /// A compact, deterministic plain-text dump (used in snapshot tests).
    pub fn display(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "entry=bb{} exit=bb{} locals={}",
            block_index(self.entry),
            block_index(self.exit),
            self.locals.len()
        );
        for (id, block) in self.blocks.iter() {
            render_block(&mut out, id, block);
        }
        out
    }

    /// Graphviz DOT for visualizing the graph with `dot -Tpng`.
    pub fn to_dot(&self) -> String {
        let mut out = String::from("digraph cfg {\n  node [shape=box];\n");
        for (id, block) in self.blocks.iter() {
            let mut label = format!("bb{}\\l", block_index(id));
            for op in &block.ops {
                let _ = write!(label, "{}\\l", render_op(op));
            }
            let _ = write!(label, "{}\\l", render_terminator(&block.terminator));
            if let Some(h) = block.exception {
                let _ = write!(label, "exc -> bb{}\\l", block_index(h));
            }
            let _ = writeln!(out, "  bb{} [label=\"{}\"];", block_index(id), label);
        }
        for (id, block) in self.blocks.iter() {
            for succ in block.successors() {
                let _ = writeln!(out, "  bb{} -> bb{};", block_index(id), block_index(succ));
            }
            // A dead edge carries assignment facts, not control.
            if let Some(d) = block.dead_successor {
                let _ = writeln!(
                    out,
                    "  bb{} -> bb{} [style=dashed];",
                    block_index(id),
                    block_index(d)
                );
            }
        }
        out.push_str("}\n");
        out
    }
}
