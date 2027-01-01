// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

fn main() -> std::io::Result<()> {
    let root = Path::new("../../../skills");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("vlie-") || !entry.file_type()?.is_dir() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", entry.path().display());
        files.push(format!("{name}/SKILL.md"));
        let references = entry.path().join("references");
        if references.is_dir() {
            println!("cargo:rerun-if-changed={}", references.display());
            for reference in fs::read_dir(references)? {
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
    for file in files {
        let full = root.join(&file);
        println!("cargo:rerun-if-changed={}", full.display());
        let text = fs::read_to_string(full)?.replace("\r\n", "\n");
        writeln!(generated, "({file:?}, {text:?}),")
            .expect("invariant: writing to String succeeds");
    }
    generated.push_str("]\n");
    let out = std::env::var_os("OUT_DIR").expect("invariant: Cargo provides OUT_DIR");
    fs::write(Path::new(&out).join("skills.rs"), generated)
}
