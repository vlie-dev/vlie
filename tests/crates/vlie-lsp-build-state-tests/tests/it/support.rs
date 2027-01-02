// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A build folder on disk and the observations of its inputs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_lsp_build_state::observations::{Observation, Outcome};
use vlie_lsp_build_state::prompts::BuildPrompts;
use vlie_sync_dispatch::{BuildInput, BuildInputs, build_input_path};

/// The editor connection that reports unless a test names another.
pub const EDITOR: u64 = 1;

/// A temporary workspace folder.
pub struct Build {
    // Held so the folder lasts as long as the test.
    _dir: tempfile::TempDir,
    pub root: PathBuf,
}

impl Build {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("app");
        std::fs::create_dir(&root).unwrap();
        Self { _dir: dir, root }
    }

    /// The directory that holds the folder, for files outside of it.
    pub fn outside(&self) -> &Path {
        self.root.parent().unwrap()
    }

    /// Write `text` to `relative`, creating its directories.
    pub fn write(&self, relative: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

/// The build inputs a freshness check of `root` finds.
pub fn discover(root: &Path) -> Arc<BuildInputs> {
    Arc::new(vlie_sync_dispatch::check_model(root, None).1)
}

/// A read of `path` under `root` that found `input`.
pub fn observation(
    root: &Path,
    path: &Path,
    membership: &Arc<BuildInputs>,
    input: BuildInput,
) -> Observation {
    Observation {
        reported: path.to_path_buf(),
        physical: build_input_path(path),
        root: root.to_path_buf(),
        membership: Some(membership.clone()),
        outcome: Outcome::Read(input),
    }
}

/// Report `path` from the editor and let its check end at once.
pub fn observe(
    prompts: &mut BuildPrompts,
    root: &Path,
    path: &Path,
    membership: &Arc<BuildInputs>,
    input: BuildInput,
) -> bool {
    let check = start(prompts, EDITOR, root, &[path]);
    let prompt = prompts.observe(
        check,
        &observation(root, path, membership, input),
        Some(membership),
    );
    prompts.finish(check);
    prompt
}

/// Start a check of `paths` for `connection` in the first watch generation.
pub fn start(prompts: &mut BuildPrompts, connection: u64, root: &Path, paths: &[&Path]) -> u64 {
    prompts.start(
        connection,
        paths.iter().map(|path| path.to_path_buf()).collect(),
        vec![root.to_path_buf()],
        0,
    )
}

/// A regular file with the made-up digest `digest`.
pub fn regular(digest: &str) -> BuildInput {
    BuildInput::Regular(digest.to_owned())
}
