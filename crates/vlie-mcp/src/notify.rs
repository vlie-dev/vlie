// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Telling a client that the set of scripts changed (REQ-0663).

use std::path::Path;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use serde_json::{Value, json};

use crate::protocol::{RpcError, resource_value};
use crate::{EvalHost, PackagedScript};

/// Metadata key identifying a subscription stream.
pub(crate) const SUBSCRIPTION_ID: &str = "io.modelcontextprotocol/subscriptionId";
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
    Subscription {
        id: Value,
        resources: bool,
        progress_token: Option<Value>,
    },
}

impl Listener {
    pub(crate) fn frame(&self, method: &str) -> Value {
        let mut frame = json!({"jsonrpc":"2.0","method":method});
        if let Listener::Subscription { id, .. } = self {
            frame["params"] = json!({"_meta":{SUBSCRIPTION_ID:id}});
        }
        frame
    }

    pub(crate) fn progress_token(&self) -> Option<&Value> {
        match self {
            Self::Session => None,
            Self::Subscription { progress_token, .. } => progress_token.as_ref(),
        }
    }

    /// Whether this listener receives changes to the script list.
    pub(crate) fn wants_resources(&self) -> bool {
        matches!(
            self,
            Self::Session
                | Self::Subscription {
                    resources: true,
                    ..
                }
        )
    }

    /// The first message of a subscription, which names the notifications
    /// it will get.
    pub(crate) fn acknowledgement(&self) -> Value {
        let mut frame = self.frame("notifications/subscriptions/acknowledged");
        frame["params"]["notifications"] = if self.wants_resources() {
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
    /// A stopped watch may restart while a previous filesystem read is in flight.
    generation: u64,
}

impl Watch {
    /// Watches from the set there is now, unless a watch is under way.
    pub(crate) fn start(&self, host: &dyn EvalHost, root: &Path) -> Result<(), RpcError> {
        if self.state.lock().known.is_some() {
            return Ok(());
        }
        let scripts = resource_value(|| host.scripts(root))?;
        self.state.lock().known.get_or_insert(scripts);
        self.changed.notify_all();
        Ok(())
    }

    /// Release the known set and suspend polling until another listener starts.
    pub(crate) fn stop(&self) {
        let mut state = self.state.lock();
        if state.known.take().is_some() {
            state.generation = state.generation.wrapping_add(1);
            self.changed.notify_all();
        }
    }

    fn refresh(
        &self,
        generation: u64,
        read: impl FnOnce() -> Result<Vec<PackagedScript>, RpcError>,
    ) -> bool {
        let Ok(scripts) = read() else {
            return false;
        };
        let mut state = self.state.lock();
        if state.generation != generation || state.known.is_none() || state.ended {
            return false;
        }
        if state.known.as_ref() == Some(&scripts) {
            return false;
        }
        state.known = Some(scripts);
        true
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
            if state.known.is_none() {
                continue;
            }
            let generation = state.generation;
            drop(state);
            if self.refresh(generation, || resource_value(|| host.scripts(root))) {
                announce(RESOURCES_CHANGED);
            }
            state = self.state.lock();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_refresh_preserves_the_snapshot_until_a_successful_read() {
        let watch = Watch::default();
        let script = |name: &str| PackagedScript {
            name: name.into(),
            description: String::new(),
            arguments: json!({}),
        };
        watch.state.lock().known = Some(vec![script("before")]);
        let generation = watch.state.lock().generation;
        assert!(!watch.refresh(generation, || resource_value(|| panic!("provider failed"))));
        assert_eq!(watch.state.lock().known, Some(vec![script("before")]));
        assert!(watch.refresh(generation, || Ok(vec![script("after")])));
        assert_eq!(watch.state.lock().known, Some(vec![script("after")]));
    }

    #[test]
    fn stopped_watch_releases_its_snapshot_even_during_a_refresh() {
        let watch = Watch::default();
        watch.state.lock().known = Some(Vec::new());
        let generation = watch.state.lock().generation;
        assert!(!watch.refresh(generation, || {
            watch.stop();
            Ok(vec![PackagedScript {
                name: "old".into(),
                description: String::new(),
                arguments: json!({}),
            }])
        }));
        assert!(watch.state.lock().known.is_none());
        // A new subscriber may install a fresh snapshot before the old read ends.
        watch.state.lock().known = Some(Vec::new());
        assert!(!watch.refresh(generation, || Ok(vec![PackagedScript {
            name: "stale".into(),
            description: String::new(),
            arguments: json!({}),
        }])));
        assert_eq!(watch.state.lock().known, Some(Vec::new()));
    }
}
