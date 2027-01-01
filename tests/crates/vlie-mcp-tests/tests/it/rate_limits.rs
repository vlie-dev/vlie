// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};
use serde_json::json;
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

