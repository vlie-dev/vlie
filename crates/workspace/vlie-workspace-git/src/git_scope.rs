// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Git-backed source selection for a trusted workspace.

use std::io::{BufRead, Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_project_model::{discover_git_dirs, is_workspace_trusted};

use crate::delta::is_build_delta_path;


/// Why a Git scope cannot safely select files.
#[derive(Debug, thiserror::Error)]
pub enum GitFallback {
    /// Git is unavailable.
    #[error("git is not installed; install git or run without git scoping")]
    MissingGit,
    /// The workspace is outside a Git working tree.
    #[error("workspace is not in a git work tree; run without git scoping")]
    NotWorkTree,
    /// No initial commit exists.
    #[error("git HEAD is unborn; create an initial commit or run without git scoping")]
    UnbornHead,
    /// Repository configuration may execute commands.
    #[error("workspace is not trusted; run `vlie trust --grant` to trust it")]
    Untrusted,
    /// A project or configuration input changed.
    #[error("build or configuration input changed: {}", .0.display())]
    BuildInputChanged(PathBuf),
    /// Build or configuration inputs differ between the requested ref and the working tree.
    #[error(
        "build files differ from the working tree: {}; check out a separate worktree or match build files before comparing",
        format_paths(.0)
    )]
    BuildFilesChanged(Vec<PathBuf>),
    /// Git refused the operation or returned unexpected data.
    #[error("git failed: {0}")]
    GitFailed(String),
}

/// Difference between a resolved Git ref and the current working tree.
#[derive(Debug, PartialEq, Eq)]
pub struct GitRefDelta {
    /// Workspace-relative source files (`.java`, `.kt`, `.kts`) whose raw blob
    /// bytes at the ref differ from the working tree, or that exist at the ref
    /// and are absent in the working tree.
    pub files: FxHashMap<PathBuf, Vec<u8>>,
    /// Workspace-relative source paths present in the working tree (tracked or
    /// untracked) that are absent at the ref.
    pub removed: FxHashSet<PathBuf>,
}

/// The kind of source change, relative to HEAD.
#[derive(Debug, PartialEq, Eq)]
pub enum GitChangeKind {
    /// A source with no HEAD counterpart.
    Added,
    /// A tracked source changed.
    Modified,
    /// A tracked source was removed.
    Deleted,
    /// A source moved from the given workspace-relative path.
    Renamed(PathBuf),
}

/// Which changes to select relative to HEAD.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GitChangeScope {
    /// Both index and working-tree changes, including untracked sources.
    WorkingTree,
    /// Index changes only.
    Staged,
}

/// A changed source and its raw HEAD bytes, if present.
#[derive(Debug, PartialEq, Eq)]
pub struct GitChange {
    /// Workspace-relative path (destination of a rename).
    pub path: PathBuf,
    /// The change relative to HEAD.
    pub kind: GitChangeKind,
    /// Unfiltered HEAD blob, from the original path for a rename.
    pub head: Option<Vec<u8>>,
}

struct PendingChange {
    change: GitChange,
    head_oid: Option<String>,
}

struct ParsedRefDiff {
    pending_blobs: Vec<(PathBuf, String)>,
    removed: FxHashSet<PathBuf>,
    build_files: Vec<PathBuf>,
}

struct RefExtraInputs {
    referenced_build: FxHashSet<PathBuf>,
    config_names: vlie_workspace_extensions::ConfigNames,
    extension_paths: FxHashSet<PathBuf>,
}

impl RefExtraInputs {
    fn is_extension_input(&self, path: &Path) -> bool {
        path.starts_with(vlie_workspace_extensions::PROJECT_EXTENSIONS_DIR)
            || path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| self.config_names.contains(name))
            || self.extension_paths.contains(path)
    }

    fn is_refused_input(&self, path: &Path) -> bool {
        is_build_input_path(path)
            || self.referenced_build.contains(path)
            || self.is_extension_input(path)
    }
}

/// A Git reader restricted to one trusted workspace.
pub struct GitScope {
    root: PathBuf,
    top: PathBuf,
    executable: PathBuf,
}

impl GitScope {
    /// Substitute the Git executable for deterministic command failure tests.
    #[cfg(feature = "test-utils")]
    pub fn test_set_executable(&mut self, executable: PathBuf) { self.executable = executable; }

    /// Open a workspace's Git scope using per-user workspace trust.
    ///
    /// # Errors
    /// Returns the reason the workspace cannot use Git.
    pub fn new(root: &Path) -> Result<Self, GitFallback> {
        Self::open(root, is_workspace_trusted)
    }

    pub fn open(root: &Path, trusted: impl Fn(&Path) -> bool) -> Result<Self, GitFallback> {
        let dirs = discover_git_dirs(root).ok_or(GitFallback::NotWorkTree)?;
        let root = root.canonicalize().map_err(|_| GitFallback::NotWorkTree)?;
        if !trusted(&root) || root != dirs.top && !trusted(&dirs.top) {
            return Err(GitFallback::Untrusted);
        }
        Ok(Self {
            root,
            top: dirs.top,
            executable: PathBuf::from("git"),
        })
    }

    /// Canonical workspace root for resolving returned relative paths.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.executable);
        command
            .current_dir(&self.root)
            .args(["-c", "core.fsmonitor=false", "--no-optional-locks"])
            .arg("--work-tree")
            .arg(&self.top)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1");
        // Ambient repository selectors must not redirect a trusted read.
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_PREFIX",
            "GIT_CEILING_DIRECTORIES",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn output(&self, args: &[&str]) -> Result<Vec<u8>, GitFallback> {
        let output = self
            .command()
            .args(args)
            .output()
            .map_err(|error| spawn_error(&error))?;
        if !output.status.success() {
            return Err(GitFallback::GitFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(output.stdout)
    }

    /// Read working-tree changes, or just index changes, as selected by `scope`.
    /// Paths are relative to the workspace root. Ignored untracked files are excluded.
    ///
    /// # Errors
    /// Returns a reason to check the whole workspace instead.
    pub fn changes(&self, scope: GitChangeScope) -> Result<Vec<GitChange>, GitFallback> {
        let output = self.status()?;
        let (mut entries, non_source_changed) = self.parse_status(&output, scope)?;
        if !non_source_changed.is_empty() {
            let referenced = self.referenced_build_inputs()?;
            if let Some(path) = non_source_changed
                .into_iter()
                .find(|path| referenced.contains(path))
            {
                return Err(GitFallback::BuildInputChanged(path));
            }
        }
        let blobs =
            self.head_blobs(entries.iter().filter_map(|entry| entry.head_oid.as_deref()))?;
        let mut blobs = blobs.into_iter();
        for entry in &mut entries {
            if entry.head_oid.is_some() {
                entry.change.head = blobs.next();
            }
        }
        entries.sort_unstable_by(|left, right| left.change.path.cmp(&right.change.path));
        Ok(entries.into_iter().map(|entry| entry.change).collect())
    }

    fn referenced_build_inputs(&self) -> Result<FxHashSet<PathBuf>, GitFallback> {
        let tracked = self.output(&["ls-files", "--full-name", "-z", "--", "."])?;
        let untracked = self.output(&[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--full-name",
            "-z",
            "--",
            ".",
        ])?;
        let mut build_files = Vec::new();
        for list in [tracked.as_slice(), untracked.as_slice()] {
            if list.is_empty() {
                continue;
            }
            if list.last() != Some(&0) {
                return Err(invalid_output());
            }
            for path_bytes in list[..list.len() - 1]
                .split(|byte| *byte == 0)
                .filter(|record| !record.is_empty())
            {
                if let Some(rel) = self.relative(path_bytes)?
                    && is_build_input_path(&rel)
                {
                    build_files.push(rel);
                }
            }
        }
        Ok(vlie_sync_inputs::referenced_build_inputs(
            &self.root,
            build_files.iter().map(PathBuf::as_path),
        )
        .into_iter()
        .collect())
    }

    fn status(&self) -> Result<Vec<u8>, GitFallback> {
        self.output(&[
            "-c",
            "status.renames=true",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
            "--renames",
            "--ignore-submodules=all",
            "--",
            ".",
        ])
    }

    fn relative(&self, bytes: &[u8]) -> Result<Option<PathBuf>, GitFallback> {
        let path = native_path(bytes)?;
        if path.as_os_str().is_empty()
            || path
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(invalid_output());
        }
        Ok(self
            .top
            .join(path)
            .strip_prefix(&self.root)
            .ok()
            .map(Path::to_path_buf))
    }

    fn parse_status(
        &self,
        output: &[u8],
        scope: GitChangeScope,
    ) -> Result<(Vec<PendingChange>, Vec<PathBuf>), GitFallback> {
        if output.last() != Some(&0) {
            return Err(invalid_output());
        }
        let mut records = output
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty());
        let mut entries: Vec<PendingChange> = Vec::new();
        let mut non_source_changed: Vec<PathBuf> = Vec::new();
        let staged = scope == GitChangeScope::Staged;
        let mut removed: FxHashMap<PathBuf, usize> = FxHashMap::default();
        let mut saw_head = false;
        while let Some(record) = records.next() {
            if let Some(oid) = record.strip_prefix(b"# branch.oid ") {
                if oid == b"(initial)" {
                    return Err(GitFallback::UnbornHead);
                }
                object_id(oid)?;
                saw_head = true;
                continue;
            }
            if record.starts_with(b"# ") {
                continue;
            }
            if record.starts_with(b"u ") {
                return Err(GitFallback::GitFailed(
                    "working tree has unmerged conflict entries; resolve conflicts before running a git-scoped check"
                        .into(),
                ));
            }
            if let Some(path) = record.strip_prefix(b"? ") {
                if let Some(path) = self.relative(path)? {
                    check_build(&path)?;
                    if !source(&path) {
                        non_source_changed.push(path.clone());
                    }
                    if !staged {
                        // A staged deletion followed by recreation has a HEAD
                        // counterpart even though Git also lists it as untracked.
                        if let Some(entry) =
                            removed.get(&path).and_then(|&index| entries.get_mut(index))
                        {
                            if matches!(entry.change.kind, GitChangeKind::Renamed(_)) {
                                entry.change.kind = GitChangeKind::Added;
                                let oid = entry.head_oid.take();
                                push_change(&mut entries, path, GitChangeKind::Modified, oid);
                            } else {
                                entry.change.kind = GitChangeKind::Modified;
                            }
                        } else {
                            push_change(&mut entries, path, GitChangeKind::Added, None);
                        }
                    }
                }
                continue;
            }
            let rename = record.starts_with(b"2 ");
            if !rename && !record.starts_with(b"1 ") {
                return Err(invalid_output());
            }
            let field_count = if rename { 10 } else { 9 };
            let fields: Vec<_> = record.splitn(field_count, |byte| *byte == b' ').collect();
            if fields.len() != field_count {
                return Err(invalid_output());
            }
            let status = fields
                .get(1)
                .filter(|status| status.len() == 2)
                .ok_or_else(invalid_output)?;
            let path = self.relative(fields.last().ok_or_else(invalid_output)?)?;
            let original = if rename {
                self.relative(records.next().ok_or_else(invalid_output)?)?
            } else {
                None
            };
            for path in path.iter().chain(original.iter()) {
                check_build(path)?;
                if !source(path) {
                    non_source_changed.push(path.clone());
                }
            }
            if staged && status[0] == b'.' {
                continue;
            }
            let head_regular = matches!(fields[3], b"100644" | b"100755");
            let oid = object_id(fields[6])?;
            let oid = if !head_regular || oid.bytes().all(|byte| byte == b'0') {
                None
            } else {
                Some(oid)
            };
            let deleted = status[0] == b'D' || !staged && status[1] == b'D';
            if let Some(original) = original {
                if source(&original) {
                    removed.insert(original.clone(), entries.len());
                }
                match path {
                    Some(path) if source(&original) && !deleted && source(&path) => {
                        push_change(&mut entries, path, GitChangeKind::Renamed(original), oid);
                    }
                    path => {
                        push_change(&mut entries, original, GitChangeKind::Deleted, oid);
                        if !deleted && let Some(path) = path {
                            push_change(&mut entries, path, GitChangeKind::Added, None);
                        }
                    }
                }
            } else if let Some(path) = path {
                let oid = if rename { None } else { oid };
                let kind = if deleted {
                    GitChangeKind::Deleted
                } else if oid.is_none() {
                    GitChangeKind::Added
                } else {
                    GitChangeKind::Modified
                };
                if !deleted || oid.is_some() {
                    if kind == GitChangeKind::Deleted && source(&path) {
                        removed.insert(path.clone(), entries.len());
                    }
                    push_change(&mut entries, path, kind, oid);
                }
            }
        }
        if !saw_head {
            return Err(invalid_output());
        }
        Ok((entries, non_source_changed))
    }

    pub fn head_blobs<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<Vec<Vec<u8>>, GitFallback> {
        let mut input = String::new();
        let mut count = 0;
        for id in ids {
            input.push_str(id);
            input.push('\n');
            count += 1;
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut child = self
            .command()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| spawn_error(&error))?;
        let mut stdin = child.stdin.take().ok_or_else(invalid_output)?;
        let output = std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(input.as_bytes()));
            let output = child
                .wait_with_output()
                .map_err(|error| spawn_error(&error))?;
            let written = writer.join().map_err(|_| invalid_output())?;
            // An early Git failure can close the input pipe before all OIDs
            // are sent. Preserve its stderr instead of reporting that closure.
            if let Err(error) = written
                && (output.status.success() || error.kind() != std::io::ErrorKind::BrokenPipe)
            {
                return Err(spawn_error(&error));
            }
            Ok(output)
        })?;
        if !output.status.success() {
            return Err(GitFallback::GitFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        let mut reader = Cursor::new(output.stdout.as_slice());
        let mut blobs = Vec::with_capacity(count);
        for _ in 0..count {
            let mut header = String::new();
            reader
                .read_line(&mut header)
                .map_err(|error| spawn_error(&error))?;
            let mut fields = header.split_whitespace();
            fields.next().ok_or_else(invalid_output)?;
            if fields.next() != Some("blob") {
                return Err(invalid_output());
            }
            let len: usize = fields
                .next()
                .and_then(|len| len.parse().ok())
                .ok_or_else(invalid_output)?;
            let start = usize::try_from(reader.position()).map_err(|_| invalid_output())?;
            let end = start.checked_add(len).ok_or_else(invalid_output)?;
            let bytes = output.stdout.get(start..end).ok_or_else(invalid_output)?;
            blobs.push(bytes.to_vec());
            reader.set_position(u64::try_from(end).map_err(|_| invalid_output())?);
            let mut terminator = [0];
            reader
                .read_exact(&mut terminator)
                .map_err(|error| spawn_error(&error))?;
            if terminator != *b"\n" {
                return Err(invalid_output());
            }
        }
        if reader.position() != u64::try_from(output.stdout.len()).map_err(|_| invalid_output())? {
            return Err(invalid_output());
        }
        Ok(blobs)
    }

    /// Resolve `reference` to a commit, verify no build or configuration files
    /// differ from the working tree, and read the ref's raw blobs for every
    /// source file that differs from the working tree.
    ///
    /// # Errors
    /// Returns [`GitFallback::BuildFilesChanged`] naming all differing build
    /// files when build or configuration inputs differ, or another
    /// [`GitFallback`] when Git cannot resolve or read the ref.
    pub fn ref_delta(&self, reference: &str) -> Result<GitRefDelta, GitFallback> {
        if reference.is_empty() || reference.starts_with('-') {
            return Err(GitFallback::GitFailed(format!(
                "invalid git ref '{reference}'"
            )));
        }
        let spec = format!("{reference}^{{commit}}");
        let resolved = self
            .command()
            .args(["rev-parse", "--verify", "--quiet", &spec])
            .output()
            .map_err(|error| spawn_error(&error))?;
        if !resolved.status.success() {
            let stderr = String::from_utf8_lossy(&resolved.stderr).trim().to_owned();
            let message = if stderr.is_empty() {
                format!("unknown git ref '{reference}'")
            } else {
                stderr
            };
            return Err(GitFallback::GitFailed(message));
        }
        let commit = object_id(resolved.stdout.trim_ascii())?;
        let diff_output = self.output(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--no-relative",
            "--ignore-submodules=all",
            "--no-abbrev",
            "--raw",
            "-z",
            &commit,
            "--",
            ".",
        ])?;
        let untracked_output = self.output(&[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--full-name",
            "-z",
            "--",
            ".",
        ])?;
        let tracked_output = self.output(&["ls-files", "--full-name", "-z", "--", "."])?;
        let extra_inputs = self.ref_extra_inputs(&tracked_output, &untracked_output)?;
        let ignored_output = self.ignored_ref_inputs(&extra_inputs)?;
        let ParsedRefDiff {
            pending_blobs,
            removed,
            mut build_files,
        } = self.parse_ref_diff(
            &diff_output,
            &untracked_output,
            &ignored_output,
            &extra_inputs,
        )?;
        if !build_files.is_empty() {
            build_files.sort_unstable();
            build_files.dedup();
            return Err(GitFallback::BuildFilesChanged(build_files));
        }
        let blobs = self.head_blobs(pending_blobs.iter().map(|(_, oid)| oid.as_str()))?;
        let mut files =
            FxHashMap::with_capacity_and_hasher(pending_blobs.len(), Default::default());
        for ((path, _), bytes) in pending_blobs.into_iter().zip(blobs) {
            files.insert(path, bytes);
        }
        Ok(GitRefDelta { files, removed })
    }

    fn ignored_ref_inputs(&self, extra: &RefExtraInputs) -> Result<Vec<u8>, GitFallback> {
        let mut command = self.command();
        command.args([
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--full-name",
            "-z",
            "--",
            "*.java",
            "*.kt",
            "*.kts",
            vlie_workspace_extensions::PROJECT_EXTENSIONS_DIR,
        ]);
        for name in extra.config_names.names() {
            command.arg(name.as_str());
            command.arg(format!("*/{name}"));
        }
        for path in &extra.extension_paths {
            command.arg(path);
        }
        let output = command.output().map_err(|error| spawn_error(&error))?;
        if !output.status.success() {
            return Err(GitFallback::GitFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(output.stdout)
    }

    fn ref_extra_inputs(
        &self,
        tracked_output: &[u8],
        untracked_output: &[u8],
    ) -> Result<RefExtraInputs, GitFallback> {
        let mut build_files = Vec::new();
        for list in [tracked_output, untracked_output] {
            if list.is_empty() {
                continue;
            }
            if list.last() != Some(&0) {
                return Err(invalid_output());
            }
            for path_bytes in list[..list.len() - 1]
                .split(|byte| *byte == 0)
                .filter(|record| !record.is_empty())
            {
                if let Some(rel) = self.relative(path_bytes)?
                    && is_build_input_path(&rel)
                {
                    build_files.push(rel);
                }
            }
        }
        let referenced_build: FxHashSet<PathBuf> = vlie_sync_inputs::referenced_build_inputs(
            &self.root,
            build_files.iter().map(PathBuf::as_path),
        )
        .into_iter()
        .collect();
        let config_names = vlie_workspace_extensions::ConfigNames::for_workspace(
            &self.root,
            vlie_workspace_extensions::ExtensionTrust::Trusted,
        );
        let extension_config =
            vlie_workspace_extensions::read_extension_config(&self.root, &config_names);
        let extension_paths: FxHashSet<PathBuf> = extension_config
            .watched_paths()
            .into_iter()
            .filter_map(|path| path.strip_prefix(&self.root).ok().map(Path::to_path_buf))
            .collect();
        Ok(RefExtraInputs {
            referenced_build,
            config_names,
            extension_paths,
        })
    }

    fn parse_ref_diff(
        &self,
        diff_output: &[u8],
        untracked_output: &[u8],
        ignored_output: &[u8],
        extra: &RefExtraInputs,
    ) -> Result<ParsedRefDiff, GitFallback> {
        let mut pending_blobs: Vec<(PathBuf, String)> = Vec::new();
        let mut present_at_ref: FxHashSet<PathBuf> = FxHashSet::default();
        let mut removed: FxHashSet<PathBuf> = FxHashSet::default();
        let mut build_files: Vec<PathBuf> = Vec::new();

        if !diff_output.is_empty() {
            if diff_output.last() != Some(&0) {
                return Err(invalid_output());
            }
            let mut records = diff_output[..diff_output.len() - 1].split(|byte| *byte == 0);
            while let Some(meta) = records.next() {
                if meta.is_empty() {
                    continue;
                }
                let path_bytes = records.next().ok_or_else(invalid_output)?;
                let body = meta.strip_prefix(b":").ok_or_else(invalid_output)?;
                let fields: Vec<_> = body.split(|byte| *byte == b' ').collect();
                if fields.len() != 5 {
                    return Err(invalid_output());
                }
                let old_mode = fields[0];
                let old_oid = object_id(fields[2])?;
                let Some(path) = self.relative(path_bytes)? else {
                    continue;
                };
                if extra.is_refused_input(&path) {
                    build_files.push(path);
                    continue;
                }
                if !is_overlay_source(&path) {
                    continue;
                }
                let old_regular = matches!(old_mode, b"100644" | b"100755");
                let old_present = old_regular && !old_oid.bytes().all(|byte| byte == b'0');
                if old_present {
                    present_at_ref.insert(path.clone());
                    pending_blobs.push((path, old_oid));
                } else {
                    removed.insert(path);
                }
            }
        }

        if !untracked_output.is_empty() {
            if untracked_output.last() != Some(&0) {
                return Err(invalid_output());
            }
            for path_bytes in untracked_output[..untracked_output.len() - 1]
                .split(|byte| *byte == 0)
                .filter(|record| !record.is_empty())
            {
                let Some(path) = self.relative(path_bytes)? else {
                    continue;
                };
                if extra.is_refused_input(&path) {
                    build_files.push(path);
                    continue;
                }
                if is_overlay_source(&path) && !present_at_ref.contains(&path) {
                    removed.insert(path);
                }
            }
        }

        if !ignored_output.is_empty() {
            if ignored_output.last() != Some(&0) {
                return Err(invalid_output());
            }
            for path_bytes in ignored_output[..ignored_output.len() - 1]
                .split(|byte| *byte == 0)
                .filter(|record| !record.is_empty())
            {
                let Some(path) = self.relative(path_bytes)? else {
                    continue;
                };
                if extra.is_extension_input(&path) {
                    build_files.push(path);
                    continue;
                }
                if is_overlay_source(&path) && !present_at_ref.contains(&path) {
                    removed.insert(path);
                }
            }
        }

        Ok(ParsedRefDiff {
            pending_blobs,
            removed,
            build_files,
        })
    }

    /// List Java, Kotlin and Kotlin script paths changed between the merge base
    /// of `reference` and HEAD.
    /// Deleted paths are excluded because they have no source at HEAD.
    ///
    /// # Errors
    /// Returns the Git failure or fallback reason.
    pub fn changed_since(&self, reference: &str) -> Result<Vec<PathBuf>, GitFallback> {
        // Only committed revisions determine this scope. Checking HEAD must
        // not scan the working tree or apply the working-tree build fallback.
        let head = self
            .command()
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()
            .map_err(|error| spawn_error(&error))?;
        if !head.status.success() {
            return if head.stderr.is_empty() {
                Err(GitFallback::UnbornHead)
            } else {
                Err(GitFallback::GitFailed(
                    String::from_utf8_lossy(&head.stderr).trim().to_owned(),
                ))
            };
        }
        object_id(head.stdout.trim_ascii())?;
        let base = self.output(&["merge-base", "--", "HEAD", reference])?;
        let base = object_id(base.trim_ascii())?;
        let output = self.output(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--no-relative",
            "--diff-filter=ACMRT",
            "--name-only",
            "-z",
            &base,
            "HEAD",
            "--",
            ".",
        ])?;
        if !output.is_empty() && output.last() != Some(&0) {
            return Err(invalid_output());
        }
        let mut paths = Vec::new();
        for name in output
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty())
        {
            if let Some(path) = self.relative(name)?
                && matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("java" | "kt" | "kts")
                )
            {
                paths.push(path);
            }
        }
        paths.sort_unstable();
        Ok(paths)
    }
}

fn native_path(bytes: &[u8]) -> Result<&Path, GitFallback> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(Path::new(std::ffi::OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes)
            .map(Path::new)
            .map_err(|_| invalid_output())
    }
}

fn object_id(bytes: &[u8]) -> Result<String, GitFallback> {
    if !matches!(bytes.len(), 40 | 64) || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return Err(invalid_output());
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| invalid_output())
}

fn invalid_output() -> GitFallback {
    GitFallback::GitFailed("unexpected git output".into())
}
fn spawn_error(error: &std::io::Error) -> GitFallback {
    if error.kind() == std::io::ErrorKind::NotFound {
        GitFallback::MissingGit
    } else {
        GitFallback::GitFailed(error.to_string())
    }
}
fn source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("java" | "kt")
    )
}
fn is_overlay_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("java" | "kt" | "kts")
    )
}
fn is_build_input_path(path: &Path) -> bool {
    path.ends_with(".vlie.toml")
        || path.ends_with(".vlie/project.json")
        || is_build_delta_path(path)
}
fn check_build(path: &Path) -> Result<(), GitFallback> {
    if is_build_input_path(path) {
        return Err(GitFallback::BuildInputChanged(path.to_path_buf()));
    }
    Ok(())
}
fn format_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}
fn push_change(
    entries: &mut Vec<PendingChange>,
    path: PathBuf,
    kind: GitChangeKind,
    oid: Option<String>,
) {
    if source(&path) {
        entries.push(PendingChange {
            change: GitChange {
                path,
                kind,
                head: None,
            },
            head_oid: oid,
        });
    }
}
