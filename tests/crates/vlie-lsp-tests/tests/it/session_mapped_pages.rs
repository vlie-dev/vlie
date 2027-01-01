// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};
use vlie_lsp_session::idle::Idle;
const TICK: Duration = Duration::from_secs(1);

fn idle(memory_limit: usize) -> Idle {
    let mut idle = Idle::default();
    idle.set_memory_limit(memory_limit);
    idle
}

#[test]
fn open_store_page_release_leaves_headroom_and_retries() {
    let now = Instant::now();
    let mut idle = idle(400);
    assert!(!idle.page_release_due(now, (300 << 20) - 1));
    assert!(idle.page_release_due(now, 300 << 20));
    idle.pages_released(now, 310 << 20, Some(310 << 20));
    assert!(!idle.page_release_due(now, 310 << 20));
    assert!(idle.page_release_due(now + TICK, 310 << 20));
    idle.pages_released(now, 400 << 20, Some(310 << 20));
    assert!(idle.page_release_due(now, 310 << 20));
    idle.set_memory_limit(0);
    assert!(!idle.page_release_due(now, u64::MAX));
}

#[test]
fn pages_faulted_back_after_a_failed_release_end_its_delay() {
    let now = Instant::now();
    let mut idle = idle(400);
    idle.pages_released(now, 310 << 20, Some(310 << 20));
    assert!(!idle.page_release_due(now, (335 << 20) - 1));
    assert!(idle.page_release_due(now, 335 << 20));
}
