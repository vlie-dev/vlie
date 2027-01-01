// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::alloc_stats::*;

/// A block that grows and is then freed leaves nothing behind: a resize
/// releases the old block as it makes the new one.
#[test]
fn a_resized_and_freed_block_is_not_retained() {
    measure_allocs(Phase::TypeIntern, || {
        record_alloc(4, true);
        record_realloc(4, 8, true);
        record_realloc(8, 16, true);
        record_dealloc(16);
    });
    let (_, span) = spans()
        .into_iter()
        .find(|(name, _)| *name == "TypeIntern")
        .unwrap();
    assert_eq!(span.allocations, 3);
    assert_eq!(span.retained, 0);
}
