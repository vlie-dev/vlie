// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin library (`.klib`) metadata reading.
//!
//! A `commonMain` compilation of a multiplatform project compiles against
//! metadata `.klib` archives rather than JARs: a ZIP holding a `manifest`
//! properties file and, per package, `linkdata/package_<fq name>/*.knm`
//! fragments, each a `ProtoBuf.PackageFragment` with the klib extensions
//! ([`crate::kotlin_builtins::parse_fragment`]). The layout puts every path
//! under one component directory, `default/` by convention.
//!
//! A klib's classes become metadata stubs like `.kotlin_builtins` ones, and
//! each fragment's package declarations a file facade stub named
//! `<package>.__<fragment>`, which no source spells.

use std::io::{Read, Seek};
use std::path::Path;

use smol_str::SmolStr;

use crate::class_stub::ClassStub;
use crate::jar::JarReadError;
use crate::kotlin_proto::Flavor;

/// What a `.klib` declares.
#[derive(Debug, Default)]
pub struct KlibContents {
    /// The manifest's `unique_name`, the library's module name.
    pub unique_name: Option<SmolStr>,
    /// The library's classes and package facades.
    pub classes: Vec<ClassStub>,
}

/// Whether `path` names a Kotlin library archive.
pub fn is_klib_path(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "klib")
}

/// Read the metadata of the klib `archive`: its manifest, which must be
/// present, and every root or named package fragment. A fragment that
/// fails to decode is skipped.
pub fn read_klib<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<KlibContents, JarReadError> {
    let mut budget = crate::jar::MetadataBudget::default();
    let mut manifest = None;
    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        let name = file.name()?;
        if name.split('/').count() == 2 && name.ends_with("/manifest") {
            manifest = Some((
                name.trim_end_matches("manifest").to_owned(),
                budget.read(file)?,
            ));
            break;
        }
    }
    let (component, manifest) =
        manifest.ok_or_else(|| JarReadError::ParseFailed("klib has no manifest".into()))?;
    let mut contents = KlibContents {
        unique_name: String::from_utf8_lossy(&manifest)
            .lines()
            .find_map(|line| line.strip_prefix("unique_name="))
            .map(|n| SmolStr::new(n.trim())),
        classes: Vec::new(),
    };
    let mut seen = rustc_hash::FxHashSet::default();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let name = entry.name()?;
        let Some((package, stem)) = name.strip_prefix(&component).and_then(fragment_path) else {
            continue;
        };

        let facade = if package.is_empty() {
            format!("__{stem}")
        } else {
            format!("{package}.__{stem}")
        };
        let bytes = budget.read(entry)?;
        let Ok(fragment) =
            crate::kotlin_builtins::parse_fragment(&bytes, Flavor::Klib, Some(&facade))
        else {
            continue;
        };
        for mut stub in fragment.classes.into_iter().chain(fragment.facade) {
            if let Some(info) = stub.kotlin_info.as_mut() {
                info.module_name = contents.unique_name.clone();
            }
            if seen.insert(stub.fqn.clone()) {
                contents.classes.push(stub);
            }
        }
    }
    Ok(contents)
}

fn fragment_path(name: &str) -> Option<(&str, &str)> {
    let (dir, file) = name.strip_prefix("linkdata/")?.split_once('/')?;
    let package = if dir == "root_package" {
        ""
    } else {
        dir.strip_prefix("package_")?
    };
    Some((package, file.strip_suffix(".knm")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_and_named_fragments_have_distinct_facades() {
        assert_eq!(
            fragment_path("linkdata/root_package/0_root.knm"),
            Some(("", "0_root"))
        );
        assert_eq!(
            fragment_path("linkdata/package_a.b/0_b.knm"),
            Some(("a.b", "0_b"))
        );
    }

    fn kotlinc_lib(name: &str) -> Option<std::path::PathBuf> {
        let stdlib = crate::detect_kotlin_stdlib()?;
        let path = stdlib.parent()?.join(name);
        path.is_file().then_some(path)
    }

    /// The JS standard library klib a kotlinc distribution ships carries
    /// the same fragments a metadata klib does.
    #[test]
    fn a_stdlib_klib_declares_its_core_types_and_top_level_functions() {
        let Some(path) = kotlinc_lib("kotlin-stdlib-js.klib") else {
            vlie_common::testing::lacks("a kotlinc distribution's kotlin-stdlib-js.klib", true);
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
}
