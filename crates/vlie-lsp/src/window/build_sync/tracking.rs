// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's build-input observation history, pending reports, and
//! retirement fences. These data only change on the workspace writer.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use vlie_project::{BuildInput, BuildInputs};

use super::{Observation, Outcome};

type Key = (PathBuf, PathBuf);

/// Observations and in-flight checks for the live workspace's build inputs.
#[derive(Default)]
pub(crate) struct BuildPrompts {
    pub(super) asked: FxHashMap<Key, Asked>,
    latest: FxHashMap<u64, FxHashMap<PathBuf, u64>>,
    pub(super) pending: FxHashMap<u64, Pending>,
    pub(super) retired: FxHashMap<Key, Retired>,
    pub(super) next: u64,
    #[cfg(test)]
    pub(super) effects: u64,
}

pub(super) struct Asked {
    input: BuildInput,
    checked: u64,
}

pub(super) struct Pending {
    pub(super) connection: u64,
    pub(super) paths: Vec<PathBuf>,
    pub(super) roots: Vec<PathBuf>,
    watch_generation: u64,
    /// A generation change requires fresh disk admission of live reports.
    pub(super) replay: bool,
}

/// Retirement invalidates checks already in flight, even if the same path
/// joins again. A deletion can still be announced once without storing an
/// observation for the retired file. The fence lives only while an older
/// check can deliver.
pub(super) struct Retired {
    through: u64,
    deletion_asked: bool,
}

impl BuildPrompts {
    pub(super) fn start(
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

    pub(super) fn finish(&mut self, check: u64) {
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

    pub(super) fn accepts(&self, check: u64, observation: &Observation) -> bool {
        self.is_latest(check, &observation.reported)
            && self
                .pending
                .get(&check)
                .is_some_and(|pending| pending.roots.contains(&observation.root))
    }

    /// Retire the observations and check scopes for departed folders. A
    /// surviving connection's checks of its remaining folders stay live.
    pub(crate) fn retain_roots(&mut self, roots: &[PathBuf]) {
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
    pub(crate) fn pause(&mut self) {
        for pending in self.pending.values_mut() {
            pending.replay = true;
        }
    }

    pub(super) fn abandon(&mut self, check: u64, watch_generation: u64) {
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
    pub(super) fn resume(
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
    pub(crate) fn disconnect(&mut self, connection: u64) {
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
    pub(crate) fn reconcile(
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

    pub(super) fn observe(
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

#[cfg(test)]
mod tests {
    use super::super::tests::{discover, observation, observe};
    use super::*;
    use vlie_project::hash_build_input;

    /// Observations are raw bytes, and neither a failed read nor a special
    /// file is assigned the digest of an empty file. Missing breaks the
    /// digest history, including when a file is recreated byte for byte.
    #[test]
    fn build_prompt_distinguishes_create_edit_delete_unreadable_and_recreate() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("build.gradle.kts");
        let mut prompts = BuildPrompts::default();
        let initial = discover(root);
        std::fs::write(&path, []).unwrap();
        let empty = hash_build_input(&path);
        assert!(observe(&mut prompts, root, &path, &initial, empty.clone()));
        let live = discover(root);
        prompts.reconcile(root, Some(&initial), &live);
        assert!(!observe(&mut prompts, root, &path, &live, empty.clone()));
        std::fs::write(&path, [0xff, 0x80]).unwrap();
        let edited = hash_build_input(&path);
        assert_ne!(edited, empty);
        assert!(observe(&mut prompts, root, &path, &live, edited.clone()));
        assert!(!observe(&mut prompts, root, &path, &live, edited.clone()));
        assert!(!observe(
            &mut prompts,
            root,
            &path,
            &live,
            BuildInput::Unreadable
        ));
        assert!(!observe(&mut prompts, root, &path, &live, edited));
        std::fs::remove_file(&path).unwrap();
        assert!(observe(
            &mut prompts,
            root,
            &path,
            &live,
            hash_build_input(&path)
        ));
        assert!(!observe(
            &mut prompts,
            root,
            &path,
            &live,
            hash_build_input(&path)
        ));
        std::fs::write(&path, [0xff, 0x80]).unwrap();
        assert!(observe(
            &mut prompts,
            root,
            &path,
            &live,
            hash_build_input(&path)
        ));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(!observe(
            &mut prompts,
            root,
            &path,
            &live,
            hash_build_input(&path)
        ));
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, [0xff, 0x80]).unwrap();
        assert!(observe(
            &mut prompts,
            root,
            &path,
            &live,
            hash_build_input(&path)
        ));
    }

    #[test]
    fn build_prompt_churn_retires_membership_and_rejects_late_checks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut prompts = BuildPrompts::default();
        for n in 0..32 {
            let path = root.join(format!("script{n}.gradle"));
            std::fs::write(&path, "").unwrap();
            let live = discover(root);
            let digest = hash_build_input(&path);
            assert!(observe(&mut prompts, root, &path, &live, digest.clone()));
            let late = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
            let stale = observation(root, &path, &live, digest.clone());
            std::fs::remove_file(&path).unwrap();
            let absent = discover(root);
            prompts.reconcile(root, Some(&live), &absent);
            assert!(prompts.asked.is_empty());
            assert!(!prompts.observe(late, &stale, Some(&absent)));
            // Even joining the same name again does not restore an older
            // observation. A new check starts a fresh digest history.
            std::fs::write(&path, "").unwrap();
            let rejoined = discover(root);
            prompts.reconcile(root, Some(&absent), &rejoined);
            assert!(!prompts.observe(late, &stale, Some(&rejoined)));
            prompts.finish(late);
            assert!(prompts.retired.is_empty());
            assert!(observe(&mut prompts, root, &path, &rejoined, digest));
            std::fs::remove_file(&path).unwrap();
            prompts.reconcile(root, Some(&rejoined), &absent);
            assert!(prompts.asked.is_empty());
        }
        let path = root.join("pom.xml");
        std::fs::write(&path, "<project/>").unwrap();
        let live = discover(root);
        let digest = hash_build_input(&path);
        assert!(observe(&mut prompts, root, &path, &live, digest.clone()));
        let late = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        prompts.retain_roots(&[]);
        assert!(prompts.asked.is_empty());
        assert!(prompts.pending.is_empty());
        assert!(!prompts.observe(late, &observation(root, &path, &live, digest), Some(&live)));
    }

    /// Native and editor watcher reports can finish out of order. A
    /// confirmed deletion still asks once if membership was retired while
    /// the hash was in flight, then releases all temporary fences.
    #[test]
    fn build_prompt_duplicate_and_retired_deletion_results_are_ordered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("pom.xml");
        std::fs::write(&path, "<project/>").unwrap();
        let live = discover(root);
        let mut prompts = BuildPrompts::default();
        let old = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        let stale = observation(root, &path, &live, hash_build_input(&path));
        let latest = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        std::fs::write(&path, "<project> </project>").unwrap();
        let edited = observation(root, &path, &live, hash_build_input(&path));
        assert!(prompts.observe(latest, &edited, Some(&live)));
        prompts.finish(latest);
        assert!(!prompts.observe(old, &stale, Some(&live)));
        prompts.finish(old);
        std::fs::remove_file(&path).unwrap();
        let deletion = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        let duplicate = prompts.start(2, vec![path.clone()], vec![root.to_path_buf()], 0);
        let absent = discover(root);
        prompts.reconcile(root, Some(&live), &absent);
        let missing = observation(root, &path, &live, BuildInput::Missing);
        assert!(prompts.observe(deletion, &missing, Some(&absent)));
        assert!(!prompts.observe(duplicate, &missing, Some(&absent)));
        prompts.finish(duplicate);
        prompts.finish(deletion);
        assert!(prompts.asked.is_empty());
        assert!(prompts.retired.is_empty());
        assert!(!observe(
            &mut prompts,
            root,
            &path,
            &absent,
            BuildInput::Missing
        ));
    }

    #[test]
    fn build_prompt_untrusted_duplicate_does_not_supersede_trusted_check() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("pom.xml");
        std::fs::write(&path, "<project/>").unwrap();
        let live = discover(root);
        let mut prompts = BuildPrompts::default();
        let trusted = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        let untrusted = prompts.start(2, vec![path.clone()], vec![root.to_path_buf()], 0);
        let mut refused = observation(root, &path, &live, BuildInput::Unreadable);
        refused.outcome = Outcome::Refused("not trusted".to_owned());
        assert!(!prompts.observe(untrusted, &refused, Some(&live)));
        prompts.finish(untrusted);
        let readable = observation(root, &path, &live, hash_build_input(&path));
        assert!(prompts.observe(trusted, &readable, Some(&live)));
        prompts.finish(trusted);
        assert!(!observe(
            &mut prompts,
            root,
            &path,
            &live,
            hash_build_input(&path)
        ));
    }
}
