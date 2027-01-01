// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_runtime::context::{Context, OncePerContext};

#[test]
fn each_context_is_first_once() {
    let once = OncePerContext::default();
    let (one, other) = (Context::new(Arc::new(1_u32)), Context::new(Arc::new(1_u32)));
    for context in [&one, &other] {
        let _entered = context.clone().enter();
        assert!(once.is_first());
        assert!(!once.is_first());
    }
    assert!(once.is_first(), "outside them");
    assert!(!once.is_first());
    drop(one);
    let _entered = Context::new(Arc::new(3_u32)).enter();
    assert!(once.is_first());
    assert_eq!(once.test_context_count(), 2, "one that ended is dropped");
}
