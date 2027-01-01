// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::ProgressToken;
use vlie_lsp_delivery::window::{Window, log_info};

#[test]
fn completed_and_abandoned_progress_release_their_flags() {
    let state = vlie_lsp_tests::state::closed_state();
    let mut window = Window::default();
    for _ in 0..100 {
        let (_, progress) = window.reserve_progress(state.client.clone());
        assert_eq!(window.active_progress_count(), 1);
        let worker = progress.clone();
        progress.end("Done");
        assert!(window.active_progress_count() == 0);
        drop(worker);
    }
    let (_, silent) = window.reserve_progress(state.client.clone());
    window.cancel_progress();
    assert!(silent.is_cancelled());
    drop(silent);
    assert!(window.active_progress_count() == 0);
}

#[tokio::test]
async fn a_finished_progress_cannot_report_from_a_stale_worker() {
    use vlie_lsp_tests::wire::Wire;

    let (client, mut wire) = Wire::capture();
    let mut window = Window::default();
    let (name, mut progress) = window.reserve_progress(client.clone());
    progress.begin(
        Some(ProgressToken::String(name.clone())),
        "Indexing".to_owned(),
    );
    let worker = progress.clone();
    worker.report("Scanning", Some(10));
    progress.end("Superseded");
    worker.report("Stale", Some(20));
    worker.end("Stale end");
    log_info(&client, "barrier");
    wire.until(|message| message["method"] == "window/logMessage")
        .await;
    let kinds: Vec<_> = wire
        .seen()
        .iter()
        .filter(|message| message["method"] == "$/progress" && message["params"]["token"] == name)
        .map(|message| message["params"]["value"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["begin", "report", "end"]);
}
