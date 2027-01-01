// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the readers of the Kotlin metadata a library holds outside its
//! classes: a module file, a built-ins resource, a klib fragment and the
//! structure document of a multiplatform library. The first byte of an input
//! picks the reader. A resource and a fragment are read from an archive that
//! stores the input as it is, so libFuzzer mutates what the reader decodes and
//! not its compressed form.

#![no_main]

use std::io::{Cursor, Write as _};

use libfuzzer_sys::fuzz_target;
use vlie_binary_archives::{JarReader, ProjectStructure};
use vlie_fuzz::on_analysis_stack;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

fuzz_target!(|data: &[u8]| on_analysis_stack(data, read));

fn read(data: &[u8]) {
    let Some((&selector, bytes)) = data.split_first() else {
        return;
    };
    match selector % 4 {
        0 => {
            let _ = vlie_metadata_kotlin::parse_kotlin_module(bytes);
        }
        1 => {
            let jar = stored(&[("kotlin/kotlin.kotlin_builtins", bytes)]);
            let mut jar = JarReader::from_reader(jar).expect("the archive is well formed");
            let _ = jar.builtins_classes();
        }
        2 => {
            let klib = stored(&[
                ("default/manifest", b"unique_name=lib\n"),
                ("default/linkdata/package_p/0_p.knm", bytes),
            ]);
            let mut klib = ZipArchive::new(klib).expect("the archive is well formed");
            let _ = vlie_binary_archives::read_klib(&mut klib);
        }
        _ => {
            let _ = ProjectStructure::parse(bytes);
        }
    }
}

/// An archive that stores `entries` as they are.
fn stored(entries: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, bytes) in entries {
        archive
            .start_file(*name, options)
            .and_then(|()| Ok(archive.write_all(bytes)?))
            .expect("memory takes every write");
    }
    archive.finish().expect("memory takes every write")
}
