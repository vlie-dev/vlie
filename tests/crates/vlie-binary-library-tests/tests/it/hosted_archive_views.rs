// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host-owned archive queries share a stable input view and stay isolated
//! from filesystem content caches.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use smol_str::SmolStr;
use vlie_class_file::top_level_class_key;
use vlie_library_index::{
    jar_callable_index, jar_class_index, jar_class_references, jar_module, jar_services,
    jar_symbol_index, lookup_class_stub,
};
use vlie_salsa::{InternedPath, JarEntry, VlieDatabase};
use vlie_test_mocks::{MemoryBinaryArchiveReader, abstract_class, class_file, field_class};

#[test]
fn host_archive_queries_share_one_immutable_read_and_refresh_together() {
    let path = PathBuf::from("/virtual/libraries/hosted.jar");
    let first = field_class("lib/First", "Lworkspace/FirstTarget;");
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader.insert_zip(
        path.clone(),
        &[
            ("lib/First.class", &first),
            (
                "META-INF/MANIFEST.MF",
                b"Manifest-Version: 1.0\nAutomatic-Module-Name: first.host\n\n",
            ),
            (
                "META-INF/services/lib.Service",
                b"lib.First\nlib.First # duplicate\n",
            ),
        ],
    );
    let counter = reader.read_counter();
    let mut db = VlieDatabase::new();
    reader.install(&mut db, vec![entry.clone()]);
    {
        let jar = entry.jar_id(&db);
        assert!(jar_class_index(&db, jar).contains("lib.First"));
        let class = InternedPath::new(&db, SmolStr::new("lib/First.class"));
        assert_eq!(lookup_class_stub(&db, jar, class).unwrap().fqn, "lib.First");
        let symbols = jar_symbol_index(&db, jar);
        assert!(
            symbols
                .entries()
                .iter()
                .any(|entry| entry.qualified_name() == "lib.First.value")
        );
        assert!(jar_callable_index(&db, jar).is_none());
        let names = jar_class_references(&db, jar);
        assert!(names.may_name(top_level_class_key("workspace/FirstTarget")));
        assert!(!names.may_name(top_level_class_key("workspace/SecondTarget")));
        assert_eq!(jar_module(&db, jar).unwrap().name, "first.host");
        assert_eq!(
            jar_services(&db, jar)["lib.Service"],
            [SmolStr::new("lib.First")]
        );
        assert_eq!(counter.load(Ordering::Relaxed), 1);
    }
    let mut reader = MemoryBinaryArchiveReader::default();
    let second = field_class("lib/Second", "Lworkspace/SecondTarget;");
    let replacement = reader.insert_zip(
        path,
        &[
            ("lib/Second.class", &second),
            (
                "META-INF/MANIFEST.MF",
                b"Manifest-Version: 1.0\nAutomatic-Module-Name: second.host\n\n",
            ),
            ("META-INF/services/lib.Service", b"lib.Second\n"),
        ],
    );
    let counter = reader.read_counter();
    reader.install(&mut db, vec![replacement.clone()]);
    let new = replacement.jar_id(&db);
    let classes = jar_class_index(&db, new);
    assert!(classes.contains("lib.Second"));
    assert!(!classes.contains("lib.First"));
    let references = jar_class_references(&db, new);
    assert!(references.may_name(top_level_class_key("workspace/SecondTarget")));
    assert!(!references.may_name(top_level_class_key("workspace/FirstTarget")));
    assert_eq!(jar_module(&db, new).unwrap().name, "second.host");
    assert_eq!(
        jar_services(&db, new)["lib.Service"],
        [SmolStr::new("lib.Second")]
    );
    assert_eq!(counter.load(Ordering::Relaxed), 1);
}

#[test]
fn host_archive_replacement_under_a_stale_digest_does_not_reuse_stubs_or_publish_symbols() {
    let path = PathBuf::from("/virtual/libraries/same-key.jar");
    let mut first = MemoryBinaryArchiveReader::default();
    let original = abstract_class("p/Api", "Api.java", &[("before", "()I")]);
    let entry = first.insert_zip(path.clone(), &[("p/Api.class", &original)]);
    let mut db = VlieDatabase::new();
    first.install(&mut db, vec![entry.clone()]);
    let symbols = |db: &VlieDatabase| {
        jar_symbol_index(db, entry.jar_id(db))
            .entries()
            .iter()
            .map(|symbol| symbol.qualified_name().to_string())
            .collect::<Vec<_>>()
    };
    assert!(symbols(&db).iter().any(|name| name == "p.Api.before"));
    // The host supplies a new immutable view while a caller still has the
    // old identity. Even with the same JarId no old stub can be reused.
    let mut second = MemoryBinaryArchiveReader::default();
    let revision = abstract_class("p/Api", "Api.java", &[("after", "()I")]);
    let actual = second.insert_zip(path, &[("p/Api.class", &revision)]);
    assert_ne!(entry.hash, actual.hash);
    second.install(&mut db, vec![entry.clone()]);
    let names = symbols(&db);
    assert!(names.iter().any(|name| name == "p.Api.after"));
    assert!(!names.iter().any(|name| name == "p.Api.before"));
    let jar = entry.jar_id(&db);
    let stub = lookup_class_stub(
        &db,
        jar,
        InternedPath::new(&db, SmolStr::new("p/Api.class")),
    )
    .unwrap();
    assert!(stub.members.iter().any(|member| member.name == "after"));
    assert!(jar_class_references(&db, jar).may_name(top_level_class_key("any/Name")));

    // A separate database still has the original view and the same key.
    let mut original_view = MemoryBinaryArchiveReader::default();
    original_view.insert_zip(entry.path.clone(), &[("p/Api.class", &original)]);
    let mut other = VlieDatabase::new();
    original_view.install(&mut other, vec![entry.clone()]);
    assert!(symbols(&other).iter().any(|name| name == "p.Api.before"));
    assert!(!symbols(&other).iter().any(|name| name == "p.Api.after"));
}

#[test]
fn hosted_missing_corrupt_wrong_name_and_multirelease_archives_use_existing_decode_rules() {
    let mut reader = MemoryBinaryArchiveReader::default();
    let missing = JarEntry::new(PathBuf::from("/virtual/missing.jar"), [1; 16]);
    let malformed = reader.insert_archive(PathBuf::from("/virtual/malformed.jar"), b"not a zip");
    let base = class_file("p/Thing", 52);
    let modern = class_file("p/Thing", 65);
    let wrong = class_file("p/Actual", 65);
    let rich = reader.insert_zip(
        PathBuf::from("/virtual/multiple.jar"),
        &[
            (
                "META-INF/MANIFEST.MF",
                b"Manifest-Version: 1.0\nMulti-Release: true\n\n",
            ),
            ("p/Thing.class", &base),
            ("META-INF/versions/21/p/Thing.class", &modern),
            ("p/Wrong.class", &wrong),
            ("p/Broken.class", b"not a class"),
        ],
    );
    let java8 = JarEntry {
        release: Some(8),
        ..rich.clone()
    };
    let java21 = JarEntry {
        release: Some(21),
        ..rich
    };
    let mut db = VlieDatabase::new();
    reader.install(
        &mut db,
        vec![
            missing.clone(),
            malformed.clone(),
            java8.clone(),
            java21.clone(),
        ],
    );
    for entry in [&missing, &malformed] {
        let jar = entry.jar_id(&db);
        assert!(jar_class_index(&db, jar).is_empty());
        assert!(jar_symbol_index(&db, jar).is_empty());
        assert!(jar_module(&db, jar).is_none());
        assert!(jar_services(&db, jar).is_empty());
        assert!(
            lookup_class_stub(
                &db,
                jar,
                InternedPath::new(&db, SmolStr::new("p/Anything.class"))
            )
            .is_none()
        );
    }
    for (entry, expected_path, major) in [
        (&java8, "p/Thing.class", 52),
        (&java21, "META-INF/versions/21/p/Thing.class", 65),
    ] {
        let jar = entry.jar_id(&db);
        let classes = jar_class_index(&db, jar);
        assert_eq!(classes.class_path_for("p.Thing"), Some(expected_path));
        let stub = lookup_class_stub(
            &db,
            jar,
            InternedPath::new(&db, SmolStr::new(expected_path)),
        )
        .unwrap();
        assert_eq!(stub.read_notes.major, major);
        assert!(
            lookup_class_stub(
                &db,
                jar,
                InternedPath::new(&db, SmolStr::new("p/Wrong.class"))
            )
            .is_none()
        );
        assert!(
            lookup_class_stub(
                &db,
                jar,
                InternedPath::new(&db, SmolStr::new("p/Broken.class"))
            )
            .unwrap()
            .parse_failed()
        );
    }
}

#[test]
fn hosted_signature_archives_supply_release_classes_and_module_descriptors() {
    use vlie_library_index::{jdk_has_class_at, jdk_modules::jdk_module_descriptors_for_archive};

    let mut reader = MemoryBinaryArchiveReader::default();
    let eight = class_file("p/Eight", 52);
    let modern = class_file("p/One", 69);
    let signature = reader.insert_zip(
        PathBuf::from("/virtual/jdk/lib/ct.sym"),
        &[
            ("8/p/Eight.sig", &eight),
            (
                "P/api/module-info.sig",
                include_bytes!("../fixtures/modules/api/module-info.class"),
            ),
            ("P/api/p/One.sig", &modern),
            ("P/broken/module-info.sig", b"broken module descriptor"),
        ],
    );
    let image = JarEntry::new(PathBuf::from("/virtual/jdk/lib/modules"), [1; 16]);
    let mut db = VlieDatabase::new();
    reader.install(&mut db, vec![image.clone(), signature.clone()]);
    let pool = [image.clone(), signature.clone()];
    assert_eq!(
        jdk_has_class_at(&db, &image, &pool, 8, "p.Eight"),
        Some(true)
    );
    assert_eq!(
        jdk_has_class_at(&db, &image, &pool, 8, "p.One"),
        Some(false)
    );
    assert_eq!(
        jdk_has_class_at(&db, &signature, &pool, 25, "p.One"),
        Some(true)
    );
    assert_eq!(
        jdk_has_class_at(&db, &signature, &pool, 25, "p.Eight"),
        Some(false)
    );
    assert_eq!(jdk_has_class_at(&db, &image, &[], 25, "p.One"), None);
    let view = JarEntry {
        release: Some(25),
        ..signature
    };
    let descriptors = jdk_module_descriptors_for_archive(&db, view.jar_id(&db));
    assert_eq!(descriptors.len(), 1);
    assert_eq!(descriptors[0].name, "api");
}

#[test]
fn literal_dollar_digit_binary_names_participate_in_kotlin_presence_search() {
    let mut reader = MemoryBinaryArchiveReader::default();
    let plain = class_file("p/Plain$2", 52);
    // Presence probing deliberately looks for the descriptor bytes without
    // parsing metadata. A SourceFile string is sufficient for this branch.
    let candidate = abstract_class("p/Facade$2", "Lkotlin/Metadata;", &[]);
    let negative = reader.insert_zip(
        "virtual/negative.jar".into(),
        &[("p/Plain$2.class", &plain)],
    );
    let positive = reader.insert_zip(
        "virtual/positive.jar".into(),
        &[("p/Facade$2.class", &candidate)],
    );
    let mut db = VlieDatabase::new();
    reader.install(&mut db, vec![negative.clone(), positive.clone()]);
    assert!(jar_callable_index(&db, negative.jar_id(&db)).is_none());
    assert!(jar_callable_index(&db, positive.jar_id(&db)).is_some());
}
