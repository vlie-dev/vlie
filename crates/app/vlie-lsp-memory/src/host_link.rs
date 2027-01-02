// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a process that serves many sessions reads from, and asks of, one of
//! them (`SPC-0755`).

use parking_lot::Mutex;
use std::path::PathBuf;
use vlie_lsp_protocol::bridge::Client;

/// The link between a session and its host. The session publishes what the
/// host may inspect, and takes the host's requests on its own main loop.
#[derive(Default)]
pub struct HostLink {
    roots: Mutex<Vec<PathBuf>>,
    memo_bytes: Mutex<Option<usize>>,
    relief: Mutex<Relief>,
    /// The connection whose main loop serves the host's requests.
    leader: Mutex<Option<Client>>,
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
        if let Some(leader) = self.leader.lock().as_ref() {
            // A leader that left hears nothing. The host asks again, and the
            // next leader is bound by then.
            let _ = leader.emit(Relieve);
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
    pub fn relieved(&self) {
        let mut relief = self.relief.lock();
        if *relief == Relief::Pending {
            *relief = Relief::Given;
        }
    }

    /// Publish the canonical folders the session's editors attached.
    pub fn publish_roots(&self, roots: Vec<PathBuf>) {
        *self.roots.lock() = roots;
    }

    /// Publish a measured lower bound of the session's memo bytes.
    pub fn publish_memo_bytes(&self, bytes: usize) {
        *self.memo_bytes.lock() = Some(bytes);
    }

    /// Route relief to the current workspace leader, whose main loop takes
    /// each request as a [`Relieve`] event.
    pub fn bind_client(&self, client: Client) {
        *self.leader.lock() = Some(client);
    }
}

/// The loopback event of a host that asks the session for memory.
pub struct Relieve;
