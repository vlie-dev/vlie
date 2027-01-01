// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the readers of an archive on the classpath: any bytes, named as a
//! JAR and as a klib, index into classes or fail, and never panic. The readers
//! open a path, so each input goes through one file.

#![no_main]

use std::path::PathBuf;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use vlie_fuzz::on_analysis_stack;
use vlie_binary_archives::{CompositeArchive, JarClassIndex};

fuzz_target!(|data: &[u8]| on_analysis_stack(data, read));

fn read(data: &[u8]) {
    static PATHS: OnceLock<[PathBuf; 2]> = OnceLock::new();
    let paths = PATHS.get_or_init(|| {
        ["jar", "klib"].map(|extension| {
            let name = format!("vlie-fuzz-{}.{extension}", std::process::id());
            std::env::temp_dir().join(name)
        })
    });
    for path in paths {
        std::fs::write(path, data).expect("the temporary directory takes the archive");
        // A release makes the index ask for versioned entries (JEP 238).
        let _ = JarClassIndex::build_from_path(path, Some(21));
        let _ = CompositeArchive::open(path);
        let _ = vlie_binary_archives::archive_module(path);
        let _ = vlie_binary_archives::manifest_class_path(path);
    }
}
