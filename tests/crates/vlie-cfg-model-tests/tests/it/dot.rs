// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and snapshot tests for [`Cfg::display`] and [`Cfg::to_dot`], covering
//! every [`CfgOp`] variant, every [`Terminator`] variant, exception edges, and
//! Kotlin dead edges.

use std::sync::Arc;

use expect_test::expect;
use la_arena::Arena;
use smallvec::SmallVec;

use vlie_cfg_model::{BasicBlock, Cfg, CfgOp, Terminator};

use crate::support::{alloc_block, binding, expr, java_cfg, make_cfg, with_java};

/// Build a three-block CFG whose two active blocks hold all nine [`CfgOp`] variants.
fn cfg_with_all_ops() -> Cfg<'static> {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let mid = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].ops = SmallVec::from_vec(vec![
        CfgOp::Read(binding(0), expr(10)),
        CfgOp::Write(binding(1), expr(11)),
        CfgOp::Store(expr(12)),
        CfgOp::Expr(expr(13)),
        CfgOp::Vacuous,
    ]);
    blocks[entry].terminator = Terminator::Goto(mid);
    blocks[mid].ops = SmallVec::from_vec(vec![
        CfgOp::Declare(binding(2)),
        CfgOp::Unassign(binding(3)),
        CfgOp::Nested(0),
        CfgOp::NestedExit(1, expr(14)),
    ]);
    blocks[mid].terminator = Terminator::Goto(exit);
    make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([binding(0), binding(1), binding(2), binding(3)]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    )
}

#[test]
fn display_renders_every_cfg_op_variant_in_order() {
    let cfg = cfg_with_all_ops();
    expect![[r#"
        entry=bb0 exit=bb2 locals=4
        bb0:
            read v0
            write v1
            store e12
            expr e13
            vacuous
            goto bb1
        bb1:
            declare v2
            unassign v3
            lambda #0
            lambda #1 exit
            goto bb2
        bb2:
            unreachable
    "#]]
    .assert_eq(&cfg.display());
}

#[test]
fn to_dot_renders_every_cfg_op_variant_in_node_label() {
    let cfg = cfg_with_all_ops();
    expect![[r#"
        digraph cfg {
          node [shape=box];
          bb0 [label="bb0\lread v0\lwrite v1\lstore e12\lexpr e13\lvacuous\lgoto bb1\l"];
          bb1 [label="bb1\ldeclare v2\lunassign v3\llambda #0\llambda #1 exit\lgoto bb2\l"];
          bb2 [label="bb2\lunreachable\l"];
          bb0 -> bb1;
          bb1 -> bb2;
        }
    "#]]
    .assert_eq(&cfg.to_dot());
}

#[test]
fn display_and_to_dot_render_goto_branch_return_throw_and_unreachable() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let then_blk = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let else_blk = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let handler = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].terminator = Terminator::Branch {
        condition: expr(0),
        then_block: then_blk,
        else_block: else_blk,
    };
    blocks[then_blk].terminator = Terminator::Return { exit };
    blocks[else_blk].terminator = Terminator::Throw { target: handler };
    blocks[handler].terminator = Terminator::Goto(exit);

    let cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    expect![[r#"
        entry=bb0 exit=bb1 locals=0
        bb0:
            branch -> bb2 | bb3
        bb1:
            unreachable
        bb2:
            return
        bb3:
            throw -> bb4
        bb4:
            goto bb1
    "#]]
    .assert_eq(&cfg.display());

    expect![[r#"
        digraph cfg {
          node [shape=box];
          bb0 [label="bb0\lbranch -> bb2 | bb3\l"];
          bb1 [label="bb1\lunreachable\l"];
          bb2 [label="bb2\lreturn\l"];
          bb3 [label="bb3\lthrow -> bb4\l"];
          bb4 [label="bb4\lgoto bb1\l"];
          bb0 -> bb2;
          bb0 -> bb3;
          bb2 -> bb1;
          bb3 -> bb4;
          bb4 -> bb1;
        }
    "#]]
    .assert_eq(&cfg.to_dot());
}

#[test]
fn display_and_to_dot_render_switch_terminator_with_empty_single_and_multiple_arms() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let sw_empty_default = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let sw_single_no_default = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let sw_multi_default = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm_a = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm_b = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let arm_c = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[sw_empty_default].terminator = Terminator::Switch {
        scrutinee: expr(0),
        arms: Box::new([]),
        default: Some(sw_single_no_default),
    };
    blocks[sw_single_no_default].terminator = Terminator::Switch {
        scrutinee: expr(1),
        arms: Box::new([(None, sw_multi_default)]),
        default: None,
    };
    blocks[sw_multi_default].terminator = Terminator::Switch {
        scrutinee: expr(2),
        arms: Box::new([(None, arm_a), (None, arm_b), (None, arm_c)]),
        default: Some(exit),
    };
    blocks[arm_a].terminator = Terminator::Goto(exit);
    blocks[arm_b].terminator = Terminator::Goto(exit);
    blocks[arm_c].terminator = Terminator::Goto(exit);

    let cfg = make_cfg(
        blocks,
        sw_empty_default,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    expect![[r#"
        entry=bb0 exit=bb6 locals=0
        bb0:
            switch -> default bb1
        bb1:
            switch -> bb2
        bb2:
            switch -> bb3, bb4, bb5, default bb6
        bb3:
            goto bb6
        bb4:
            goto bb6
        bb5:
            goto bb6
        bb6:
            unreachable
    "#]]
    .assert_eq(&cfg.display());

    expect![[r#"
        digraph cfg {
          node [shape=box];
          bb0 [label="bb0\lswitch -> default bb1\l"];
          bb1 [label="bb1\lswitch -> bb2\l"];
          bb2 [label="bb2\lswitch -> bb3, bb4, bb5, default bb6\l"];
          bb3 [label="bb3\lgoto bb6\l"];
          bb4 [label="bb4\lgoto bb6\l"];
          bb5 [label="bb5\lgoto bb6\l"];
          bb6 [label="bb6\lunreachable\l"];
          bb0 -> bb1;
          bb1 -> bb2;
          bb2 -> bb3;
          bb2 -> bb4;
          bb2 -> bb5;
          bb2 -> bb6;
          bb3 -> bb6;
          bb4 -> bb6;
          bb5 -> bb6;
        }
    "#]]
    .assert_eq(&cfg.to_dot());
}

#[test]
fn display_and_to_dot_render_empty_switch_without_default() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    blocks[entry].terminator = Terminator::Switch {
        scrutinee: expr(0),
        arms: Box::new([]),
        default: None,
    };

    let cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    assert_eq!(
        cfg.display(),
        "entry=bb0 exit=bb1 locals=0\nbb0:\n    switch -> \nbb1:\n    unreachable\n"
    );
    assert_eq!(
        cfg.to_dot(),
        concat!(
            "digraph cfg {\n",
            "  node [shape=box];\n",
            "  bb0 [label=\"bb0\\lswitch -> \\l\"];\n",
            "  bb1 [label=\"bb1\\lunreachable\\l\"];\n",
            "}\n",
        )
    );
}

#[test]
fn display_and_to_dot_render_exception_edges_and_deduplicate_handler_dot_edge() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let try_step = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let throw_step = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let handler = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);

    // Distinct handler: both control edge and exception edge appear in DOT.
    blocks[try_step].terminator = Terminator::Goto(throw_step);
    blocks[try_step].exception = Some(handler);
    // Handler matches Throw target: label prints `exc -> bb2`, DOT emits edge once.
    blocks[throw_step].terminator = Terminator::Throw { target: handler };
    blocks[throw_step].exception = Some(handler);
    blocks[handler].terminator = Terminator::Goto(exit);

    let cfg = make_cfg(
        blocks,
        try_step,
        exit,
        Arc::from([]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    expect![[r#"
        entry=bb0 exit=bb3 locals=0
        bb0:
            goto bb1
            exc -> bb2
        bb1:
            throw -> bb2
            exc -> bb2
        bb2:
            goto bb3
        bb3:
            unreachable
    "#]]
    .assert_eq(&cfg.display());

    expect![[r#"
        digraph cfg {
          node [shape=box];
          bb0 [label="bb0\lgoto bb1\lexc -> bb2\l"];
          bb1 [label="bb1\lthrow -> bb2\lexc -> bb2\l"];
          bb2 [label="bb2\lgoto bb3\l"];
          bb3 [label="bb3\lunreachable\l"];
          bb0 -> bb1;
          bb0 -> bb2;
          bb1 -> bb2;
          bb2 -> bb3;
        }
    "#]]
    .assert_eq(&cfg.to_dot());
}

#[test]
fn display_and_to_dot_render_dead_successor_as_text_line_and_dashed_dot_edge() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let entry = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_mid = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let handler = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let dead_tail = alloc_block(&mut blocks, Terminator::Unreachable, None);

    blocks[entry].ops.push(CfgOp::Expr(expr(0)));
    blocks[entry].terminator = Terminator::Return { exit };
    blocks[entry].dead_successor = Some(dead_mid);

    blocks[dead_mid].ops.push(CfgOp::Write(binding(0), expr(1)));
    blocks[dead_mid].terminator = Terminator::Throw { target: exit };
    blocks[dead_mid].exception = Some(handler);
    blocks[dead_mid].dead_successor = Some(dead_tail);

    blocks[handler].terminator = Terminator::Goto(exit);
    blocks[dead_tail].terminator = Terminator::Goto(exit);

    let cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([binding(0)]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    expect![[r#"
        entry=bb0 exit=bb1 locals=1
        bb0:
            expr e0
            return
            dead -> bb2
        bb1:
            unreachable
        bb2:
            write v0
            throw -> bb1
            exc -> bb3
            dead -> bb4
        bb3:
            goto bb1
        bb4:
            goto bb1
    "#]]
    .assert_eq(&cfg.display());

    expect![[r#"
        digraph cfg {
          node [shape=box];
          bb0 [label="bb0\lexpr e0\lreturn\l"];
          bb1 [label="bb1\lunreachable\l"];
          bb2 [label="bb2\lwrite v0\lthrow -> bb1\lexc -> bb3\l"];
          bb3 [label="bb3\lgoto bb1\l"];
          bb4 [label="bb4\lgoto bb1\l"];
          bb0 -> bb1;
          bb0 -> bb2 [style=dashed];
          bb2 -> bb1;
          bb2 -> bb3;
          bb2 -> bb4 [style=dashed];
          bb3 -> bb1;
          bb4 -> bb1;
        }
    "#]]
    .assert_eq(&cfg.to_dot());
}

#[test]
fn display_header_reports_arbitrary_entry_exit_and_locals_count() {
    let mut blocks: Arena<BasicBlock<'static>> = Arena::new();
    let exit = alloc_block(&mut blocks, Terminator::Unreachable, None);
    let mid = alloc_block(&mut blocks, Terminator::Goto(exit), None);
    let entry = alloc_block(&mut blocks, Terminator::Goto(mid), None);

    let cfg = make_cfg(
        blocks,
        entry,
        exit,
        Arc::from([binding(0), binding(1), binding(2)]),
        Box::new([]),
        Box::new([]),
        Box::new([]),
    );

    expect![[r#"
        entry=bb2 exit=bb0 locals=3
        bb0:
            unreachable
        bb1:
            goto bb0
        bb2:
            goto bb1
    "#]]
    .assert_eq(&cfg.display());
}

#[test]
fn display_and_to_dot_on_lowered_java_branch_match_graph_structure() {
    let src = r#"
class Sample {
    int choose(boolean flag) {
        int x;
        if (flag) {
            x = 1;
        } else {
            x = 2;
        }
        return x;
    }
}
"#;
    with_java(src, "choose", |bwsm| {
        let cfg = java_cfg(bwsm);
        let text = cfg.display();
        let dot = cfg.to_dot();

        let expected_header = format!(
            "entry=bb{} exit=bb{} locals={}\n",
            cfg.entry.into_raw().into_u32(),
            cfg.exit.into_raw().into_u32(),
            cfg.num_locals()
        );
        assert!(
            text.starts_with(&expected_header),
            "display header mismatch:\n{text}"
        );
        assert!(
            text.contains("branch -> "),
            "expected branch in display:\n{text}"
        );
        assert!(
            text.contains("return\n"),
            "expected return in display:\n{text}"
        );

        assert!(dot.starts_with("digraph cfg {\n  node [shape=box];\n"));
        assert!(dot.ends_with("}\n"));
        for (id, block) in cfg.blocks.iter() {
            let idx = id.into_raw().into_u32();
            let node_prefix = format!("  bb{idx} [label=\"bb{idx}\\l");
            assert!(
                dot.contains(&node_prefix),
                "missing DOT node for bb{idx}:\n{dot}"
            );
            for succ in block.successors() {
                let edge = format!("  bb{idx} -> bb{};\n", succ.into_raw().into_u32());
                assert!(dot.contains(&edge), "missing DOT edge `{edge}`:\n{dot}");
            }
        }
    });
}
