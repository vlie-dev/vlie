// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A configuration root of its own for every test process.
//!
//! Vlie, git and other tools read user settings below `XDG_CONFIG_HOME`, so a
//! test that inherits the developer's root can pass or fail by what is in it.
//! The C runtime calls [`isolate`] before `main` in each executable that links
//! this crate, while the process has one thread, and it points the variable at
//! a new empty directory. A process that a test starts inherits the directory.
//! It needs no wrapper around the executable, so it holds for Cargo, nextest,
//! a nextest archive, a doctest and a test binary started by hand, and it
//! costs a few system calls.
//!
//! A test target links the crate with `use vlie_test_support as _;` in its
//! root file, `#[cfg(test)]` before it in `src/`.

use std::env;
use std::ffi::{OsStr, c_int};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Names the configuration root of the test process that made one. A test
/// that runs its own executable again gives the new process the environment it
/// needs, so a process that has the variable keeps its environment.
pub const TEST_CONFIG_HOME_ENV: &str = "VLIE_TEST_CONFIG_HOME";
/// Names the cache root of the test process that made one.
pub const TEST_CACHE_HOME_ENV: &str = "VLIE_TEST_CACHE_HOME";

const CONFIG_HOME_ENV: &str = "XDG_CONFIG_HOME";
const CACHE_HOME_ENV: &str = "XDG_CACHE_HOME";
const MISE_CONFIG_ENV: &str = "MISE_GLOBAL_CONFIG_FILE";

/// The directories this process made and removes when it ends.
static CONFIG_HOME: OnceLock<PathBuf> = OnceLock::new();
static CACHE_HOME: OnceLock<PathBuf> = OnceLock::new();

// SAFETY: these are the sections of function pointers that the C runtime calls
// once each before `main`: ELF passes arguments that `isolate` ignores, and
// Mach-O and the Windows runtime use the same C calling convention.
#[used]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs")
)]
#[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
#[cfg_attr(
    not(any(target_vendor = "apple", windows)),
    unsafe(link_section = ".init_array")
)]
static BEFORE_MAIN: extern "C" fn() = isolate;

// SAFETY: this is the C standard library's declaration of `atexit`. It only
// stores the function, so a call has no precondition.
unsafe extern "C" {
    safe fn atexit(callback: extern "C" fn()) -> c_int;
}

/// Give this process a configuration root of its own. A panic ends the
/// process here, because no caller could catch it, and a test never runs with
/// the developer's settings.
extern "C" fn isolate() {
    let mut register_atexit = false;
    if env::var_os(TEST_CONFIG_HOME_ENV).is_none() {
        let home = match create("vlie-test-config") {
            Ok(home) => home,
            Err(error) => panic!("no configuration directory for this test process: {error}"),
        };
        let mise_config = mise_config(
            env::var_os(MISE_CONFIG_ENV).as_deref(),
            env::var_os(CONFIG_HOME_ENV).as_deref(),
            env::home_dir().as_deref(),
        );
        // SAFETY: `main` hasn't started, so the process has one thread and nothing
        // reads the environment meanwhile.
        unsafe {
            if let Some(config) = mise_config {
                env::set_var(MISE_CONFIG_ENV, config);
            }
            env::set_var(CONFIG_HOME_ENV, &home);
            env::set_var(TEST_CONFIG_HOME_ENV, &home);
        }
        if CONFIG_HOME.set(home).is_ok() {
            register_atexit = true;
        }
    }
    if env::var_os(TEST_CACHE_HOME_ENV).is_none() {
        let cache = match create("vlie-test-cache") {
            Ok(cache) => cache,
            Err(error) => panic!("no cache directory for this test process: {error}"),
        };
        // SAFETY: `main` hasn't started, so the process has one thread and nothing
        // reads the environment meanwhile.
        unsafe {
            env::set_var(CACHE_HOME_ENV, &cache);
            env::set_var(TEST_CACHE_HOME_ENV, &cache);
        }
        if CACHE_HOME.set(cache).is_ok() {
            register_atexit = true;
        }
    }
    if register_atexit {
        atexit(remove);
    }
}

/// Remove the directories of this process. Windows ends a process that calls
/// `std::process::exit` without this, as the test harness does after a
/// failure, and the directories stay in the temporary directory.
extern "C" fn remove() {
    if let Some(home) = CONFIG_HOME.get() {
        // Nothing can act on a failure while the process ends.
        fs::remove_dir_all(home).ok();
    }
    if let Some(cache) = CACHE_HOME.get() {
        fs::remove_dir_all(cache).ok();
    }
}

/// A new directory that only this user can open. An ended process with the
/// same id may have left one, so the first free number names it.
fn create(prefix: &str) -> io::Result<PathBuf> {
    // A test compares paths below the root with resolved ones. Windows has no
    // links in the path of its temporary directory, and resolving it there
    // gives a verbatim path that other tools don't read.
    let parent = if cfg!(windows) {
        std::path::absolute(env::temp_dir())?
    } else {
        env::temp_dir().canonicalize()?
    };
    let mut number = 0_u32;
    loop {
        let home = parent.join(format!("{prefix}-{}-{number}", std::process::id()));
        match create_private(&home) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            created => return created.map(|()| home),
        }
    }
}

#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;

    fs::DirBuilder::new().mode(0o700).create(path)
}

/// Elsewhere the temporary directory itself belongs to the user.
#[cfg(not(unix))]
fn create_private(path: &Path) -> io::Result<()> {
    fs::create_dir(path)
}

/// The global configuration mise must keep reading once `XDG_CONFIG_HOME`
/// changes, so a test that starts Cargo or another tool mise manages gets the
/// same version. `None` when the caller names the file itself or has none.
fn mise_config(
    named: Option<&OsStr>,
    config_home: Option<&OsStr>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    fn set(value: Option<&OsStr>) -> Option<&OsStr> {
        value.filter(|value| !value.is_empty())
    }
    if set(named).is_some() {
        return None;
    }
    let base = set(config_home)
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".config")))?;
    let config = base.join("mise").join("config.toml");
    config.is_file().then_some(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mise_keeps_the_configuration_the_caller_had() {
        let dir = tempfile::tempdir().expect("a directory");
        let config = |base: &str| {
            let base = dir.path().join(base);
            let file = base.join("mise/config.toml");
            fs::create_dir_all(base.join("mise")).expect("a directory");
            fs::write(&file, "").expect("a file");
            (base, file)
        };
        let (xdg, xdg_file) = config("xdg");
        let (_, home_file) = config("home/.config");
        let home = dir.path().join("home");
        let bare = dir.path().join("bare");
        let empty = OsStr::new("");
        for (named, config_home, home, expected) in [
            (None, Some(xdg.as_os_str()), Some(&home), Some(&xdg_file)),
            (Some(empty), None, Some(&home), Some(&home_file)),
            (None, Some(empty), Some(&home), Some(&home_file)),
            (None, Some(bare.as_os_str()), Some(&home), None),
            (None, None, Some(&bare), None),
            (None, None, None, None),
            (Some(OsStr::new("mine")), Some(xdg.as_os_str()), None, None),
        ] {
            assert_eq!(
                mise_config(named, config_home, home.map(PathBuf::as_path)).as_ref(),
                expected,
                "named: {named:?}, config home: {config_home:?}, home: {home:?}"
            );
        }
    }
}
