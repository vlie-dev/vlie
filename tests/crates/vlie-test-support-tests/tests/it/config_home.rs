// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for pre-main `XDG_CONFIG_HOME` isolation,
//! `TEST_CONFIG_HOME_ENV` inheritance, `MISE_GLOBAL_CONFIG_FILE` preservation,
//! and process-exit cleanup (`config_home.rs`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_test_support::TEST_CONFIG_HOME_ENV;

const ROOT: &str = "XDG_CONFIG_HOME";
const MISE: &str = "MISE_GLOBAL_CONFIG_FILE";
const PROBE: &str = "VLIE_TEST_CONFIG_PROBE";

/// Run by the other tests in a process of its own to print its isolated root
/// and inherited mise configuration.
#[test]
fn print_the_configuration_root() {
    if std::env::var_os(PROBE).is_some() {
        let root = PathBuf::from(std::env::var_os(ROOT).expect("a root"));
        let entries = root.read_dir().map(Iterator::count).ok();
        let marker = std::env::var_os(TEST_CONFIG_HOME_ENV);
        println!("\nroot={}", root.display());
        println!("marker={marker:?}");
        println!("entries={entries:?}");
        println!("mise={:?}", std::env::var_os(MISE));
    }
}

fn probe() -> Command {
    let mut command = Command::new(std::env::current_exe().expect("this test"));
    command
        .args([
            "--exact",
            "config_home::print_the_configuration_root",
            "--nocapture",
        ])
        .env(PROBE, "1");
    command
}

fn run_probe(command: &mut Command) -> Vec<String> {
    let output = command.output().expect("the probe runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn field<'a>(lines: &'a [String], name: &str) -> &'a str {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("no {name} in {lines:?}"))
}

#[test]
fn test_config_home_env_constant_matches_runtime_environment() {
    assert_eq!(TEST_CONFIG_HOME_ENV, "VLIE_TEST_CONFIG_HOME");
    let own = PathBuf::from(std::env::var_os(ROOT).expect("XDG_CONFIG_HOME set by constructor"));
    let marker = PathBuf::from(
        std::env::var_os(TEST_CONFIG_HOME_ENV).expect("VLIE_TEST_CONFIG_HOME set by constructor"),
    );
    assert!(own.is_absolute() && own.is_dir(), "{own:?}");
    assert_eq!(own, marker);
}

#[test]
fn a_test_process_leaves_the_configuration_root_of_its_caller_and_cleans_up_on_exit() {
    let own = PathBuf::from(std::env::var_os(ROOT).expect("a root"));
    let caller = tempfile::tempdir().expect("a directory");
    let config = caller.path().join("mise/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).expect("a directory");
    std::fs::write(&config, "").expect("a file");

    let run = || {
        run_probe(
            probe()
                .env_remove(TEST_CONFIG_HOME_ENV)
                .env_remove(MISE)
                .env(ROOT, caller.path()),
        )
    };
    let (first, second) = (run(), run());
    let roots = [field(&first, "root"), field(&second, "root")].map(Path::new);
    for root in roots {
        assert!(root.is_absolute(), "{root:?}");
        assert_ne!(root, own);
        assert_ne!(root, caller.path());
        assert!(!root.exists(), "{root:?} outlives its process");
    }
    assert_ne!(roots[0], roots[1]);
    assert_eq!(field(&first, "entries"), "Some(0)");
    assert_eq!(
        field(&first, "mise"),
        format!("{:?}", Some(config.as_os_str()))
    );
}

#[test]
fn a_test_run_again_by_a_test_keeps_the_root_it_is_given() {
    let given = tempfile::tempdir().expect("a directory");
    let lines = run_probe(probe().env(ROOT, given.path()));
    assert_eq!(Path::new(field(&lines, "root")), given.path(), "{lines:?}");
    assert!(given.path().is_dir());
}

#[test]
fn mise_global_config_preservation_handles_all_caller_env_combinations() {
    let dir = tempfile::tempdir().expect("a directory");
    let make_config = |sub: &str| {
        let base = dir.path().join(sub);
        let file = base.join("mise/config.toml");
        std::fs::create_dir_all(base.join("mise")).expect("mise dir");
        std::fs::write(&file, "").expect("config.toml");
        (base, file)
    };
    let (xdg, xdg_file) = make_config("xdg");
    let (_, home_file) = make_config("home/.config");
    let home = dir.path().join("home");
    let bare = dir.path().join("bare");
    std::fs::create_dir_all(&bare).expect("bare dir");
    let empty = OsStr::new("");

    type ConfigCase<'a> = (
        &'a str,
        Option<&'a OsStr>,
        Option<&'a OsStr>,
        Option<&'a Path>,
        Option<&'a OsStr>,
    );
    let cases: [ConfigCase<'_>; 7] = [
        (
            "xdg config exists",
            None,
            Some(xdg.as_os_str()),
            Some(&home),
            Some(xdg_file.as_os_str()),
        ),
        (
            "empty named falls back to HOME/.config",
            Some(empty),
            None,
            Some(&home),
            Some(home_file.as_os_str()),
        ),
        (
            "empty XDG_CONFIG_HOME falls back to HOME/.config",
            None,
            Some(empty),
            Some(&home),
            Some(home_file.as_os_str()),
        ),
        (
            "XDG_CONFIG_HOME without mise/config.toml leaves MISE unset",
            None,
            Some(bare.as_os_str()),
            Some(&home),
            None,
        ),
        (
            "HOME without .config/mise/config.toml leaves MISE unset",
            None,
            None,
            Some(&bare),
            None,
        ),
        // Note: `mise_config(None, None, None)` is unreachable via subprocess on
        // Unix because `std::env::home_dir()` falls back to `getpwuid_r` when
        // `HOME` is unset or empty; `mise_config` stays private. Instead, test
        // an empty `MISE_GLOBAL_CONFIG_FILE=""`, which `set(named)` treats as unset.
        (
            "empty MISE_GLOBAL_CONFIG_FILE is treated as unset and falls back to XDG_CONFIG_HOME",
            Some(empty),
            Some(xdg.as_os_str()),
            Some(&home),
            Some(xdg_file.as_os_str()),
        ),
        (
            "explicit MISE_GLOBAL_CONFIG_FILE is preserved unchanged",
            Some(OsStr::new("mine")),
            Some(xdg.as_os_str()),
            Some(&home),
            Some(OsStr::new("mine")),
        ),
    ];

    for (label, named, config_home, home_dir, expected) in cases {
        let mut cmd = probe();
        cmd.env_remove(TEST_CONFIG_HOME_ENV);
        match named {
            Some(v) => {
                cmd.env(MISE, v);
            }
            None => {
                cmd.env_remove(MISE);
            }
        }
        match config_home {
            Some(v) => {
                cmd.env(ROOT, v);
            }
            None => {
                cmd.env_remove(ROOT);
            }
        }
        match home_dir {
            Some(v) => {
                cmd.env("HOME", v);
            }
            None => {
                cmd.env_remove("HOME");
            }
        }
        let lines = run_probe(&mut cmd);
        assert_eq!(
            field(&lines, "mise"),
            format!("{expected:?}"),
            "case: {label}"
        );
    }
}
