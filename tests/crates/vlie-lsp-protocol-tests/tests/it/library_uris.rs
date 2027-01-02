// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a client opens the document of a library class.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use vlie_core::Language;
use vlie_ide_symbol_queries::archive::{LibraryDocument, parse_document_path};
use vlie_lsp_protocol::library_uris::LibraryUris;
use vlie_lsp_protocol::uri::{LIBRARY_SCHEME, library_path, to_path};

fn document(binary_name: &str, language: Language) -> LibraryDocument {
    LibraryDocument {
        archive: "0a1b-21".to_owned(),
        binary_name: binary_name.to_owned(),
        language,
        text: "class A {}".into(),
        from_source: false,
    }
}

fn copy(document: &LibraryDocument) -> Option<PathBuf> {
    Some(PathBuf::from("/cache").join(document.path()))
}

fn uri(uris: &LibraryUris, document: &LibraryDocument) -> Option<String> {
    uris.uri(document).map(|uri| uri.0)
}

#[test]
fn a_client_that_fetches_content_gets_the_library_scheme() {
    let uris = LibraryUris::content();
    for (document, expected) in [
        (
            document("java/util/Map", Language::Java),
            "vlie-lib:///0a1b-21/java/util/Map.java",
        ),
        (
            document("kotlin/Lazy$1", Language::Kotlin),
            "vlie-lib:///0a1b-21/kotlin/Lazy%241.kt",
        ),
    ] {
        assert_eq!(uri(&uris, &document).as_deref(), Some(expected));
    }
}

#[test]
fn other_clients_get_the_file_of_a_copy() {
    let uris = LibraryUris::copies(|| true, copy);
    let map = document("java/util/Map", Language::Java);
    assert_eq!(
        uri(&uris, &map).as_deref(),
        Some("file:///cache/0a1b-21/java/util/Map.java")
    );
}

/// Without the grant to write copies, none is asked for.
#[test]
fn a_library_location_needs_the_grant_for_its_copy() {
    let uris = LibraryUris::copies(|| false, |_| panic!("no copy may be made"));
    assert_eq!(uri(&uris, &document("A", Language::Java)), None);
}

#[test]
fn a_copy_that_cannot_be_written_has_no_uri() {
    let uris = LibraryUris::copies(|| true, |_| None);
    assert_eq!(uri(&uris, &document("A", Language::Java)), None);
}

#[test]
fn the_default_names_no_library_document() {
    let uris = LibraryUris::default();
    assert_eq!(uri(&uris, &document("A", Language::Java)), None);
}

/// A clone goes to another thread and answers as the original does.
#[test]
fn a_clone_names_documents_on_another_thread() {
    let uris = LibraryUris::copies(|| true, copy);
    let map = document("java/util/Map", Language::Java);
    let expected = uri(&uris, &map);
    let clone = uris.clone();
    let named = std::thread::spawn(move || uri(&clone, &map))
        .join()
        .unwrap();
    assert_eq!(named, expected);
    assert!(format!("{uris:?}").contains("has_copy_resolver: true"));
}

#[test]
fn virtual_content_uris_round_trip_through_library_path_and_archive_parser() {
    let uris = LibraryUris::content();
    let cases = [
        (
            "0123456789abcdef",
            "java/lang/String",
            Language::Java,
            "java.lang.String",
            false,
        ),
        (
            "deadbeef-21",
            "java/util/Map$Entry",
            Language::Java,
            "java.util.Map$Entry",
            true,
        ),
        (
            "cafebabe",
            "kotlin/collections/MapsKt",
            Language::Kotlin,
            "kotlin.collections.MapsKt",
            false,
        ),
        (
            "abcd1234-17",
            "kotlin/Lazy$Companion$1",
            Language::Kotlin,
            "kotlin.Lazy$Companion$1",
            true,
        ),
        ("fedcba98", "TopLevel", Language::Java, "TopLevel", false),
    ];

    for (archive, binary_name, language, expected_dotted, from_source) in cases {
        let doc = LibraryDocument {
            archive: archive.to_owned(),
            binary_name: binary_name.to_owned(),
            language,
            text: "/* stub */".into(),
            from_source,
        };
        let produced = uris.uri(&doc).expect("content client always names a URI");
        assert!(
            produced.0.starts_with(&format!("{LIBRARY_SCHEME}:///")),
            "{}",
            produced.0
        );
        assert_eq!(
            to_path(&produced),
            None,
            "vlie-lib URI is never a file path"
        );

        let decoded = library_path(&produced).expect("valid vlie-lib URI path");
        assert_eq!(decoded, format!("/{}", doc.path()));

        let (parsed_archive, parsed_class) =
            parse_document_path(&decoded).expect("LibraryDocument::path parses cleanly");
        assert_eq!(parsed_archive, archive);
        assert_eq!(parsed_class, expected_dotted);
    }
}

#[test]
fn copies_evaluates_availability_gate_on_each_lookup_without_invoking_denied_resolver() {
    static AVAILABLE: AtomicBool = AtomicBool::new(false);
    fn check_available() -> bool {
        AVAILABLE.load(Ordering::SeqCst)
    }

    let invocations = Arc::new(AtomicUsize::new(0));
    let counter = invocations.clone();
    let uris = LibraryUris::copies(check_available, move |doc| {
        counter.fetch_add(1, Ordering::SeqCst);
        Some(PathBuf::from("/extracted/cache").join(doc.path()))
    });

    let doc = document("java/util/List", Language::Java);

    AVAILABLE.store(false, Ordering::SeqCst);
    assert_eq!(uris.uri(&doc), None);
    assert_eq!(invocations.load(Ordering::SeqCst), 0);

    AVAILABLE.store(true, Ordering::SeqCst);
    let resolved = uris.uri(&doc).expect("grant enabled");
    assert_eq!(invocations.load(Ordering::SeqCst), 1);
    assert_eq!(
        to_path(&resolved),
        Some(PathBuf::from(
            "/extracted/cache/0a1b-21/java/util/List.java"
        ))
    );
    assert_eq!(library_path(&resolved), None);

    AVAILABLE.store(false, Ordering::SeqCst);
    assert_eq!(uris.uri(&doc), None);
    assert_eq!(invocations.load(Ordering::SeqCst), 1);
}

#[test]
fn copies_round_trips_cache_paths_with_spaces_inner_classes_and_selective_misses() {
    let uris = LibraryUris::copies(
        || true,
        |doc| {
            if doc.binary_name.starts_with("missing/") {
                return None;
            }
            Some(PathBuf::from("/var/cache/vlie dir/libs #1").join(doc.path()))
        },
    );

    let inner_java = document("java/util/Map$Entry", Language::Java);
    let java_uri = uris.uri(&inner_java).expect("extracted Java path");
    assert!(
        java_uri
            .0
            .starts_with("file:///var/cache/vlie%20dir/libs%20%231/")
    );
    assert!(java_uri.0.ends_with("/java/util/Map%24Entry.java"));
    assert_eq!(
        to_path(&java_uri),
        Some(PathBuf::from(
            "/var/cache/vlie dir/libs #1/0a1b-21/java/util/Map$Entry.java"
        ))
    );

    let inner_kotlin = document("kotlin/Pair$Companion", Language::Kotlin);
    let kotlin_uri = uris.uri(&inner_kotlin).expect("extracted Kotlin path");
    assert_eq!(
        to_path(&kotlin_uri),
        Some(PathBuf::from(
            "/var/cache/vlie dir/libs #1/0a1b-21/kotlin/Pair$Companion.kt"
        ))
    );

    let missing = document("missing/NoSuchClass", Language::Java);
    assert_eq!(uris.uri(&missing), None);
}

#[test]
fn debug_formatting_distinguishes_default_content_and_copy_modes() {
    let default_uris = LibraryUris::default();
    let default_dbg = format!("{default_uris:?}");
    assert!(default_dbg.contains("LibraryUris"), "{default_dbg}");
    assert!(default_dbg.contains("content: false"), "{default_dbg}");
    assert!(
        default_dbg.contains("has_copy_resolver: false"),
        "{default_dbg}"
    );

    let content_uris = LibraryUris::content();
    let content_clone = content_uris.clone();
    let content_dbg = format!("{content_clone:?}");
    assert_eq!(content_dbg, format!("{content_uris:?}"));
    assert!(content_dbg.contains("content: true"), "{content_dbg}");
    assert!(
        content_dbg.contains("has_copy_resolver: false"),
        "{content_dbg}"
    );

    let copy_uris = LibraryUris::copies(|| false, |_| None);
    let copy_dbg = format!("{copy_uris:?}");
    assert!(copy_dbg.contains("content: false"), "{copy_dbg}");
    assert!(copy_dbg.contains("has_copy_resolver: true"), "{copy_dbg}");
}
