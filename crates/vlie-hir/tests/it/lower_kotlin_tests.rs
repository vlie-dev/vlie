// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::common::LoweringTestCase;

#[test]
fn source_map_round_trip_kotlin() {
    let tc = LoweringTestCase::kotlin("fun bar(): Int = 42", "bar");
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
}
