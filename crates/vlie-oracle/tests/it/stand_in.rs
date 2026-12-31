// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A JDK and a `vlie` made of shell scripts, so a test says what each tool
//! prints and how it exits, and reads what the oracle makes of it.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The `vlie-oracle` binary under test. A nextest archive names it at run
/// time, because it runs on another machine than the one that built it.
pub fn oracle_bin() -> PathBuf {
    std::env::var_os("NEXTEST_BIN_EXE_vlie-oracle")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_vlie-oracle"))
        .map_or_else(|| env!("CARGO_BIN_EXE_vlie-oracle").into(), PathBuf::from)
}

pub fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the crate sits two levels under the workspace root")
}

/// The javac version the workspace pins.
pub fn javac_version() -> String {
    let reference = fs::read_to_string(workspace_root().join("tests/oracle/reference.toml"))
        .expect("read the javac pin");
    reference
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
        .expect("the pin names a version")
        .trim_matches('"')
        .to_string()
}

/// The stand-in tools of one comparison, under `dir`. `java` and `vlie` are
/// the script bodies that stand for a javac run and a `vlie check` run;
/// everything the oracle asks of a JDK around those runs succeeds.
pub struct StandIn<'a> {
    pub dir: &'a Path,
    pub java: &'a str,
    pub vlie: &'a str,
}

impl StandIn<'_> {
    /// Runs the oracle with `args` and these tools, writing to `out`.
    pub fn run(&self, args: &[&OsStr], out: &Path) -> Output {
        let version = javac_version();
        let tool = |path: &str, body: &str| {
            let path = self.dir.join(path);
            fs::create_dir_all(path.parent().expect("a script has a directory"))
                .expect("create the script's directory");
            vlie_test_support::write_executable(&path, format!("#!/bin/sh\n{body}\n"))
                .expect("write the script");
            path
        };
        let jdk = format!(
            "case \"$*\" in\n\
             -version) echo 'javac {version}'; exit 0;;\n\
             *FullPathJavac.java*) exit 0;;\n\
             *--vlie-types-only*) echo VLIE_TYPES_COMPLETE; exit 0;;\n\
             esac\n{}",
            self.java
        );
        tool("jdk/bin/javac", &jdk);
        tool("jdk/bin/java", &jdk);
        let vlie = tool(
            "vlie",
            &format!(
                "if [ -n \"$VLIE_ORACLE_TYPE_RECORDS\" ]; then \
                 printf '[]\\n' > \"$VLIE_ORACLE_TYPE_RECORDS\"; fi\n{}",
                self.vlie
            ),
        );
        Command::new(oracle_bin())
            .arg("oracle")
            .arg("--java")
            .arg(self.dir.join("jdk"))
            .arg("--vlie")
            .arg(vlie)
            .arg("--out")
            .arg(out)
            .args(args)
            .output()
            .expect("run the oracle")
    }
}
