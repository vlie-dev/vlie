// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use std::time::{Duration, Instant};
use vlie_mcp::rate_limits::ProgressWindow;

const MAX_PROGRESS_PER_WINDOW: usize = 16;

#[test]
fn progress_window_limits_a_burst_and_preserves_monotonic_values() {
    let start = Instant::now();
    let token = json!("p");
    let mut progress = ProgressWindow::new(start);
    for completed in 1..=MAX_PROGRESS_PER_WINDOW as u64 {
        assert_eq!(
            progress.frame(&token, completed, Some(99), start).unwrap(),
            json!({
                "jsonrpc":"2.0", "method":"notifications/progress", "params":{
                    "progressToken":"p", "progress":completed, "total":99
                }
            })
        );
    }
    assert!(progress.frame(&token, 17, None, start).is_none());
    assert!(
        progress
            .frame(&token, 18, None, start + Duration::from_millis(999))
            .is_none()
    );
    let renewed = start + Duration::from_secs(1);
    assert!(progress.frame(&token, 16, None, renewed).is_none());
    assert_eq!(
        progress.frame(&token, 99, None, renewed).unwrap()["params"],
        json!({"progressToken":"p","progress":99})
    );
    assert!(progress.frame(&token, 99, None, renewed).is_none());
    // Each evaluation gets its own window, including on the same transport.
    assert!(
        ProgressWindow::new(start)
            .frame(&token, 1, None, start)
            .is_some()
    );
}

#[test]
fn admission_window_counts_only_accepted_attempts_and_renews_at_boundary() {
    use vlie_mcp::rate_limits::RateWindow;

    let start = Instant::now();
    let mut window = RateWindow::new(start);
    assert!(!window.take(start, 0));
    assert!(window.take(start, 1));
    assert!(!window.take(start, 1));
    assert!(window.take(start, 2));
    let before = start + Duration::from_millis(999);
    assert!(!window.take(before, 2));
    let boundary = start + Duration::from_secs(1);
    assert!(window.take(boundary, 2));
    assert!(window.take(boundary, 2));
    assert!(!window.take(boundary, 2));
    let later = boundary + Duration::from_secs(17);
    assert!(!window.take(later, 0));
    assert!(window.take(later, 1));
    assert!(!window.take(later, 1));
}

#[test]
fn rejected_progress_does_not_spend_budget_or_advance_cursor() {
    let start = Instant::now();
    let mut progress = ProgressWindow::new(start);
    let token = json!(u64::MAX);
    assert_eq!(
        progress.frame(&token, 0, None, start).unwrap()["params"],
        json!({"progressToken":u64::MAX,"progress":0})
    );
    for _ in 0..100 {
        assert!(progress.frame(&token, 0, None, start).is_none());
    }
    for completed in 1..16 {
        assert_eq!(
            progress.frame(&token, completed, Some(16), start).unwrap()["params"]["progress"],
            completed
        );
    }
    assert!(progress.frame(&token, u64::MAX, None, start).is_none());
    let renewed = start + Duration::from_secs(1);
    assert!(progress.frame(&token, 14, None, renewed).is_none());
    assert_eq!(
        progress.frame(&token, 16, None, renewed).unwrap()["params"],
        json!({"progressToken":u64::MAX,"progress":16})
    );
}
