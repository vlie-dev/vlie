// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a confined worker may do. The scope of a process is installed once and
//! for good, so these tests have a process without the standalone ones, and
//! share one scope.

use vlie_test_support as _;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tempfile::TempDir;
use vlie_runtime::filesystem::install;

mod changes;
#[cfg(target_os = "linux")]
#[path = "../shared/disk_errors.rs"]
mod disk_errors;
mod filesystem_handle_contract;
mod grants;
mod links;
mod publication_handle_contract;

/// The roots of the scope and a directory beside them.
struct Roots {
    workspace: PathBuf,
    library: PathBuf,
    /// Begins with the spelling of the workspace, and isn't in it.
    outside: PathBuf,
}

fn roots() -> &'static Roots {
    static ROOTS: OnceLock<Roots> = OnceLock::new();
    ROOTS.get_or_init(|| {
        let base = std::env::temp_dir().join("vlie-scope");
        let root = |name| {
            std::fs::create_dir_all(base.join(name)).unwrap();
            base.join(name).canonicalize().unwrap()
        };
        let roots = Roots {
            workspace: root("workspace"),
            library: root("library"),
            outside: root("workspace-outside"),
        };
        install(roots.workspace.clone(), vec![roots.library.clone()]).unwrap();
        roots
    })
}

/// A directory of one test in each root.
struct Area {
    workspace: TempDir,
    library: TempDir,
    outside: TempDir,
}

fn area() -> Area {
    let dir = |root| tempfile::tempdir_in(root).unwrap();
    let roots = roots();
    Area {
        workspace: dir(&roots.workspace),
        library: dir(&roots.library),
        outside: dir(&roots.outside),
    }
}

/// Makes `link` lead to the directory `target`.
fn link_directory(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        // `mklink` takes no verbatim path.
        let plain = |path: &Path| {
            let path = path.to_str().unwrap();
            path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
        };
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(plain(link))
            .arg(plain(target))
            .status()
            .unwrap();
        assert!(status.success());
    }
}

/// The names in `dir`, in order.
fn listed(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Repeats `round` until the race in it was won once.
fn until_won(mut round: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !round() {
        assert!(started.elapsed().as_secs() < 60, "the race is never won");
    }
}
