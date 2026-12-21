// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::common::LoweringTestCase;

#[test]
fn source_map_round_trip_java() {
    let tc = LoweringTestCase::java("class Foo { int bar() { return 42; } }", "bar");
    let result = vlie_hir::function_body(&*tc.db, tc.func());

    for (id, ptr) in result.source_map.expr_map_back.iter() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.expr_map.get(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same ExprId",
                p
            );
        }
    }

    for (id, ptr) in result.source_map.stmt_map_back.iter() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.stmt_map.get(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same StmtId",
                p
            );
        }
    }

    for (id, ptr) in result.source_map.pat_map_back.iter() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.pat_map.get(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same PatId",
                p
            );
        }
    }
}
