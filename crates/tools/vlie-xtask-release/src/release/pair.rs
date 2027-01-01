// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release verify-pair` and `check-static`: checks of a client
//! and an engine before they are packaged, and after they are unpacked.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::Value;

use super::{canonical_path, capture};

#[derive(Args)]
pub(crate) struct VerifyPairArgs {
    /// The `vlie` executable.
    client: PathBuf,
    /// The `vlied` executable.
    engine: PathBuf,
    /// The version that the client must report.
    version: String,
}

#[derive(Args)]
pub(crate) struct CheckStaticArgs {
    /// The executables of a musl target.
    #[arg(required = true)]
    binaries: Vec<PathBuf>,
}

pub(super) fn run(args: &VerifyPairArgs) -> Result<()> {
    verify(&args.client, &args.engine, &args.version)
}

/// Checks the version lines that the editors read, and that both executables
/// come from the same build (REQ-9962).
pub(super) fn verify(client: &Path, engine: &Path, version: &str) -> Result<()> {
    let client = canonical_path(client)?;
    let engine = canonical_path(engine)?;
    for argument in ["version", "--version"] {
        let actual = capture(Command::new(&client).arg(argument))
            .with_context(|| format!("vlie {argument} failed"))?;
        ensure!(
            actual == format!("vlie {version}"),
            "{} {argument} printed '{actual}', expected 'vlie {version}'",
            client.display()
        );
    }
    let json = capture(Command::new(&client).args(["version", "--json"]))
        .context("vlie version --json failed")?;
    let client_id =
        build_id(&json).with_context(|| format!("{} reported no build ID", client.display()))?;
    let engine_id =
        capture(Command::new(&engine).arg("--build-id")).context("vlied --build-id failed")?;
    ensure!(
        client_id == engine_id,
        "{} reported build '{engine_id}', expected '{client_id}'",
        engine.display()
    );
    let _ = writeln!(
        std::io::stdout(),
        "vlie and vlied {version} are of build {client_id}"
    );
    Ok(())
}

fn build_id(json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(json).ok()?;
    let id = value["build_id"].as_str()?;
    (!id.is_empty()).then(|| id.to_owned())
}

/// Fails for an executable that needs a program interpreter or a shared
/// library, which a system without glibc doesn't have.
pub(super) fn run_static(args: &CheckStaticArgs) -> Result<()> {
    for binary in &args.binaries {
        let headers = capture(Command::new("readelf").arg("-lW").arg(binary))?;
        let dynamic = capture(Command::new("readelf").arg("-dW").arg(binary))?;
        if let Some(entry) = dynamic_dependency(&headers, &dynamic) {
            bail!(
                "{} contains a dynamic dependency: {entry}",
                binary.display()
            );
        }
        let _ = writeln!(std::io::stdout(), "{} is static", binary.display());
    }
    Ok(())
}

fn dynamic_dependency<'a>(headers: &'a str, dynamic: &'a str) -> Option<&'a str> {
    let names = |line: &str, entry: &str| {
        line.split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|word| word == entry)
    };
    headers
        .lines()
        .find(|line| names(line, "INTERP"))
        .or_else(|| dynamic.lines().find(|line| names(line, "NEEDED")))
        .map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_id_is_a_string_that_is_not_empty() {
        assert_eq!(build_id(r#"{"build_id":"a"}"#).as_deref(), Some("a"));
        for json in [r#"{"build_id":""}"#, r#"{"build_id":1}"#, "{}", "vlie"] {
            assert_eq!(build_id(json), None, "{json}");
        }
    }

    #[test]
    fn an_interpreter_or_a_library_makes_a_binary_dynamic() {
        let library = " 0x0000000000000001 (NEEDED)  Shared library: [libc.so.6]";
        let interpreter = "  INTERP         0x000318 0x0000000000000318";
        assert_eq!(dynamic_dependency("  LOAD 0x0", "  (FLAGS_1) PIE"), None);
        assert_eq!(
            dynamic_dependency("  LOAD 0x0", library),
            Some(library.trim())
        );
        assert_eq!(
            dynamic_dependency(interpreter, ""),
            Some(interpreter.trim())
        );
        assert_eq!(dynamic_dependency("  LOAD", "  NEEDEDNESS"), None);
    }
}
