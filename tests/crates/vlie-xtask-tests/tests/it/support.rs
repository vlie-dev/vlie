// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared helpers for release integration tests.

#![cfg(unix)]

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use flate2::Compression;
use flate2::write::GzEncoder;
use regex::Regex;
use sha2::{Digest, Sha256};
use tar::{Builder, Header};
use vlie_test_support::write_executable;

pub(crate) fn repo_root() -> Result<PathBuf> {
    let manifest_dir = env::var_os("CARGO_MANIFEST_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
    Ok(manifest_dir.join("../../..").canonicalize()?)
}

pub(crate) fn tools_dir() -> Result<PathBuf> {
    Ok(repo_root()?.join("tools"))
}

pub(crate) fn workflow(name: &str) -> Result<String> {
    Ok(fs::read_to_string(
        repo_root()?.join(format!(".github/workflows/{name}.yml")),
    )?)
}

pub(crate) fn release_workflows() -> Result<String> {
    let mut parts = Vec::new();
    for name in [
        "release",
        "release-build",
        "release-package",
        "release-verify",
        "release-publish",
    ] {
        parts.push(workflow(name)?);
    }
    Ok(parts.join("\n"))
}

pub(crate) fn workflow_jobs(workflow: &str) -> Result<BTreeMap<String, &str>> {
    let job_re = Regex::new(r"(?m)^  ([a-z-]+):\n")?;
    let matches: Vec<_> = job_re.captures_iter(workflow).collect();
    let mut jobs = BTreeMap::new();
    for i in 0..matches.len() {
        let name = matches[i]
            .get(1)
            .context("job capture")?
            .as_str()
            .to_owned();
        let start = matches[i].get(0).context("full capture")?.end();
        let end = if i + 1 < matches.len() {
            matches[i + 1].get(0).context("next capture")?.start()
        } else {
            workflow.len()
        };
        jobs.insert(name, &workflow[start..end]);
    }
    Ok(jobs)
}

pub(crate) fn sha256_hex(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let digest = Sha256::digest(&bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    Ok(out)
}

pub(crate) fn write_tar_gz(path: &Path, entries: &[(&str, &[u8], u32)]) -> Result<()> {
    let file = File::create(path)?;
    let encoder = GzEncoder::new(file, Compression::default());
    let mut tar = Builder::new(encoder);
    for &(name, body, mode) in entries {
        let mut header = Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        tar.append_data(&mut header, name, body)?;
    }
    tar.into_inner()?.finish()?;
    Ok(())
}

/// Puts a `cargo` into `bin` that answers `cargo --locked xtask` with the
/// built `xtask`. A script's own `cargo` would compile it, and on a machine
/// that replays a test archive install a toolchain first.
pub(crate) fn write_cargo_xtask(bin: &Path) -> Result<()> {
    let xtask = crate::xtask();
    let xtask = xtask.to_str().context("the path of xtask is UTF-8")?;
    let quoted = xtask.replace('\'', r"'\''");
    let script = format!(
        r#"#!/bin/sh
test "$1 $2" = "--locked xtask" && shift 2 && exec '{quoted}' "$@"
"#
    );
    Ok(write_executable(bin.join("cargo"), script)?)
}

pub(crate) fn prepend_path(dir: &Path) -> Result<OsString> {
    let mut entries = vec![dir.to_path_buf()];
    if let Some(existing) = env::var_os("PATH") {
        entries.extend(env::split_paths(&existing));
    }
    Ok(env::join_paths(entries)?)
}
