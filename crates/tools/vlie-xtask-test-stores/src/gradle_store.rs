// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepares a read-only Gradle store of derived native libraries and compiled
//! init-script caches for Gradle sync tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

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
pub fn run(root: &Path, args: &GradleTestStoreArgs) -> Result<()> {
    let init_script = read_init_script(root)?;

    let scratch = tempfile::Builder::new()
        .prefix("vlie-gradle-store-")
        .tempdir()?;
    let project = scratch.path().join("project");
    let raw_home = scratch.path().join("gradle-home");
    let daemon_dir = scratch.path().join("daemon");
    let init_path = scratch.path().join("vlie-gradle-init.gradle");

    fs::create_dir_all(project.join("src/main/java"))?;
    fs::write(
        project.join("settings.gradle"),
        "rootProject.name = 'seed'\n",
    )?;
    fs::write(project.join("build.gradle"), "plugins { id 'java' }\n")?;
    fs::write(project.join("src/main/java/Seed.java"), "class Seed {}\n")?;
    fs::write(&init_path, init_script)?;

    let gradle = find_on_path("gradle").context("Gradle must be installed via mise")?;
    let mut registry_opt = std::ffi::OsString::from("-Dorg.gradle.daemon.registry.base=");
    registry_opt.push(&daemon_dir);

    let output = Command::new(&gradle)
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
        .arg(registry_opt)
        .output()
        .with_context(|| format!("starting {}", gradle.display()))?;

    if !output.status.success() {
        bail!(
            "Gradle failed while preparing the test store (exit {}):\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    prepare_output_dir(&args.output)?;
    extract_reusable_store(&raw_home, &args.output)?;
    make_tree_readonly(&args.output)?;
    Ok(())
}

/// Accept a missing directory, an empty directory, or a directory previously
/// populated by this command (carrying `STORE_MARKER`), and refuse any other
/// existing path so a mistyped argument never destroys unrelated files.
fn prepare_output_dir(output: &Path) -> Result<()> {
    if !output.exists() {
        return Ok(());
    }
    if !output.is_dir() {
        bail!(
            "refusing to overwrite {}: path exists and is not a directory",
            output.display()
        );
    }
    if output.join(STORE_MARKER).is_file() {
        make_tree_writable(output)?;
        fs::remove_dir_all(output)
            .with_context(|| format!("removing existing {}", output.display()))?;
        return Ok(());
    }
    if fs::read_dir(output)?.next().is_none() {
        return Ok(());
    }
    bail!(
        "refusing to overwrite {}: directory is not empty and does not contain {STORE_MARKER}",
        output.display()
    )
}

/// Read the runtime's bundled init script and substitute its model schema.
fn read_init_script(root: &Path) -> Result<String> {
    let schema = parse_project_config_version(&root.join(PROJECT_MODEL_PATH))?;
    let init_template = fs::read_to_string(root.join(INIT_SCRIPT_PATH))
        .with_context(|| format!("reading {INIT_SCRIPT_PATH}"))?;
    Ok(init_template.replace("@SCHEMA@", &schema.to_string()))
}

/// Extract `pub const PROJECT_CONFIG_VERSION: u32 = <N>;` from `model.rs`.
fn parse_project_config_version(path: &Path) -> Result<u32> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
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
    bail!("PROJECT_CONFIG_VERSION not found in {}", path.display())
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
fn extract_reusable_store(raw_home: &Path, dest: &Path) -> Result<()> {
    let mut caches = Vec::new();
    let caches_src = raw_home.join("caches");
    if caches_src.is_dir() {
        for entry in fs::read_dir(&caches_src)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            for &subdir in REUSABLE_VERSIONED_CACHES {
                let src = entry.path().join(subdir);
                if src.is_dir() {
                    let dst = dest.join("caches").join(entry.file_name()).join(subdir);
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

    fs::create_dir_all(dest)?;
    fs::write(dest.join(STORE_MARKER), b"vlie-gradle-test-store\n")?;
    let native_src = raw_home.join("native");
    if native_src.is_dir() {
        copy_tree(&native_src, &dest.join("native"), false)?;
    }
    for (_, src, dst) in caches {
        copy_tree(&src, &dst, true)?;
    }
    Ok(())
}

fn should_skip_cache_file(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    name.ends_with(".lock") || name == "gc.properties"
}

fn copy_tree(src: &Path, dst: &Path, strip_cache_metadata: bool) -> Result<()> {
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((src_dir, dst_dir)) = stack.pop() {
        fs::create_dir_all(&dst_dir)?;
        for entry in fs::read_dir(&src_dir)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let name = entry.file_name();
            if file_type.is_dir() {
                stack.push((entry.path(), dst_dir.join(name)));
            } else if !file_type.is_file() {
                bail!(
                    "{} is neither a file nor a directory, and the store would lack it",
                    entry.path().display()
                );
            } else if !strip_cache_metadata || !should_skip_cache_file(&name) {
                fs::copy(entry.path(), dst_dir.join(name))?;
            }
        }
    }
    Ok(())
}

fn make_tree_readonly(root: &Path) -> Result<()> {
    let mut dirs = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        dirs.push(dir.clone());
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
            } else {
                set_readonly(&path, true)?;
            }
        }
    }
    // Mark directories read-only bottom-up after their children are updated.
    for dir in dirs.into_iter().rev() {
        set_readonly(&dir, true)?;
    }
    Ok(())
}

fn make_tree_writable(root: &Path) -> Result<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        set_readonly(&dir, false)?;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
            } else {
                set_readonly(&path, false)?;
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_readonly(path: &Path, readonly: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    let mode = permissions.mode();
    let new_mode = if readonly {
        mode & !0o222
    } else {
        mode | 0o200
    };
    permissions.set_mode(new_mode);
    fs::set_permissions(path, permissions)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_readonly(path: &Path, readonly: bool) -> Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(readonly);
    fs::set_permissions(path, permissions)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_project_config_version_from_workspace() {
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let version =
            parse_project_config_version(&root.join(PROJECT_MODEL_PATH)).expect("version");
        assert!(version >= 1);
        let script = read_init_script(&root).expect("bundled Gradle init script");
        assert!(script.contains(&format!("version: {version}, build_system: 'gradle'")));
        assert!(!script.contains("@SCHEMA@"));
    }

    #[test]
    fn extracts_only_reusable_caches_and_marks_store_read_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let raw = dir.path().join("raw");
        let out = dir.path().join("store");

        let write = |rel: &str, bytes: &[u8]| {
            let path = raw.join(rel);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, bytes).expect("write");
        };

        // Reusable entries that should be kept (including native `.lock`
        // readiness flags that Gradle's NativeLibraryLocator checks).
        write("native/0.2.8/libgradle.so", b"so");
        write("native/0.2.8/libgradle.so.lock", b"true");
        write("caches/9.9.3/groovy-dsl/abc/init.class", b"class");
        write("caches/9.9.3/generated-gradle-jars/api.jar", b"jar");

        // Cache lock files, gc metadata, and ephemeral/path-dependent caches to drop.
        write("caches/9.9.3/groovy-dsl/groovy-dsl.lock", b"lock");
        write("caches/9.9.3/groovy-dsl/gc.properties", b"gc");
        write("caches/9.9.3/fileHashes/fileHashes.bin", b"hashes");
        write("caches/jars-9/abc/init", b"instrumented");
        write("caches/journal-1/file-access.bin", b"journal");
        write("caches/modules-2/files-2.1/dep.jar", b"dep");
        write("daemon/9.9.3/registry.bin", b"daemon");

        extract_reusable_store(&raw, &out).expect("extract");
        make_tree_readonly(&out).expect("readonly");

        assert!(out.join(STORE_MARKER).is_file());
        assert!(out.join("native/0.2.8/libgradle.so").is_file());
        assert_eq!(
            fs::read(out.join("native/0.2.8/libgradle.so.lock")).expect("native lock"),
            b"true"
        );
        assert!(out.join("caches/9.9.3/groovy-dsl/abc/init.class").is_file());
        assert!(
            out.join("caches/9.9.3/generated-gradle-jars/api.jar")
                .is_file()
        );

        assert!(!out.join("caches/9.9.3/groovy-dsl/groovy-dsl.lock").exists());
        assert!(!out.join("caches/9.9.3/groovy-dsl/gc.properties").exists());
        assert!(!out.join("caches/9.9.3/fileHashes").exists());
        assert!(!out.join("caches/jars-9").exists());
        assert!(!out.join("caches/journal-1").exists());
        assert!(!out.join("caches/modules-2").exists());
        assert!(!out.join("daemon").exists());

        assert!(
            fs::metadata(out.join("caches/9.9.3/groovy-dsl/abc/init.class"))
                .expect("meta")
                .permissions()
                .readonly()
        );
        assert!(fs::metadata(&out).expect("meta").permissions().readonly());

        // Restore write permissions so tempfile cleanup succeeds cleanly.
        make_tree_writable(&out).expect("writable");
    }

    #[test]
    fn a_gradle_run_that_compiled_no_init_script_gives_no_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let raw = dir.path().join("raw");
        let out = dir.path().join("store");
        fs::create_dir_all(raw.join("native/0.2.8")).expect("mkdir");
        fs::create_dir_all(raw.join("caches/9.9.3/fileHashes")).expect("mkdir");
        let error = extract_reusable_store(&raw, &out).expect_err("nothing to reuse");
        assert!(error.to_string().contains("groovy-dsl"), "{error}");
        assert!(!out.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_store_entry_the_copy_would_leave_out_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let native = dir.path().join("raw/native/0.2.8");
        fs::create_dir_all(&native).expect("mkdir");
        fs::write(native.join("libgradle.so"), b"so").expect("write");
        std::os::unix::fs::symlink("libgradle.so", native.join("link.so")).expect("link");
        let error = copy_tree(&dir.path().join("raw"), &dir.path().join("out"), false)
            .expect_err("a store without the entry must not pass as complete");
        assert!(error.to_string().contains("link.so"), "{error}");
    }

    #[test]
    fn refuses_to_overwrite_unrelated_non_empty_directory_and_replaces_marked_store() {
        let dir = tempfile::tempdir().expect("tempdir");

        // An unrelated non-empty directory is refused and left untouched.
        let unrelated = dir.path().join("unrelated");
        fs::create_dir_all(&unrelated).expect("mkdir");
        fs::write(unrelated.join("keep.txt"), b"important").expect("write");
        let err = prepare_output_dir(&unrelated).expect_err("must refuse");
        assert!(err.to_string().contains(STORE_MARKER), "{err}");
        assert_eq!(
            fs::read(unrelated.join("keep.txt")).expect("kept"),
            b"important"
        );

        // A regular file path is also refused.
        let file = dir.path().join("a-file");
        fs::write(&file, b"data").expect("write");
        assert!(prepare_output_dir(&file).is_err());

        // An empty directory is accepted.
        let empty = dir.path().join("empty");
        fs::create_dir_all(&empty).expect("mkdir");
        prepare_output_dir(&empty).expect("empty dir accepted");

        // A previously prepared read-only store carrying the marker is replaced.
        let store = dir.path().join("store");
        fs::create_dir_all(&store).expect("mkdir");
        fs::write(store.join(STORE_MARKER), b"vlie-gradle-test-store\n").expect("marker");
        fs::write(store.join("stale.txt"), b"old").expect("stale");
        make_tree_readonly(&store).expect("readonly");
        prepare_output_dir(&store).expect("marked store replaced");
        assert!(!store.exists());
    }
}
