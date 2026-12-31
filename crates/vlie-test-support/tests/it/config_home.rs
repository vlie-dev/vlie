// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The configuration root a test process runs with.

use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_test_support::TEST_CONFIG_HOME_ENV;

const ROOT: &str = "XDG_CONFIG_HOME";
const MISE: &str = "MISE_GLOBAL_CONFIG_FILE";
const PROBE: &str = "VLIE_TEST_CONFIG_PROBE";

/// Run by the other tests in a process of its own, to print what it has.
#[test]
fn print_the_configuration_root() {
    if std::env::var_os(PROBE).is_some() {
        let root = PathBuf::from(std::env::var_os(ROOT).expect("a root"));
        let entries = root.read_dir().map(Iterator::count).ok();
        println!("\nroot={}", root.display());
        println!("entries={entries:?}");
        println!("mise={:?}", std::env::var_os(MISE));
    }
}

/// This executable again, running only the test that prints its root.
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

fn lines(command: &mut Command) -> Vec<String> {
    let output = command.output().expect("the probe runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn value<'a>(lines: &'a [String], name: &str) -> &'a str {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("no {name} in {lines:?}"))
}

#[test]
fn a_test_process_leaves_the_configuration_root_of_its_caller() {
    let own = PathBuf::from(std::env::var_os(ROOT).expect("a root"));
    assert!(own.is_absolute() && own.is_dir(), "{own:?}");

    let caller = tempfile::tempdir().expect("a directory");
    let config = caller.path().join("mise").join("config.toml");
    std::fs::create_dir(caller.path().join("mise")).expect("a directory");
    std::fs::write(&config, "").expect("a file");
    let run = || {
        lines(
            probe()
                .env_remove(TEST_CONFIG_HOME_ENV)
                .env_remove(MISE)
                .env(ROOT, caller.path()),
        )
    };
    let (first, second) = (run(), run());
    let roots = [value(&first, "root"), value(&second, "root")].map(Path::new);
    for root in roots {
        assert!(root.is_absolute(), "{root:?}");
        assert_ne!(root, own);
        assert_ne!(root, caller.path());
        assert!(!root.exists(), "{root:?} outlives its process");
    }
    assert_ne!(roots[0], roots[1]);
    assert_eq!(value(&first, "entries"), "Some(0)");
    assert_eq!(
        value(&first, "mise"),
        format!("{:?}", Some(config.as_os_str()))
    );
}

#[test]
fn a_test_run_again_by_a_test_keeps_the_root_it_is_given() {
    let given = tempfile::tempdir().expect("a directory");
    let lines = lines(probe().env(ROOT, given.path()));
    assert_eq!(Path::new(value(&lines, "root")), given.path(), "{lines:?}");
    assert!(given.path().is_dir());
}
