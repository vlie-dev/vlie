// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Discovery and verdicts of a workspace folder's model freshness.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_sync_dispatch::{BuildInputs, build_input_path};

/// What the server knows about each folder's model.
#[derive(Default)]
pub struct Staleness {
    folders: FxHashMap<PathBuf, Folder>,
    /// The latest check of each folder, so an earlier one's verdict is
    /// dropped.
    latest: FxHashMap<PathBuf, u64>,
    next: u64,
}

impl Staleness {
    /// Allocate the next generation of a freshness check and record its roots.
    pub fn start(&mut self, roots: &[PathBuf]) -> u64 {
        self.next += 1;
        for root in roots {
            self.latest.insert(root.clone(), self.next);
        }
        self.next
    }

    /// The number of freshness checks started in this workspace.
    pub fn started(&self) -> u64 {
        self.next
    }

    /// Whether this generation is the latest check for the specified root.
    pub fn is_current(&self, root: &Path, generation: u64) -> bool {
        self.latest.get(root) == Some(&generation)
    }

    /// Installed verdicts, including the build-input discovery for each root.
    pub fn folders(&self) -> impl Iterator<Item = (&PathBuf, &Folder)> + '_ {
        self.folders.iter()
    }

    /// Publish a folder's current verdict and reconcile its build observations.
    pub fn install(
        &mut self,
        root: PathBuf,
        generation: u64,
        folder: Folder,
        prompts: &mut crate::prompts::BuildPrompts,
    ) {
        if self.is_current(&root, generation) {
            prompts.reconcile(
                &root,
                self.folders.get(&root).map(|folder| folder.inputs.as_ref()),
                folder.inputs.as_ref(),
            );
            self.folders.insert(root, folder);
        }
    }

    /// Folders whose build inputs include any changed path.
    pub fn affected_roots<'a>(
        &self,
        open: &[PathBuf],
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut selected = FxHashSet::default();
        for path in paths {
            for root in open {
                if selected.contains(root.as_path()) {
                    continue;
                }
                let affected = match self.folders.get(root) {
                    Some(folder) => folder.inputs.affected_by(path),
                    // Its inputs are not known yet. A watcher can report
                    // the physical name of a folder opened through a link.
                    None => {
                        path.starts_with(root)
                            || build_input_path(path).starts_with(build_input_path(root))
                    }
                };
                if affected {
                    selected.insert(root.as_path());
                    roots.push(root.clone());
                }
            }
            if selected.len() == open.len() {
                break;
            }
        }
        roots
    }

    /// The latest build-input discovery for this folder, if installed.
    pub fn inputs(&self, root: &Path) -> Option<&Arc<BuildInputs>> {
        self.folders.get(root).map(|folder| &folder.inputs)
    }

    /// Forget discovery and generations when folders leave the workspace.
    pub fn retain_roots(&mut self, roots: &[PathBuf]) {
        let roots: FxHashSet<&Path> = roots.iter().map(PathBuf::as_path).collect();
        self.folders
            .retain(|root, _| roots.contains(root.as_path()));
        self.latest.retain(|root, _| roots.contains(root.as_path()));
    }

    /// Check the reported name and its spelling under the physical root.
    /// Both use the installed discovery, without consulting disk.
    pub fn allows_file(&self, root: &Path, path: &Path) -> bool {
        self.folders.get(root).is_some_and(|folder| {
            folder.inputs.allows_file(path)
                || path.strip_prefix(root).is_ok_and(|relative| {
                    folder
                        .inputs
                        .allows_file(&folder.physical_root.join(relative))
                })
        })
    }
}

/// The verdict of one folder's check.
#[derive(Clone, Debug)]
pub struct Folder {
    physical_root: PathBuf,
    /// The files the folder's diagnostic goes on, none when its model isn't
    /// stale.
    pub anchors: Vec<PathBuf>,
    /// Where a change can alter the verdict from.
    pub inputs: Arc<BuildInputs>,
}

impl Folder {
    /// Construct a folder freshness verdict from its resolved physical root,
    /// stale diagnostic anchors, and discovered build inputs.
    pub fn new(physical_root: PathBuf, anchors: Vec<PathBuf>, inputs: Arc<BuildInputs>) -> Self {
        Self {
            physical_root,
            anchors,
            inputs,
        }
    }

    /// Resolved physical directory of the checked workspace folder.
    pub fn physical_root(&self) -> &Path {
        &self.physical_root
    }
}

/// Port that evaluates one workspace folder's build-model freshness on disk.
pub trait ModelCheck: Send + Sync {
    /// Reads the folder's build inputs and returns its canonicalized verdict.
    fn check(&self, root: PathBuf) -> (PathBuf, Folder);
}

/// Production [`ModelCheck`] adapter that reads and hashes build files on disk.
#[derive(Copy, Clone, Debug, Default)]
pub struct DiskModelCheck;

impl ModelCheck for DiskModelCheck {
    fn check(&self, root: PathBuf) -> (PathBuf, Folder) {
        check(root)
    }
}

/// Read one folder's freshness verdict and its physical diagnostic anchors.
pub fn check(root: PathBuf) -> (PathBuf, Folder) {
    // A folder without a model that loads has no last sync to be stale
    // against.
    let model = vlie_sync_dispatch::load_project_config(&root)
        .ok()
        .flatten();
    let (freshness, inputs) = vlie_sync_dispatch::check_model(&root, model.as_ref());
    let folder = Folder {
        physical_root: build_input_path(&root),
        anchors: vlie_sync_dispatch::stale_anchors(&root, freshness.changed())
            .iter()
            .map(|path| vlie_vfs::Vfs::canonical_path(path))
            .collect(),
        inputs: Arc::new(inputs),
    };
    (root, folder)
}
