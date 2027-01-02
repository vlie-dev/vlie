// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests verifying that [`TokioDebounceTimer`] and
//! [`CountingDebounceTimer`] satisfy the [`DebounceTimer`] port contract.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::unbounded_channel;
use vlie_lsp_delivery::{DEBOUNCE, DebounceTimer, TokioDebounceTimer};
use vlie_test_mocks::lsp_delivery::CountingDebounceTimer;

async fn assert_debounce_contract(timer: &dyn DebounceTimer) {
    let (reset_tx, reset_rx) = tokio::sync::watch::channel(1u64);
    let (out_tx, mut out_rx) = unbounded_channel();
    timer.spawn_debounce(
        DEBOUNCE,
        reset_rx,
        Box::new(move |generation| out_tx.send(generation).is_ok()),
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(out_rx.try_recv().is_err());
    reset_tx.send(2).unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(out_rx.try_recv().is_err());
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(out_rx.recv().await, Some(2));
    drop(reset_tx);
}

#[tokio::test(start_paused = true)]
async fn debounce_timer_contract_holds_for_tokio_and_counting_substitute() {
    assert_debounce_contract(&TokioDebounceTimer).await;
    let counting = Arc::new(CountingDebounceTimer::new());
    assert_debounce_contract(counting.as_ref()).await;
    assert_eq!(counting.spawn_count(), 1);
    assert_eq!(counting.last_delay(), Some(DEBOUNCE));
}
