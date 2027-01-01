// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the readers of the files a repository configures Vlie with: its
//! `.vlie.toml`, its `.editorconfig` and its synced project model. The first
//! byte of an input picks the file. Each is read or refused, never with a
//! panic.

#![no_main]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use vlie_fuzz::on_analysis_stack;

fuzz_target!(|data: &[u8]| on_analysis_stack(data, read));

fn read(data: &[u8]) {
    let Some((&selector, bytes)) = data.split_first() else {
        return;
    };
    match selector % 3 {
        0 => {
            if let Ok(text) = std::str::from_utf8(bytes) {
                let _ = vlie_sync_dispatch::parse(text, Path::new(".vlie.toml"));
            }
        }
        1 => {
            write(".editorconfig", bytes);
            for source in ["src/main/A.java", "src/test/b.kt"] {
                let _ = vlie_sync_dispatch::editorconfig_properties(&root().join(source));
            }
        }
        _ => {
            write(".vlie/project.json", bytes);
            let _ = vlie_sync_dispatch::load_project_config(root());
        }
    }
}

/// The directory that stands for the repository.
fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("vlie-fuzz-{}", std::process::id()));
        std::fs::create_dir_all(root.join(".vlie")).expect("the temporary directory is writable");
        root
    })
}

fn write(name: &str, bytes: &[u8]) {
    std::fs::write(root().join(name), bytes).expect("the temporary directory is writable");
}
