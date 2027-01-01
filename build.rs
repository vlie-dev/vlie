// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sets `VLIE_BUILD_ID` in the root `vlie` package. Both executables get their
//! build identity from the `vlie` library (`REQ-0768`). The format is
//! `<version>+<commit>.<profile>.store<format>`.
//!
//! The commit comes from `VLIE_BUILD_COMMIT` when set, else from the Git
//! checkout. With neither, the build fails: two different source snapshots
//! must never share an identity.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

#[path = "crates/base/vlie-store/src/format_version.rs"]
mod format_version;

/// Names the revision of a source tree that isn't a Git checkout.
const COMMIT_VAR: &str = "VLIE_BUILD_COMMIT";

fn main() -> ExitCode {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={COMMIT_VAR}");
    println!("cargo:rerun-if-env-changed=VLIE_TEST_UPGRADE_BUILD");
    println!("cargo:rustc-check-cfg=cfg(vlie_test_upgrade_build)");
    if option_env!("VLIE_TEST_UPGRADE_BUILD").is_some() {
        println!("cargo:rustc-cfg=vlie_test_upgrade_build");
    }
    let stated = std::env::var(COMMIT_VAR)
        .ok()
        .map(|commit| commit.trim().to_owned())
        .filter(|commit| !commit.is_empty());
    let Some(commit) = stated.or_else(checked_out_commit) else {
        println!(
            "cargo:warning=no source revision: build in a Git checkout, \
             or set {COMMIT_VAR} to the revision of this source tree"
        );
        return ExitCode::FAILURE;
    };
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let profile = profile().unwrap_or_else(|| "unknown".to_owned());
    let format = format_version::STORE_FORMAT_VERSION;
    println!("cargo:rustc-env={COMMIT_VAR}={commit}");
    println!("cargo:rustc-env=VLIE_BUILD_ID={version}+{commit}.{profile}.store{format}");
    if let Err(error) = embed_skills() {
        println!("cargo:warning=failed to embed skills: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Embeds canonical Agent Skill files from `skills/vlie-*/` (`SKILL.md` and
/// `references/*.md`) into `OUT_DIR/embedded_skills.rs` for the root `vlie`
/// package so `vlie agent setup` can install them offline.
fn embed_skills() -> io::Result<()> {
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let root = manifest_dir.join("skills");
    println!("cargo:rerun-if-changed={}", root.display());

    let mut files = Vec::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("vlie-") || !entry.file_type()?.is_dir() {
            continue;
        }
        let skill_dir = entry.path();
        println!("cargo:rerun-if-changed={}", skill_dir.display());
        files.push(format!("{name}/SKILL.md"));

        let references = skill_dir.join("references");
        if references.is_dir() {
            println!("cargo:rerun-if-changed={}", references.display());
            for reference in fs::read_dir(&references)? {
                let reference = reference?;
                if reference.file_type()?.is_file()
                    && reference.path().extension().is_some_and(|ext| ext == "md")
                {
                    files.push(format!(
                        "{name}/references/{}",
                        reference.file_name().to_string_lossy()
                    ));
                }
            }
        }
    }
    files.sort();

    let mut generated = String::from("&[\n");
    for file in &files {
        let path = root.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        let text = fs::read_to_string(&path)?.replace("\r\n", "\n");
        writeln!(generated, "    ({file:?}, {text:?}),")
            .expect("invariant: writing to String succeeds");
    }
    generated.push_str("]\n");

    let out = std::env::var_os("OUT_DIR").expect("invariant: Cargo provides OUT_DIR");
    fs::write(Path::new(&out).join("embedded_skills.rs"), generated)
}

/// The commit of `HEAD`, after telling Cargo which files move when it does.
fn checked_out_commit() -> Option<String> {
    checked_out_commit_via_git().or_else(checked_out_commit_from_git_dir)
}

fn checked_out_commit_via_git() -> Option<String> {
    let commit = git(&["rev-parse", "HEAD"])?;
    // `HEAD` changes on a checkout. On a branch it only names a ref, and a
    // commit moves the ref: a loose file, or a line of `packed-refs`. A ref
    // that is packed has no file yet, so its directory is watched for the one
    // the next commit writes. A `reftable` repository keeps both elsewhere.
    watch_git_path("HEAD");
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git_path(&branch) {
            watch_existing_ancestor(&path);
        }
        watch_git_path("packed-refs");
    }
    watch_git_path("reftable");
    Some(commit)
}

/// Reads `HEAD` directly from `.git` (or a linked worktree's `gitdir`) when
/// invoking `git` fails, e.g. under shared-repository contention or missing
/// `safe.directory` configuration.
fn checked_out_commit_from_git_dir() -> Option<String> {
    let start = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())?;
    let git_dir = find_git_dir(&start)?;
    let common_dir = resolve_common_dir(&git_dir);
    let head_path = git_dir.join("HEAD");
    let head = std::fs::read_to_string(&head_path).ok()?;
    let head = head.trim();

    let commit = if let Some(ref_name) = head.strip_prefix("ref:") {
        let ref_name = ref_name.trim();
        let commit = resolve_ref(&git_dir, &common_dir, ref_name)?;
        watch_existing_ancestor(&common_dir.join(ref_name));
        watch_if_exists(&common_dir.join("packed-refs"));
        commit
    } else if is_commit_oid(head) {
        head.to_owned()
    } else {
        return None;
    };

    watch_if_exists(&head_path);
    watch_if_exists(&common_dir.join("reftable"));
    Some(commit)
}

fn find_git_dir(start: &Path) -> Option<PathBuf> {
    if let Some(git_dir) = std::env::var_os("GIT_DIR").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(git_dir);
        return Some(if path.is_absolute() {
            path
        } else {
            start.join(path)
        });
    }
    let ceilings: Vec<PathBuf> = std::env::var_os("GIT_CEILING_DIRECTORIES")
        .map(|raw| std::env::split_paths(&raw).collect())
        .unwrap_or_default();
    for dir in start.ancestors() {
        if ceilings.iter().any(|ceiling| ceiling == dir) {
            break;
        }
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            return Some(dot_git);
        }
        if dot_git.is_file() {
            let content = std::fs::read_to_string(&dot_git).ok()?;
            let target = content.trim().strip_prefix("gitdir:")?.trim();
            if target.is_empty() {
                return None;
            }
            let path = PathBuf::from(target);
            return Some(if path.is_absolute() {
                path
            } else {
                dir.join(path)
            });
        }
    }
    None
}

fn resolve_common_dir(git_dir: &Path) -> PathBuf {
    let commondir_file = git_dir.join("commondir");
    let Ok(content) = std::fs::read_to_string(&commondir_file) else {
        return git_dir.to_path_buf();
    };
    let target = content.trim();
    if target.is_empty() {
        return git_dir.to_path_buf();
    }
    let path = PathBuf::from(target);
    if path.is_absolute() {
        path
    } else {
        git_dir.join(path)
    }
}

fn resolve_ref(git_dir: &Path, common_dir: &Path, ref_name: &str) -> Option<String> {
    for base in [git_dir, common_dir] {
        if let Ok(content) = std::fs::read_to_string(base.join(ref_name)) {
            let trimmed = content.trim();
            if is_commit_oid(trimmed) {
                return Some(trimmed.to_owned());
            }
        }
    }
    let packed = std::fs::read_to_string(common_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(oid) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        if name == ref_name && is_commit_oid(oid) {
            return Some(oid.to_owned());
        }
    }
    None
}

fn is_commit_oid(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn watch_if_exists(path: &Path) {
    if path.exists() {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

fn watch_existing_ancestor(path: &Path) {
    if let Some(existing) = path.ancestors().find(|ancestor| ancestor.exists()) {
        println!("cargo:rerun-if-changed={}", existing.display());
    }
}

fn git_path(name: &str) -> Option<PathBuf> {
    git(&["rev-parse", "--git-path", name]).map(PathBuf::from)
}

/// Reruns the script when the repository's `name` changes. A missing path
/// would rerun it on every build, so only a real one is named.
fn watch_git_path(name: &str) {
    if let Some(path) = git_path(name).filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

/// The first line `git` prints for `args` in the package's directory, or
/// `None` outside a repository.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let line = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !line.is_empty()).then_some(line)
}

/// The Cargo profile's directory, such as `debug` or `dist`. `PROFILE` only
/// tells `debug` from `release`, so the name comes from the directory above
/// `build/` in `OUT_DIR`.
fn profile() -> Option<String> {
    let out = PathBuf::from(std::env::var_os("OUT_DIR")?);
    let build = out
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))?;
    let profile = build.parent().and_then(Path::file_name)?;
    Some(profile.to_string_lossy().into_owned())
}
