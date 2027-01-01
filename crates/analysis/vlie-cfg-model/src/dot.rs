// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Graphviz DOT and plain-text rendering of a [`Cfg`], for debugging and
//! snapshot tests.

use std::fmt::Write as _;

use crate::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};

fn block_index(id: BasicBlockId<'_>) -> u32 {
    id.into_raw().into_u32()
}

fn write_op(out: &mut String, op: &CfgOp<'_>) {
    match op {
        CfgOp::Read(b, _) => {
            let _ = write!(out, "read v{}", binding_index(*b));
        }
        CfgOp::Write(b, _) => {
            let _ = write!(out, "write v{}", binding_index(*b));
        }
        CfgOp::Store(e) => {
            let _ = write!(out, "store e{}", e.into_raw().into_u32());
        }
        CfgOp::Expr(e) => {
            let _ = write!(out, "expr e{}", e.into_raw().into_u32());
        }
        CfgOp::Vacuous => out.push_str("vacuous"),
        CfgOp::Declare(b) => {
            let _ = write!(out, "declare v{}", binding_index(*b));
        }
        CfgOp::Unassign(b) => {
            let _ = write!(out, "unassign v{}", binding_index(*b));
        }
        CfgOp::Nested(i) => {
            let _ = write!(out, "lambda #{i}");
        }
        CfgOp::NestedExit(i, _) => {
            let _ = write!(out, "lambda #{i} exit");
        }
    }
}

fn binding_index(b: vlie_hir_queries::BindingId<'_>) -> u32 {
    b.into_raw().into_u32()
}

fn write_terminator(out: &mut String, t: &Terminator<'_>) {
    match t {
        Terminator::Goto(b) => {
            let _ = write!(out, "goto bb{}", block_index(*b));
        }
        Terminator::Branch {
            then_block,
            else_block,
            ..
        } => {
            let _ = write!(
                out,
                "branch -> bb{} | bb{}",
                block_index(*then_block),
                block_index(*else_block)
            );
        }
        Terminator::Switch { arms, default, .. } => {
            out.push_str("switch -> ");
            for (i, (_, b)) in arms.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                let _ = write!(out, "bb{}", block_index(*b));
            }
            if let Some(d) = default {
                if !arms.is_empty() {
                    out.push_str(", ");
                }
                let _ = write!(out, "default bb{}", block_index(*d));
            }
        }
        Terminator::Return { .. } => out.push_str("return"),
        Terminator::Throw { target } => {
            let _ = write!(out, "throw -> bb{}", block_index(*target));
        }
        Terminator::Unreachable => out.push_str("unreachable"),
    }
}

fn render_block(out: &mut String, id: BasicBlockId<'_>, block: &BasicBlock<'_>) {
    let _ = writeln!(out, "bb{}:", block_index(id));
    for op in &block.ops {
        out.push_str("    ");
        write_op(out, op);
        out.push('\n');
    }
    out.push_str("    ");
    write_terminator(out, &block.terminator);
    out.push('\n');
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
        let mut label = String::new();
        for (id, block) in self.blocks.iter() {
            label.clear();
            let _ = write!(label, "bb{}\\l", block_index(id));
            for op in &block.ops {
                write_op(&mut label, op);
                label.push_str("\\l");
            }
            write_terminator(&mut label, &block.terminator);
            label.push_str("\\l");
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
