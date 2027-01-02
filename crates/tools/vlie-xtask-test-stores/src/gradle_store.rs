// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepares a read-only Gradle store of derived native libraries and compiled
//! init-script caches for Gradle sync tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use vlie_xtask_core::filesystem::OsFiles;
use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem};
use vlie_xtask_core::process::find_on_path;

/// Bundled Gradle init script whose compiled form every Gradle sync test needs.
const INIT_SCRIPT_PATH: &str = "crates/workspace/vlie-sync-gradle/src/vlie-gradle-init.gradle";

/// Source file declaring `PROJECT_CONFIG_VERSION` for `@SCHEMA@` substitution.
const PROJECT_MODEL_PATH: &str = "crates/workspace/vlie-project-model/src/model.rs";

/// Versioned cache subdirectories inside `caches/<gradle-version>/` that are
/// path-independent and reused across separate `GRADLE_USER_HOME` directories.
const REUSABLE_VERSIONED_CACHES: &[&str] =
    &[COMPILED_SCRIPTS, "generated-gradle-jars", "kotlin-dsl"];

/// The cache that holds the compiled init script.
const COMPILED_SCRIPTS: &str = "groovy-dsl";

/// Marker file written at the root of a prepared Gradle test store so later
/// runs can safely replace an existing store without touching unrelated paths.
const STORE_MARKER: &str = ".vlie-gradle-test-store";

/// Arguments for `cargo xtask gradle-test-store`.
#[derive(clap::Args)]
pub struct GradleTestStoreArgs {
    /// Directory to populate with the prepared read-only Gradle store. Must be
    /// missing, empty, or an earlier store written by this command.
    pub(crate) output: PathBuf,
}

/// Populates a read-only Gradle cache store for Gradle sync tests.
///
/// # Errors
/// Returns an error when Gradle cannot compile the store or publication fails.
pub fn run(root: &Path, args: &GradleTestStoreArgs) -> Result<()> {
    let scratch = tempfile::Builder::new()
        .prefix("vlie-gradle-store-")
        .tempdir()?;
    let parent = parent_directory(&args.output);
    fs::create_dir_all(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".vlie-gradle-store-")
        .tempdir_in(parent)?;
    let backup = backup_path(staging.path())?;
    let result = GradleStore::new(&args.output).prepare(
        &mut OsFiles,
        root,
        scratch.path(),
        staging.path(),
        find_on_path("gradle").as_deref(),
        |_, command| command.output(),
    );
    if result.is_ok() {
        // The temporary directory now has the output's name. Do not remove
        // an entry that might subsequently occupy its former name.
        drop(staging.keep());
    } else if directory_has_entries(staging.path()) || entry_remains(&backup) {
        let saved = staging.keep();
        return result.with_context(|| {
            format!(
                "Gradle store staging retained at {} or {}",
                saved.display(),
                backup.display()
            )
        });
    }
    result
}

fn parent_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn backup_path(staged: &Path) -> Result<PathBuf> {
    let mut name = staged
        .file_name()
        .context("the staging directory has a name")?
        .to_owned();
    name.push(".old");
    Ok(staged.with_file_name(name))
}

fn directory_has_entries(path: &Path) -> bool {
    match fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_some(),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

fn entry_remains(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Validates the reserved sibling and its backup name before any extraction.
fn staging_backup(files: &dyn FileSystem, output: &Path, staged: &Path) -> Result<PathBuf> {
    // Moving a sealed directory between parents needs write permission to
    // update its `..` entry on Linux. Both renames must be between siblings.
    let parent = files.canonicalize(parent_directory(output))?;
    let staging_parent = files.canonicalize(parent_directory(staged))?;
    anyhow::ensure!(
        parent == staging_parent,
        "the Gradle staging directory and output must have the same parent"
    );
    let backup = backup_path(staged)?;
    anyhow::ensure!(
        staged.file_name() != output.file_name() && backup.file_name() != output.file_name(),
        "the staging directory and backup must be distinct from the output"
    );
    anyhow::ensure!(
        files.entry_kind(staged)? == EntryKind::Directory,
        "the staging entry {} is not a real directory",
        staged.display()
    );
    anyhow::ensure!(
        files.children(staged)?.is_empty(),
        "a staging entry already exists inside {}",
        staged.display()
    );
    require_absent(files, &backup)?;
    Ok(backup)
}

fn require_absent(files: &dyn FileSystem, path: &Path) -> Result<()> {
    match files.entry_kind(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        Ok(_) => bail!("staging entry {} already exists", path.display()),
    }
}

/// Compiles the bundled init script in a fresh Gradle user home and returns
/// the root of its derived caches. The supplied runner executes against the
/// same filesystem as the scratch project.
///
/// # Errors
/// Returns a source, scratch project, missing tool, or Gradle process error.
fn compile_init_script(
    files: &mut dyn FileSystem,
    root: &Path,
    scratch: &Path,
    gradle: Option<&Path>,
    mut execute: impl FnMut(&mut dyn FileSystem, &mut Command) -> std::io::Result<std::process::Output>,
) -> Result<PathBuf> {
    let model = files
        .read_text(&root.join(PROJECT_MODEL_PATH))
        .with_context(|| format!("reading {PROJECT_MODEL_PATH}"))?;
    let template = files
        .read_text(&root.join(INIT_SCRIPT_PATH))
        .with_context(|| format!("reading {INIT_SCRIPT_PATH}"))?;
    let init_script = init_script_from_sources(&model, &template)?;
    let project = scratch.join("project");
    let raw_home = scratch.join("gradle-home");
    let daemon_dir = scratch.join("daemon");
    let init_path = scratch.join("vlie-gradle-init.gradle");

    files.create_dir_all(&project.join("src/main/java"))?;
    files.write(
        &project.join("settings.gradle"),
        b"rootProject.name = 'seed'\n",
    )?;
    files.write(&project.join("build.gradle"), b"plugins { id 'java' }\n")?;
    files.write(&project.join("src/main/java/Seed.java"), b"class Seed {}\n")?;
    files.write(&init_path, init_script.as_bytes())?;

    let gradle = gradle.context("Gradle must be installed via mise")?;
    let mut registry_opt = std::ffi::OsString::from("-Dorg.gradle.daemon.registry.base=");
    registry_opt.push(&daemon_dir);
    let mut command = Command::new(gradle);
    command
        .current_dir(&project)
        .env("GRADLE_USER_HOME", &raw_home)
        .env_remove("GRADLE_RO_DEP_CACHE")
        .args([
            "--no-daemon",
            "--offline",
            "--max-workers=1",
            "-Dorg.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1",
            "--init-script",
        ])
        .arg(&init_path)
        .args([
            "vliePrepareClasspath",
            "vlieProjectModel",
            "--continue",
            "--quiet",
        ])
        .arg(registry_opt);
    let output =
        execute(files, &mut command).with_context(|| format!("starting {}", gradle.display()))?;
    if !output.status.success() {
        bail!(
            "Gradle failed while preparing the test store (exit {}):\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(raw_home)
}

/// Validates the output without changing it so an unrelated path is safe
/// even when a later preparation step fails.
fn existing_target(files: &dyn FileSystem, output: &Path) -> Result<bool> {
    match files.entry_kind(output) {
        Ok(EntryKind::Directory) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
        Ok(_) => bail!(
            "refusing to overwrite {}: path exists and is not a directory",
            output.display()
        ),
    }
    let marked = match files.entry_kind(&output.join(STORE_MARKER)) {
        Ok(EntryKind::File) => true,
        Ok(_) => false,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if marked || files.children(output)?.is_empty() {
        return Ok(true);
    }
    bail!(
        "refusing to overwrite {}: directory is not empty and does not contain {STORE_MARKER}",
        output.display()
    )
}

/// Substitute the model's declared schema version into the bundled init script.
///
/// # Errors
/// Returns an error if the model source has no valid schema declaration.
pub fn init_script_from_sources(model: &str, template: &str) -> Result<String> {
    let schema = parse_project_config_version(model)?;
    Ok(template.replace("@SCHEMA@", &schema.to_string()))
}

/// The directory of a derived, read-only Gradle cache store.
pub struct GradleStore<'a> {
    path: &'a Path,
}

impl<'a> GradleStore<'a> {
    /// Select a store directory. No files are touched until an operation runs.
    pub fn new(path: &'a Path) -> Self {
        Self { path }
    }

    /// Compiles the bundled init script and publishes its reusable Gradle
    /// caches through the supplied filesystem and runner.
    ///
    /// # Errors
    /// Rejects an unrelated output directory, missing Gradle, failed build,
    /// incomplete derived cache or failed publication.
    pub fn prepare(
        &self,
        files: &mut dyn FileSystem,
        root: &Path,
        scratch: &Path,
        staging: &Path,
        gradle: Option<&Path>,
        execute: impl FnMut(&mut dyn FileSystem, &mut Command) -> std::io::Result<std::process::Output>,
    ) -> Result<()> {
        existing_target(files, self.path)?;
        let raw_home = compile_init_script(files, root, scratch, gradle, execute)?;
        self.populate_from(files, &raw_home, staging)
    }

    /// Extract reusable caches from a Gradle user home into a staged store,
    /// then publish it. The staging directory must be a reserved, empty
    /// sibling of the output. The previous store, if any, is renamed to
    /// the sibling with the staging name and `.old` suffix.
    ///
    /// # Errors
    /// Returns an error on an invalid target, an incomplete cache, or any
    /// filesystem failure. A failed extraction retains the previous store.
    pub fn populate_from(
        &self,
        files: &mut dyn FileSystem,
        raw_home: &Path,
        staging: &Path,
    ) -> Result<()> {
        existing_target(files, self.path)?;
        let staged = staging;
        let backup = staging_backup(files, self.path, staged)?;
        if let Err(error) = extract_reusable_store(files, raw_home, staged)
            .and_then(|()| make_tree_readonly(files, staged))
        {
            return Err(discard_after_failure(files, staged, error));
        }
        // Validate again after preparing the replacement, and validate the
        // actual moved entry before discarding it. A concurrent change can
        // never turn an unrelated directory into a disposable backup.
        let existing = existing_target(files, self.path)
            .map_err(|error| discard_after_failure(files, staged, error))?;
        if existing {
            require_absent(files, &backup)
                .map_err(|error| discard_after_failure(files, staged, error))?;
            files
                .rename(self.path, &backup)
                .with_context(|| format!("staging existing {}", self.path.display()))
                .map_err(|error| discard_after_failure(files, staged, error))?;
            if let Err(error) = existing_target(files, &backup).and_then(|present| {
                anyhow::ensure!(present, "staged existing store is missing");
                Ok(())
            }) {
                return Err(restore_after_failure(
                    files, staged, &backup, self.path, error,
                ));
            }
        }
        if let Err(error) = files.rename(staged, self.path) {
            let error =
                anyhow::Error::new(error).context(format!("publishing {}", self.path.display()));
            return Err(if existing {
                restore_after_failure(files, staged, &backup, self.path, error)
            } else {
                discard_after_failure(files, staged, error)
            });
        }
        if existing {
            discard_store(files, &backup)?;
        }
        Ok(())
    }
}

fn restore_after_failure(
    files: &mut dyn FileSystem,
    staged: &Path,
    backup: &Path,
    output: &Path,
    failure: anyhow::Error,
) -> anyhow::Error {
    if let Err(error) = files.rename(backup, output) {
        return failure.context(format!(
            "restoring {} from {} failed: {error}",
            output.display(),
            backup.display()
        ));
    }
    discard_after_failure(files, staged, failure)
}

fn discard_after_failure(
    files: &mut dyn FileSystem,
    staged: &Path,
    failure: anyhow::Error,
) -> anyhow::Error {
    match discard_store(files, staged) {
        Ok(()) => failure,
        Err(error) => failure.context(format!("discarding {} failed: {error:#}", staged.display())),
    }
}

fn discard_store(files: &mut dyn FileSystem, path: &Path) -> Result<()> {
    match files.entry_kind(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
        Ok(EntryKind::Directory) => {}
        Ok(_) => bail!("refusing to discard non-directory {}", path.display()),
    }
    make_tree_writable(files, path)?;
    files.remove_tree(path)?;
    Ok(())
}

/// Extract `pub const PROJECT_CONFIG_VERSION: u32 = <N>;` from `model.rs`.
fn parse_project_config_version(text: &str) -> Result<u32> {
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("pub const PROJECT_CONFIG_VERSION: u32 = ")
            && let Some(num) = rest.strip_suffix(';')
        {
            return num
                .trim()
                .parse::<u32>()
                .with_context(|| format!("parsing PROJECT_CONFIG_VERSION from {trimmed}"));
        }
    }
    bail!("PROJECT_CONFIG_VERSION not found in model source")
}

/// Copy only path-independent derived caches (`native/` and versioned
/// `groovy-dsl`, `generated-gradle-jars`, `kotlin-dsl`).
///
/// Under `native/`, `<library>.lock` files are preserved because Gradle's
/// `NativeLibraryLocator` reads their `true` flag to reuse unpacked native
/// libraries instead of extracting them again. Lock files and `gc.properties`
/// are stripped only under `caches/`.
///
/// Fails, and writes nothing, when Gradle compiled no script, because a store
/// without the compiled init script saves the tests nothing.
fn extract_reusable_store(files: &mut dyn FileSystem, raw_home: &Path, dest: &Path) -> Result<()> {
    let mut caches = Vec::new();
    let caches_src = raw_home.join("caches");
    if real_directory(files, &caches_src)? {
        for entry in files.children(&caches_src)? {
            if files.entry_kind(&entry)? != EntryKind::Directory {
                continue;
            }
            for &subdir in REUSABLE_VERSIONED_CACHES {
                let src = entry.join(subdir);
                if real_directory(files, &src)? {
                    let version = entry
                        .file_name()
                        .context("a cache directory has a version")?;
                    let dst = dest.join("caches").join(version).join(subdir);
                    caches.push((subdir, src, dst));
                }
            }
        }
    }
    if !caches
        .iter()
        .any(|(subdir, ..)| *subdir == COMPILED_SCRIPTS)
    {
        bail!("Gradle left no compiled init script (caches/<version>/{COMPILED_SCRIPTS})");
    }

    files.create_dir_all(dest)?;
    files.write(&dest.join(STORE_MARKER), b"vlie-gradle-test-store\n")?;
    let native_src = raw_home.join("native");
    if real_directory(files, &native_src)? {
        copy_tree(files, &native_src, &dest.join("native"), false)?;
    }
    for (_, src, dst) in caches {
        copy_tree(files, &src, &dst, true)?;
    }
    Ok(())
}

fn real_directory(files: &dyn FileSystem, path: &Path) -> Result<bool> {
    match files.entry_kind(path) {
        Ok(EntryKind::Directory) => Ok(true),
        Ok(EntryKind::Symlink | EntryKind::Other) => bail!(
            "{} is neither a file nor a directory, and the store would lack it",
            path.display()
        ),
        Ok(EntryKind::File) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn should_skip_cache_file(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    name.ends_with(".lock") || name == "gc.properties"
}

fn copy_tree(
    files: &mut dyn FileSystem,
    src: &Path,
    dst: &Path,
    strip_cache_metadata: bool,
) -> Result<()> {
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((src_dir, dst_dir)) = stack.pop() {
        files.create_dir_all(&dst_dir)?;
        for entry in files.children(&src_dir)? {
            let name = entry.file_name().context("a cache entry has a name")?;
            let target = dst_dir.join(name);
            match files.entry_kind(&entry)? {
                EntryKind::Directory => stack.push((entry, target)),
                EntryKind::File if !strip_cache_metadata || !should_skip_cache_file(name) => {
                    files.copy_file(&entry, &target)?;
                }
                EntryKind::File => {}
                _ => bail!(
                    "{} is neither a file nor a directory, and the store would lack it",
                    entry.display()
                ),
            }
        }
    }
    Ok(())
}

fn make_tree_readonly(files: &mut dyn FileSystem, root: &Path) -> Result<()> {
    let mut dirs = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for path in files.children(&dir)? {
            match files.entry_kind(&path)? {
                EntryKind::Directory => stack.push(path),
                EntryKind::File => files.set_readonly(&path, true)?,
                _ => bail!("{} is neither a file nor a directory", path.display()),
            }
        }
        dirs.push(dir);
    }
    // Mark directories read-only bottom-up after their children are updated.
    for dir in dirs.into_iter().rev() {
        files.set_readonly(&dir, true)?;
    }
    Ok(())
}

fn make_tree_writable(files: &mut dyn FileSystem, root: &Path) -> Result<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        files.set_readonly(&dir, false)?;
        for path in files.children(&dir)? {
            match files.entry_kind(&path)? {
                EntryKind::Directory => stack.push(path),
                EntryKind::File => files.set_readonly(&path, false)?,
                _ => {}
            }
        }
    }
    Ok(())
}
