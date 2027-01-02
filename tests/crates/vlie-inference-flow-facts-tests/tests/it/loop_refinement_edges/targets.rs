// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The loop each jump leaves or continues.

use la_arena::{Idx, RawIdx};
use vlie_hir_queries::{Expr, ExprId, LabelId};
use vlie_salsa::TestDb;

use super::inline;
use crate::support::{Structure, expr, flow};

fn label(index: u32) -> Option<LabelId> {
    Some(Idx::from_raw(RawIdx::from_u32(index)))
}

fn add_loop<'db>(
    structure: &mut Structure<'db>,
    body: &[ExprId<'db>],
    label: Option<LabelId>,
) -> ExprId<'db> {
    let body = structure.block(body);
    structure.add(Expr::Loop {
        body,
        step: None,
        label,
    })
}

#[test]
fn a_jump_names_the_innermost_loop_or_the_one_with_its_label() {
    let db = TestDb::default();
    let mut structure = Structure::default();
    let unlabeled = structure.add(Expr::Break {
        label: None,
        value: None,
    });
    let labeled = structure.add(Expr::Continue { label: label(0) });
    let unknown = structure.add(Expr::Break {
        label: label(1),
        value: None,
    });
    let inner = add_loop(&mut structure, &[unlabeled, labeled, unknown], None);
    let outer_break = structure.add(Expr::Break {
        label: None,
        value: None,
    });
    let outer = add_loop(&mut structure, &[inner, outer_break], label(0));
    let outside = structure.add(Expr::Break {
        label: None,
        value: None,
    });
    let root = structure.block(&[outer, outside]);
    let mut flow = structure.flow(db.db(), root);

    for (name, jump, owner) in [
        ("an unlabeled jump", unlabeled, Some(inner)),
        ("a labeled jump", labeled, Some(outer)),
        ("a jump to an unknown label", unknown, None),
        ("a jump beside the inner loop", outer_break, Some(outer)),
        ("a jump outside any loop", outside, None),
        ("no jump", inner, None),
    ] {
        assert_eq!(flow.jump_owner(jump), owner, "{name}");
        assert_eq!(flow.loop_target(jump), None, "{name} before the loops");
    }

    flow.begin_loop(outer, 1);
    flow.begin_loop(inner, 3);
    for (name, jump, target) in [
        ("an unlabeled jump", unlabeled, Some((1, 3))),
        ("a labeled jump", labeled, Some((0, 1))),
        ("a jump to an unknown label", unknown, None),
        ("a jump beside the inner loop", outer_break, Some((0, 1))),
        ("a jump outside any loop", outside, None),
    ] {
        assert_eq!(flow.loop_target(jump), target, "{name}");
    }

    flow.finish_loop(inner, &inline([]));
    assert_eq!(flow.loop_target(unlabeled), None);
    assert_eq!(flow.loop_target(labeled), Some((0, 1)));
}

#[test]
fn a_loop_is_active_until_it_is_finished() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    assert!(!flow.has_active_loop());
    flow.begin_loop(expr(0), 0);
    flow.begin_loop(expr(1), 0);
    flow.finish_loop(expr(1), &inline([]));
    assert!(flow.has_active_loop());
    flow.finish_loop_body(expr(0), &inline([]));
    assert!(flow.has_active_loop());
    flow.finish_loop(expr(0), &inline([]));
    assert!(!flow.has_active_loop());
}

/// Loops nest, so the innermost active one is the next to end.
#[cfg(debug_assertions)]
mod out_of_order {
    use super::{TestDb, expr, flow, inline};

    #[test]
    #[should_panic(expected = "an inner loop ends first")]
    fn an_outer_loop_does_not_end_before_an_inner_one() {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        flow.begin_loop(expr(0), 0);
        flow.begin_loop(expr(1), 0);
        flow.finish_loop(expr(0), &inline([]));
    }

    #[test]
    #[should_panic(expected = "an inner loop ends first")]
    fn the_body_of_an_outer_loop_does_not_end_before_an_inner_loop() {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        flow.begin_loop(expr(0), 0);
        flow.begin_loop(expr(1), 0);
        flow.finish_loop_body(expr(0), &inline([]));
    }
}
