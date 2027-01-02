// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_mcp::EvalContext;

#[test]
fn eval_context_shares_cancellation_and_forwards_progress_unchanged() {
    let flag = Arc::new(AtomicBool::new(false));
    let independent = Arc::new(AtomicBool::new(false));
    let updates = RefCell::new(Vec::new());
    let push = |completed, total| updates.borrow_mut().push((completed, total));
    let context = EvalContext::new(&flag, &push);
    let other = EvalContext::new(&independent, &push);
    assert!(Arc::ptr_eq(context.cancelled(), &flag));
    assert!(!context.is_cancelled());
    context.progress(0, None);
    context.progress(u64::MAX, Some(u64::MAX));
    flag.store(true, Ordering::Release);
    assert!(context.is_cancelled());
    assert!(!other.is_cancelled());
    assert_eq!(*updates.borrow(), [(0, None), (u64::MAX, Some(u64::MAX))]);
}
