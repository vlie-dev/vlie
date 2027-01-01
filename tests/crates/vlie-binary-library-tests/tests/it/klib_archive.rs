// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_archives::{detect_kotlin_stdlib, read_klib};

fn kotlinc_lib(name: &str) -> Option<std::path::PathBuf> {
    let stdlib = detect_kotlin_stdlib()?;
    let path = stdlib.parent()?.join(name);
    path.is_file().then_some(path)
}

/// The JS standard library klib a kotlinc distribution ships carries
/// the same fragments a metadata klib does.
#[test]
fn a_stdlib_klib_declares_its_core_types_and_top_level_functions() {
    let Some(path) = kotlinc_lib("kotlin-stdlib-js.klib") else {
        vlie_fixtures::testing::lacks("a kotlinc distribution's kotlin-stdlib-js.klib", true);
        return;
    };
    let file = std::fs::File::open(&path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let contents = read_klib(&mut archive).unwrap();
    assert_eq!(contents.unique_name.as_deref(), Some("kotlin"));
    let fqns: Vec<&str> = contents.classes.iter().map(|c| c.fqn.as_str()).collect();
    for core in [
        "kotlin.collections.ArrayList",
        "kotlin.Pair",
        "kotlin.text.StringBuilder",
    ] {
        assert!(fqns.contains(&core), "{core} missing");
    }
    let list_of = contents
        .classes
        .iter()
        .filter(|c| c.kotlin_info.as_ref().is_some_and(|k| k.is_file_facade))
        .flat_map(|c| c.members.iter())
        .any(|m| m.name == "listOf");
    assert!(list_of, "a package facade declares listOf");
}

#[test]
fn metadata_components_ignore_unrelated_local_headers() {
    use std::io::{Cursor, Write as _};

    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        ("default/ir/unneeded", "ir"),
        ("default/manifest", "unique_name=lib"),
    ] {
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let mut bytes = w.finish().unwrap().into_inner();
    bytes[0] = 0;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(
        read_klib(&mut archive).unwrap().unique_name.as_deref(),
        Some("lib")
    );
}

#[test]
fn an_archive_without_a_manifest_is_rejected() {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        w.start_file(
            "default/linkdata/package_a/0_a.knm",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.finish().unwrap();
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
    assert!(read_klib(&mut archive).is_err());
}
