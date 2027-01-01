// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for the readers of an archive and of the Kotlin metadata in
//! one (REQ-9441): a corrupted archive, module file, built-ins resource, klib
//! fragment or structure document gives what still reads or an error, never a
//! panic.

use std::io::Cursor;
use std::sync::OnceLock;

use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use vlie_binary_archives::{
    CompositeArchive, JarClassIndex, JarReader, PlatformResolution, ProjectStructure,
};

use crate::mutation::{apply, archive_entries, edits, fixture, stored};

type Files = OnceLock<Vec<Vec<u8>>>;

/// The entries of the fixtures `archives` whose name ends in `suffix`.
fn files(archives: &[&str], suffix: &str) -> Vec<Vec<u8>> {
    archives
        .iter()
        .flat_map(|name| archive_entries(&fixture(name), suffix))
        .map(|(_, bytes)| bytes)
        .collect()
}

fn module_files() -> &'static [Vec<u8>] {
    static FILES: Files = OnceLock::new();
    FILES.get_or_init(|| {
        let archives = ["kotlin-fixtures.jar", "kotlin-multifile-overloads.jar"];
        files(&archives, ".kotlin_module")
    })
}

fn builtins() -> &'static [Vec<u8>] {
    static FILES: Files = OnceLock::new();
    FILES.get_or_init(|| files(&["stdlib-slice.jar"], ".kotlin_builtins"))
}

fn fragments() -> &'static [Vec<u8>] {
    static FILES: Files = OnceLock::new();
    FILES.get_or_init(|| {
        let archives = ["common.klib", "ktor-receivers.klib", "kmplib-js-1.0.klib"];
        files(&archives, ".knm")
    })
}

fn structures() -> &'static [Vec<u8>] {
    static FILES: Files = OnceLock::new();
    FILES.get_or_init(|| files(&["kmplib-metadata-1.0.jar"], "structure-metadata.json"))
}

/// Whole archives small enough that an edit often meets their directory.
fn archives() -> &'static [Vec<u8>] {
    static FILES: Files = OnceLock::new();
    FILES.get_or_init(|| {
        [
            "kmplib-metadata-1.0.jar",
            "kmplib-js-1.0.klib",
            "kotlin-nested-alias.jar",
            "java-fixtures.jar",
        ]
        .iter()
        .map(|name| std::fs::read(fixture(name)).expect(name))
        .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(9441),
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_mutated_module_file_never_panics(
        file in prop::sample::select(module_files()),
        edits in edits(),
    ) {
        if let Ok(mapping) = vlie_metadata_kotlin::parse_kotlin_module(&apply(&file, &edits)) {
            for package in mapping.packages.keys() {
                let _ = mapping.facade_classes(package);
            }
        }
    }

    #[test]
    fn a_mutated_builtins_resource_never_panics(
        file in prop::sample::select(builtins()),
        edits in edits(),
    ) {
        let bytes = apply(&file, &edits);
        let jar = stored(&[("kotlin/kotlin.kotlin_builtins", &bytes)]);
        let classes = JarReader::from_reader(Cursor::new(jar)).unwrap().builtins_classes();
        prop_assert!(classes.is_ok());
    }

    #[test]
    fn a_mutated_klib_fragment_never_panics(
        file in prop::sample::select(fragments()),
        edits in edits(),
    ) {
        let bytes = apply(&file, &edits);
        let klib = stored(&[
            ("default/manifest", b"unique_name=lib\n"),
            ("default/linkdata/package_p/0_p.knm", &bytes),
        ]);
        let mut archive = zip::ZipArchive::new(Cursor::new(klib)).unwrap();
        prop_assert!(vlie_binary_archives::read_klib(&mut archive).is_ok());
    }

    #[test]
    fn a_mutated_structure_document_never_panics(
        file in prop::sample::select(structures()),
        edits in edits(),
    ) {
        if let Ok(structure) = ProjectStructure::parse(&apply(&file, &edits)) {
            let visibility = vlie_core::KmpMetadataVisibility::default();
            let common = structure.visible_source_sets_for::<&str>(&[], visibility);
            prop_assert_eq!(
                structure.visible_source_sets_for::<&str>(&[PlatformResolution::Unrecorded], visibility),
                common
            );
        }
    }

    #[test]
    fn a_mutated_archive_never_panics(
        archive in prop::sample::select(archives()),
        edits in edits(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        for (name, fallback) in [("lib.jar", "lib"), ("lib.klib", "lib.klib")] {
            let path = dir.path().join(name);
            std::fs::write(&path, apply(&archive, &edits)).unwrap();
            let _ = JarClassIndex::build_from_path(&path, Some(21));
            let _ = CompositeArchive::open(&path);
            let _ = vlie_binary_archives::manifest_class_path(&path);
            // Only a readable archive can acquire a filename-derived name.
            // A damaged manifest or descriptor can prevent identification.
            let module = vlie_binary_archives::archive_module(&path);
            let Ok(zip) = vlie_binary_archives::open_archive(&path) else {
                prop_assert!(module.is_none());
                continue;
            };
            if zip.index_for_name_raw(b"META-INF/MANIFEST.MF").is_none()
                && zip.index_for_name_raw(b"module-info.class").is_none()
            {
                prop_assert_eq!(module.as_ref().map(|m| m.name.as_str()), Some(fallback));
            } else if let Some(declared) = vlie_binary_archives::declared_archive_module(&path) {
                prop_assert_eq!(module, Some(declared));
            } else if let Some(automatic) = module {
                prop_assert!(automatic.descriptor.is_none());
                prop_assert_eq!(automatic.name.as_str(), fallback);
            }
        }
    }
}
