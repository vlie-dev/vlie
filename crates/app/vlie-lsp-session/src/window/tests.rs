// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn completed_and_abandoned_progress_release_their_flags() {
    let state = ServerState::for_test();
    let mut window = Window::default();
    for _ in 0..100 {
        let (_, progress) = window.reserve_progress(state.client.clone());
        assert_eq!(window.progress.lock().len(), 1);
        let worker = progress.clone();
        progress.end("Done");
        assert!(window.progress.lock().is_empty());
        drop(worker);
    }
    let (_, silent) = window.reserve_progress(state.client.clone());
    window.cancel_progress();
    assert!(silent.is_cancelled());
    drop(silent);
    assert!(window.progress.lock().is_empty());
}

#[tokio::test]
async fn a_finished_progress_cannot_report_from_a_stale_worker() {
    use crate::guard::test_wire::Wire;

    let (client, mut wire) = Wire::capture();
    let mut window = Window::default();
    let (name, mut progress) = window.reserve_progress(client.clone());
    progress.token = Some(ProgressToken::String(name.clone()));
    let worker = progress.clone();
    progress.send(serde_json::to_value(WorkDoneProgressBegin {
        title: "Indexing".to_owned(),
        cancellable: Some(true),
        message: None,
        percentage: None,
    }));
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
