// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a process that serves many sessions reads from, and asks of, one of
//! them (`SPC-0755`).

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::router::Router;
use crate::server::ServerState;

/// The link between a session and its host. The session publishes what the
/// host may inspect, and takes the host's requests on its own main loop.
#[derive(Default)]
pub struct HostLink {
    roots: Mutex<Vec<PathBuf>>,
    memo_bytes: Mutex<Option<usize>>,
    relief: Mutex<Relief>,
    wake: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// Where a host's request for memory stands, since its budget last held.
#[derive(Copy, Clone, Default, PartialEq, Eq)]
enum Relief {
    #[default]
    Unasked,
    /// Asked, and the session has yet to flush.
    Pending,
    Given,
}

impl HostLink {
    /// The initialized workspace roots.
    pub fn roots(&self) -> Vec<PathBuf> {
        self.roots.lock().clone()
    }

    /// The last measured lower bound of the session's memo bytes.
    pub fn memo_bytes(&self) -> Option<usize> {
        *self.memo_bytes.lock()
    }

    /// Ask the session to flush its memos, unless it did since the budget
    /// last held. A session that can't yet, because it hasn't joined or has
    /// work the flush would cancel, is asked again by the next request.
    pub fn request_relief(&self) {
        {
            let mut relief = self.relief.lock();
            if *relief == Relief::Given {
                return;
            }
            *relief = Relief::Pending;
        }
        if let Some(wake) = self.wake.lock().as_ref() {
            wake();
        }
    }

    /// The host's budget holds again, so it wants nothing of the session.
    pub fn budget_held(&self) {
        *self.relief.lock() = Relief::Unasked;
    }

    /// Whether a request for memory waits for the session.
    pub fn relief_pending(&self) -> bool {
        *self.relief.lock() == Relief::Pending
    }

    /// The session flushed for the request that waited, if one still does.
    fn relieved(&self) {
        let mut relief = self.relief.lock();
        if *relief == Relief::Pending {
            *relief = Relief::Given;
        }
    }

    pub(crate) fn publish_roots(&self, roots: Vec<PathBuf>) {
        *self.roots.lock() = roots;
    }

    pub(crate) fn publish_memo_bytes(&self, bytes: usize) {
        *self.memo_bytes.lock() = Some(bytes);
    }

    /// Route relief to the current workspace leader.
    pub(crate) fn bind_client(&self, client: crate::bridge::Client) {
        self.on_relieve(move || drop(client.emit(Relieve)));
    }

    /// Set how the host's request reaches the session.
    fn on_relieve(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.wake.lock() = Some(Box::new(wake));
    }
}

/// The loopback event of a host that asks the session for memory.
struct Relieve;

impl ServerState {
    /// Join the process that hosts this session: publish what it may inspect
    /// into `link`, and take its requests on the main loop.
    pub fn join_host(&mut self, link: Arc<HostLink>) {
        link.bind_client(self.client.clone());
        self.workspace.host = Some(link);
    }

    /// Publish the database's last measured memo bytes to the host.
    pub(crate) fn publish_memo_bytes(&self, bytes: usize) {
        if let Some(host) = &self.workspace.host {
            host.publish_memo_bytes(bytes);
        }
    }
}

/// Flush the memos a host asked for, unless work would be cancelled by it.
fn relieve(state: &mut ServerState) {
    let Some(link) = state.workspace.host.clone() else {
        return;
    };
    if !link.relief_pending() || crate::idle::busy(state) {
        return;
    }
    let flush = |state: &mut ServerState| {
        crate::idle::flush(state);
        vlie_salsa::memo_usage(&mut state.workspace.db).bytes
    };
    let bytes = if let Some((scheduler, _)) = vlie_common::scheduler::Scheduler::current() {
        let (pool, _) = scheduler.background();
        let Ok(permit) = pool.try_acquire_owned() else {
            // The host will ask again while its budget is exceeded.
            return;
        };
        let bytes = scheduler.install(vlie_common::scheduler::Lane::Background, || {
            let _permit = permit;
            flush(state)
        });
        vlie_common::memory::purge();
        scheduler.purge_workers();
        bytes
    } else {
        flush(state)
    };
    link.relieved();
    state.publish_memo_bytes(bytes);
}

/// Register the handler of a host's requests.
pub(crate) fn register(router: &mut Router<ServerState>) {
    router.event::<Relieve>(|state, Relieve| {
        relieve(state);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn a_request_waits_until_the_session_joins_and_flushes() {
        let link = HostLink::default();
        link.request_relief();
        assert!(link.relief_pending(), "kept before the session joins");

        let woken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&woken);
        link.on_relieve(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        link.request_relief();
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        link.relieved();
        link.request_relief();
        assert!(
            !link.relief_pending(),
            "one flush while the budget is passed"
        );
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        link.budget_held();
        link.request_relief();
        assert_eq!(woken.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn host_relief_waits_for_background_admission() {
        use vlie_common::scheduler::{Lane, Scheduler};

        let scheduler = Scheduler::new(2, 1).unwrap();
        let _entered = scheduler.enter(Lane::Interactive);
        let permit = scheduler.background().0.try_acquire_owned().unwrap();
        let mut state = ServerState::for_test();
        let link = Arc::<HostLink>::default();
        state.join_host(Arc::clone(&link));
        link.request_relief();

        relieve(&mut state);
        assert!(link.relief_pending());
        assert!(link.memo_bytes().is_none());

        drop(permit);
        relieve(&mut state);
        assert!(!link.relief_pending());
        assert!(link.memo_bytes().is_some());
    }

    #[tokio::test]
    async fn a_busy_session_flushes_once_its_work_ends() {
        let mut state = ServerState::for_test();
        let link = Arc::<HostLink>::default();
        state.join_host(Arc::clone(&link));
        link.request_relief();

        let snapshot = state.snapshot();
        relieve(&mut state);
        assert!(link.relief_pending(), "a snapshot is outstanding");
        drop(snapshot);
        link.request_relief();
        relieve(&mut state);
        assert!(!link.relief_pending());
        assert!(link.memo_bytes().is_some());
    }
}
