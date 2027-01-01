// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Embeds the canonical skill files for offline agent setup.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    if let Err(error) = embed_skills() {
        println!("cargo:warning=failed to embed skills: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Embeds canonical Agent Skill files from `skills/vlie-*/` (`SKILL.md` and
/// `references/*.md`) into `OUT_DIR/embedded_skills.rs` for the agent setup crate so `vlie agent setup` can install them offline.
fn embed_skills() -> io::Result<()> {
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let root = manifest_dir.join("../../../skills");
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

