// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tokio::sync::oneshot;
use vlie::daemon::Outcome;
use vlied::daemon::session::{McpStop, Session, Stop};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[tokio::test]
async fn a_session_delivers_its_outcome_or_failed_run_when_sender_disappears() {
    let _cache = crate::engine_test_cache();
    let (sender, outcome) = oneshot::channel();
    let mut session = Session::new(outcome, None);
    sender.send(Outcome::Exited(1)).unwrap();
    assert_eq!(session.wait().await, Outcome::Exited(1));
    let (sender, outcome) = oneshot::channel();
    let mut session = Session::new(outcome, None);
    drop(sender);
    assert_eq!(session.wait().await, Outcome::Exited(2));
}

#[test]
fn every_session_stop_variant_signals_its_owner_once() {
    let _cache = crate::engine_test_cache();
    let session = |stop| {
        let (_sender, outcome) = oneshot::channel();
        Session::new(outcome, Some(stop))
    };
    let (sender, mut stopped) = oneshot::channel();
    let mut lsp = session(Stop::Lsp(sender));
    lsp.stop();
    assert!(matches!(
        stopped.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    let cancellation = Arc::new(vlie_salsa::CallCancellation::default());
    let mut check = session(Stop::Check(cancellation.clone()));
    check.stop();
    assert!(cancellation.is_cancelled());
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut script = session(Stop::Script(cancelled.clone()));
    script.stop();
    assert!(cancelled.load(Ordering::Acquire));
    let (stop, stopped) = tokio::sync::watch::channel(McpStop::Running);
    let mut mcp = session(Stop::Mcp(stop));
    mcp.stop();
    assert_eq!(*stopped.borrow(), McpStop::Interrupted);
    let (stop, stopped) = tokio::sync::watch::channel(McpStop::Running);
    let mut shutting_down = session(Stop::Mcp(stop));
    shutting_down.shutdown();
    assert!(matches!(*stopped.borrow(), McpStop::Shutdown { .. }));
    for session in [&mut lsp, &mut check, &mut script, &mut mcp] {
        assert!(!session.has_stop());
        session.stop();
    }
}
