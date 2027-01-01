// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's build-input observation history, pending reports, and
//! retirement fences. These data only change on the workspace writer.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use vlie_sync_dispatch::{BuildInput, BuildInputs};

use crate::observations::{Observation, Outcome};

type Key = (PathBuf, PathBuf);

/// Observations and in-flight checks for the live workspace's build inputs.
#[derive(Default)]
pub struct BuildPrompts {
    asked: FxHashMap<Key, Asked>,
    latest: FxHashMap<u64, FxHashMap<PathBuf, u64>>,
    pending: FxHashMap<u64, Pending>,
    retired: FxHashMap<Key, Retired>,
    next: u64,
}

struct Asked {
    input: BuildInput,
    checked: u64,
}

struct Pending {
    connection: u64,
    paths: Vec<PathBuf>,
    roots: Vec<PathBuf>,
    watch_generation: u64,
    /// A generation change requires fresh disk admission of live reports.
    replay: bool,
}

/// Retirement invalidates checks already in flight, even if the same path
/// joins again. A deletion can still be announced once without storing an
/// observation for the retired file. The fence lives only while an older
/// check can deliver.
struct Retired {
    through: u64,
    deletion_asked: bool,
}

/// Size and generation of the workspace's build observation history.
#[derive(Clone, Copy, Debug, Default)]
pub struct PromptCounts {
    /// Checks started, including those already completed.
    pub started: u64,
    /// Reports still in flight.
    pub pending: usize,
    /// Retained physical observations.
    pub observations: usize,
    /// Temporary retirement fences.
    pub retired: usize,
}

impl BuildPrompts {
    /// Report the observation history retained by this workspace.
    pub fn counts(&self) -> PromptCounts {
        PromptCounts {
            started: self.next,
            pending: self.pending.len(),
            observations: self.asked.len(),
            retired: self.retired.len(),
        }
    }

    /// In-flight reports awaiting replay, with their original connections.
    pub fn replays(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.pending
            .iter()
            .filter_map(|(&check, pending)| pending.replay.then_some((check, pending.connection)))
    }

    /// The surviving root scope of an in-flight check.
    pub fn scope(&self, check: u64) -> Option<&[PathBuf]> {
        self.pending
            .get(&check)
            .map(|pending| pending.roots.as_slice())
    }

    /// Start a report at the captured watch generation, superseding older
    /// reports for the same paths from this connection.
    pub fn start(
        &mut self,
        connection: u64,
        paths: Vec<PathBuf>,
        roots: Vec<PathBuf>,
        watch_generation: u64,
    ) -> u64 {
        self.next += 1;
        let check = self.next;
        let latest = self.latest.entry(connection).or_default();
        for path in &paths {
            latest.insert(path.clone(), check);
        }
        self.pending.insert(
            check,
            Pending {
                connection,
                paths,
                roots,
                watch_generation,
                replay: false,
            },
        );
        check
    }

    /// Release a check and retirement fences whose older checks ended.
    pub fn finish(&mut self, check: u64) {
        if let Some(pending) = self.pending.remove(&check)
            && let Some(latest) = self.latest.get_mut(&pending.connection)
        {
            for path in pending.paths {
                if latest.get(&path) == Some(&check) {
                    latest.remove(&path);
                }
            }
            if latest.is_empty() {
                self.latest.remove(&pending.connection);
            }
        }
        let oldest = self.pending.keys().copied().min();
        self.retired
            .retain(|_, entry| oldest.is_some_and(|check| check <= entry.through));
    }

    /// One connection must not supersede another's trust decision. The
    /// physical observation below orders results across connections.
    fn is_latest(&self, check: u64, path: &Path) -> bool {
        self.pending
            .get(&check)
            .filter(|pending| !pending.replay)
            .and_then(|pending| self.latest.get(&pending.connection))
            .and_then(|latest| latest.get(path))
            == Some(&check)
    }

    /// Whether this report may still deliver in its selected folder.
    pub fn accepts(&self, check: u64, observation: &Observation) -> bool {
        self.is_latest(check, &observation.reported)
            && self
                .scope(check)
                .is_some_and(|roots| roots.contains(&observation.root))
    }

    /// Retire the observations and check scopes for departed folders. A
    /// surviving connection's checks of its remaining folders stay live.
    pub fn retain_roots(&mut self, roots: &[PathBuf]) {
        self.asked.retain(|(root, _), _| roots.contains(root));
        self.retired.retain(|(root, _), _| roots.contains(root));
        let mut canceled = Vec::new();
        for (&check, pending) in &mut self.pending {
            pending.roots.retain(|root| roots.contains(root));
            if pending.roots.is_empty() {
                canceled.push(check);
            }
        }
        for check in canceled {
            self.finish(check);
        }
    }

    /// Stop delivery of old-generation disk results but keep the reports
    /// from live connections for admission under the next watch generation.
    pub fn pause(&mut self) {
        for pending in self.pending.values_mut() {
            pending.replay = true;
        }
    }

    /// Release a check only when its captured watch generation still holds.
    pub fn abandon(&mut self, check: u64, watch_generation: u64) {
        if self
            .pending
            .get(&check)
            .is_some_and(|pending| !pending.replay && pending.watch_generation == watch_generation)
        {
            self.finish(check);
        }
    }

    /// Admit the same report under a new watch generation. Keep its serial
    /// so path retirement and newer reports still fence the original event.
    pub fn resume(
        &mut self,
        check: u64,
        connection: u64,
        watch_generation: u64,
    ) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
        let pending = self.pending.get_mut(&check)?;
        if !pending.replay || pending.connection != connection {
            return None;
        }
        let latest = self.latest.get(&connection);
        pending
            .paths
            .retain(|path| latest.and_then(|latest| latest.get(path)) == Some(&check));
        if pending.paths.is_empty() {
            self.finish(check);
            return None;
        }
        pending.replay = false;
        pending.watch_generation = watch_generation;
        Some((pending.paths.clone(), pending.roots.clone()))
    }

    /// Release checks whose originating transport can no longer deliver.
    pub fn disconnect(&mut self, connection: u64) {
        let checks: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(&check, pending)| (pending.connection == connection).then_some(check))
            .collect();
        for check in checks {
            self.finish(check);
        }
    }

    /// Reconcile with the exact files of the newly published discovery,
    /// including declared inputs whose files are currently missing.
    pub fn reconcile(
        &mut self,
        root: &Path,
        previous: Option<&BuildInputs>,
        current: &BuildInputs,
    ) {
        if !self.pending.is_empty() {
            for path in previous.into_iter().flat_map(BuildInputs::files) {
                if !current.contains_file(path) {
                    let key = (root.to_path_buf(), path.to_path_buf());
                    let deletion_asked = self
                        .asked
                        .get(&key)
                        .is_some_and(|asked| asked.input == BuildInput::Missing);
                    self.retired.insert(
                        key,
                        Retired {
                            through: self.next,
                            deletion_asked,
                        },
                    );
                }
            }
        }
        self.asked.retain(|key, asked| {
            let keep = key.0 != root || current.contains_file(&key.1);
            if !keep && !self.pending.is_empty() {
                self.retired.insert(
                    key.clone(),
                    Retired {
                        through: self.next,
                        deletion_asked: asked.input == BuildInput::Missing,
                    },
                );
            }
            keep
        });
    }

    /// Record an admitted physical observation and return whether the
    /// workspace should prompt for a fresh sync.
    pub fn observe(
        &mut self,
        check: u64,
        observation: &Observation,
        current: Option<&BuildInputs>,
    ) -> bool {
        if !self.accepts(check, observation) {
            return false;
        }
        let key = (observation.root.clone(), observation.physical.clone());
        let member = current.is_some_and(|inputs| inputs.contains_file(&key.1));
        let previous = observation.membership.as_deref();
        let was_member = previous.is_some_and(|inputs| inputs.contains_file(&key.1));
        let Outcome::Read(input) = &observation.outcome else {
            return false;
        };
        if let Some(retired) = self.retired.get_mut(&key)
            && check <= retired.through
        {
            if *input == BuildInput::Missing && !member && !retired.deletion_asked {
                retired.deletion_asked = true;
                return true;
            }
            return false;
        }
        // A newly discovered file can be observed before freshness has
        // published its membership. Once discovery advances, its verdict
        // owns membership, including exclusions and removed imports.
        let same_discovery = match (previous, current) {
            (Some(before), Some(now)) => std::ptr::eq(before, now),
            (None, None) => true,
            _ => false,
        };
        if !member && !same_discovery {
            return false;
        }
        let previous = self.asked.get_mut(&key);
        if previous.as_ref().is_some_and(|asked| asked.checked > check) {
            return false;
        }
        match input {
            BuildInput::Unreadable => {
                // Unknown content never replaces the last known digest.
                if let Some(asked) = previous {
                    asked.checked = check;
                } else {
                    self.asked.insert(
                        key,
                        Asked {
                            input: BuildInput::Unreadable,
                            checked: check,
                        },
                    );
                }
                return false;
            }
            BuildInput::Missing if previous.is_none() && !was_member && !member => {
                return false;
            }
            _ => {}
        }
        let changed = previous.is_none_or(|asked| asked.input != *input);
        self.asked.insert(
            key,
            Asked {
                input: input.clone(),
                checked: check,
            },
        );
        changed && matches!(input, BuildInput::Regular(_) | BuildInput::Missing)
    }
}
