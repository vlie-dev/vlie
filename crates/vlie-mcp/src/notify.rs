// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Telling a client that the set of scripts changed (REQ-0663).

use std::path::Path;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use serde_json::{Value, json};

use crate::{EvalHost, PackagedScript};

const SUBSCRIPTION_ID: &str = "io.modelcontextprotocol/subscriptionId";
const RESOURCES_CHANGED: &str = "notifications/resources/list_changed";

/// How often the script set is read again while a client listens. A shorter
/// interval tells of a new script sooner and reads the extension directories
/// more often.
const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Who hears of a change.
pub(crate) enum Listener {
    /// The client of a `2025-11-25` session.
    Session,
    /// The `subscriptions/listen` request with this ID, which every
    /// notification it gets names.
    Subscription(Value),
}

impl Listener {
    pub(crate) fn frame(&self, method: &str) -> Value {
        let mut frame = json!({"jsonrpc":"2.0","method":method});
        if let Listener::Subscription(id) = self {
            frame["params"] = json!({"_meta":{SUBSCRIPTION_ID:id}});
        }
        frame
    }

    /// The first message of a subscription, which names the notifications
    /// it will get.
    pub(crate) fn acknowledgement(&self, resources: bool) -> Value {
        let mut frame = self.frame("notifications/subscriptions/acknowledged");
        frame["params"]["notifications"] = if resources {
            json!({"resourcesListChanged":true})
        } else {
            json!({})
        };
        frame
    }
}

/// The script set the listeners know of, and the wait for the next one.
#[derive(Default)]
pub(crate) struct Watch {
    state: Mutex<WatchState>,
    changed: Condvar,
}

#[derive(Default)]
struct WatchState {
    /// The set last announced, or `None` while nobody has listened.
    known: Option<Vec<PackagedScript>>,
    ended: bool,
}

impl Watch {
    /// Watches from the set there is now, unless a watch is under way.
    pub(crate) fn start(&self, host: &dyn EvalHost, root: &Path) {
        if self.state.lock().known.is_some() {
            return;
        }
        let scripts = host.scripts(root);
        self.state.lock().known.get_or_insert(scripts);
        self.changed.notify_all();
    }

    /// Ends [`Self::run`] when the returned value is dropped.
    pub(crate) fn end_on_drop(&self) -> impl Drop + '_ {
        struct End<'a>(&'a Watch);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                self.0.state.lock().ended = true;
                self.0.changed.notify_all();
            }
        }
        End(self)
    }

    /// Calls `announce` with the notification for each change, until the
    /// watch ends.
    pub(crate) fn run(&self, host: &dyn EvalHost, root: &Path, announce: impl Fn(&str)) {
        let mut state = self.state.lock();
        while !state.ended {
            if state.known.is_none() {
                self.changed.wait(&mut state);
                continue;
            }
            self.changed.wait_for(&mut state, POLL_INTERVAL);
            if state.ended {
                return;
            }
            drop(state);
            let scripts = host.scripts(root);
            state = self.state.lock();
            if state.known.as_ref() != Some(&scripts) {
                state.known = Some(scripts);
                drop(state);
                announce(RESOURCES_CHANGED);
                state = self.state.lock();
            }
        }
    }
}
