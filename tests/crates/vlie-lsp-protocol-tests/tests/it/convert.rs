// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Service results as protocol locations.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_lsp::ErrorCode;
use gen_lsp_types::{Position, Range};
use rowan::TextRange;
use rustc_hash::FxHashMap;
use vlie_core::{ContentHash, FileId, Language};
use vlie_ide_symbol_queries::archive::{LibraryDocument, LibraryLocation};
use vlie_ide_symbol_queries::{Destination, NavTarget};
use vlie_lsp_protocol::convert::{Converter, Place};
use vlie_lsp_protocol::library_uris::LibraryUris;
use vlie_lsp_protocol::position::Encoding;
use vlie_lsp_protocol::uri_mapper::UriMapper;
use vlie_salsa::TestDb;

/// `é` is two bytes and one unit of the other encodings. `😀` is four bytes,
/// two UTF-16 units and one UTF-32 unit. `f` stands at byte 15.
const TEXT: &str = "// é\r\n/*😀*/f()\n";

const ENCODINGS: [Encoding; 3] = [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32];

fn span(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

fn range(start: (u32, u32), end: (u32, u32)) -> Range {
    let at = |(line, character)| Position { line, character };
    Range {
        start: at(start),
        end: at(end),
    }
}

/// A mapper of the folder `/w`, which the client calls `/client`.
fn mapper(library: LibraryUris) -> UriMapper {
    let roots = vec![(PathBuf::from("/w"), PathBuf::from("/client"))];
    UriMapper::new(FxHashMap::default(), roots, library, Path::to_path_buf)
}

/// A workspace that holds `TEXT` as `/w/F.kt`.
fn workspace() -> (TestDb, FileId) {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at("/w/F.kt", TEXT, Language::Kotlin);
    (db, file)
}

fn document(binary_name: &str) -> Arc<LibraryDocument> {
    Arc::new(LibraryDocument {
        archive: "0a1b".to_owned(),
        binary_name: binary_name.to_owned(),
        language: Language::Kotlin,
        text: TEXT.into(),
        from_source: true,
    })
}

/// The declaration of `f`: the line's code with its comment, and its name.
fn in_library(document: &Arc<LibraryDocument>) -> Destination {
    Destination::Library(LibraryLocation {
        document: document.clone(),
        full_range: span(7, 18),
        focus_range: span(15, 16),
        symbol: None,
    })
}

fn in_workspace(file: FileId) -> Destination {
    Destination::Workspace(target(file))
}

fn target(file: FileId) -> NavTarget {
    NavTarget {
        file,
        full_range: span(7, 18),
        focus_range: span(15, 16),
    }
}

/// The character after `/*😀*/` in each encoding: the emoji and four more.
fn name_column(encoding: Encoding) -> u32 {
    match encoding {
        Encoding::Utf8 => 8,
        Encoding::Utf16 => 6,
        Encoding::Utf32 => 5,
    }
}

/// A workspace range takes the client's name for its file and counts in the
/// negotiated encoding.
#[test]
fn a_range_is_a_location_in_the_negotiated_encoding() {
    let (db, file) = workspace();
    let uris = mapper(LibraryUris::default());
    for (encoding, comment_end) in [
        (Encoding::Utf8, 5),
        (Encoding::Utf16, 4),
        (Encoding::Utf32, 4),
    ] {
        let mut converter = Converter::new(db.db(), &uris, encoding);
        let comment = converter.range(file, span(0, 5)).unwrap();
        assert_eq!(comment.uri.0, "file:///client/F.kt");
        assert_eq!(
            comment.range,
            range((0, 0), (0, comment_end)),
            "{encoding:?}"
        );
        let name = converter.range(file, span(15, 16)).unwrap();
        let column = name_column(encoding);
        assert_eq!(name.range, range((1, column), (1, column + 1)));
    }
}

/// A declaration keeps its whole extent and its name apart, and its plain
/// location is the name, in a workspace file and a library document alike.
#[test]
fn a_declaration_converts_with_its_extent_and_name() {
    let (db, file) = workspace();
    let uris = mapper(LibraryUris::content());
    let library = document("p/FKt");
    for encoding in ENCODINGS {
        let mut converter = Converter::new(db.db(), &uris, encoding);
        let column = name_column(encoding);
        for (destination, uri) in [
            (in_workspace(file), "file:///client/F.kt"),
            (in_library(&library), "vlie-lib:///0a1b/p/FKt.kt"),
        ] {
            let place = converter.place(&destination).unwrap().unwrap();
            let expected = Place {
                uri: uri.into(),
                full: range((1, 0), (1, column + 3)),
                selection: range((1, column), (1, column + 1)),
            };
            assert_eq!(place, expected, "{encoding:?}");

            let location = converter.location(&destination).unwrap().unwrap();
            assert_eq!(location.uri, expected.uri);
            assert_eq!(location.range, expected.selection);

            let origin = range((9, 1), (9, 2));
            let link = converter.link(&destination, origin).unwrap().unwrap();
            assert_eq!(link.origin_selection_range, Some(origin));
            assert_eq!(link.target_uri, expected.uri);
            assert_eq!(link.target_range, expected.full);
            assert_eq!(link.target_selection_range, expected.selection);
        }
        let place = converter.target(&target(file)).unwrap();
        let same = converter.place(&in_workspace(file)).unwrap().unwrap();
        assert_eq!(place, same);
    }
}

#[test]
fn a_library_range_is_a_location_in_its_document() {
    let db = TestDb::new();
    for (library, uri) in [
        (LibraryUris::content(), "vlie-lib:///0a1b/p/FKt.kt"),
        (
            LibraryUris::copies(
                || true,
                |document| Some(Path::new("/copies").join(document.path())),
            ),
            "file:///copies/0a1b/p/FKt.kt",
        ),
    ] {
        let uris = mapper(library);
        for encoding in ENCODINGS {
            let mut converter = Converter::new(db.db(), &uris, encoding);
            let location = converter
                .library_range(&document("p/FKt"), span(15, 16))
                .unwrap()
                .unwrap();
            let column = name_column(encoding);
            assert_eq!(location.uri.0, uri);
            assert_eq!(location.range, range((1, column), (1, column + 1)));
        }
    }
}

/// A file the workspace no longer holds has no URI. Each conversion reports
/// it, and the converter still serves the files that are there.
#[test]
fn a_file_with_no_uri_is_an_internal_error() {
    let (db, file) = workspace();
    let gone = FileId::new(999);
    let uris = mapper(LibraryUris::content());
    let mut converter = Converter::new(db.db(), &uris, Encoding::Utf16);
    let origin = Range::default();
    let errors = [
        converter.file(gone).err(),
        converter.range(gone, span(0, 1)).err(),
        converter.target(&target(gone)).err(),
        converter.place(&in_workspace(gone)).err(),
        converter.location(&in_workspace(gone)).err(),
        converter.link(&in_workspace(gone), origin).err(),
        converter.content_hash(&in_workspace(gone)).err(),
    ];
    for (n, error) in errors.into_iter().enumerate() {
        assert_eq!(error.unwrap().code, ErrorCode::INTERNAL_ERROR, "{n}");
    }
    assert!(converter.range(file, span(0, 1)).is_ok());
}

/// A copy that can't be written is the same failure for a library document.
#[test]
fn a_library_document_with_no_uri_is_an_internal_error() {
    let db = TestDb::new();
    let uris = mapper(LibraryUris::copies(|| true, |_| None));
    let mut converter = Converter::new(db.db(), &uris, Encoding::Utf16);
    let library = document("p/FKt");
    let destination = in_library(&library);
    let errors = [
        converter.library_range(&library, span(0, 1)).err(),
        converter.place(&destination).err(),
        converter.location(&destination).err(),
        converter.link(&destination, Range::default()).err(),
        converter.content_hash(&destination).err(),
    ];
    for (n, error) in errors.into_iter().enumerate() {
        assert_eq!(error.unwrap().code, ErrorCode::INTERNAL_ERROR, "{n}");
    }
}

/// A confined client has no library locations. That is no failure: the answer
/// leaves them out.
#[test]
fn a_client_without_library_locations_gets_none() {
    let db = TestDb::new();
    for library in [
        LibraryUris::default(),
        LibraryUris::copies(|| false, |_| panic!("no copy may be made")),
    ] {
        let uris = mapper(library);
        let mut converter = Converter::new(db.db(), &uris, Encoding::Utf16);
        let library = document("p/FKt");
        let destination = in_library(&library);
        assert_eq!(converter.library_range(&library, span(0, 1)).unwrap(), None);
        assert_eq!(converter.place(&destination).unwrap(), None);
        assert_eq!(converter.location(&destination).unwrap(), None);
        let link = converter.link(&destination, Range::default()).unwrap();
        assert_eq!(link, None);
        assert_eq!(converter.content_hash(&destination).unwrap(), None);
    }
}

/// The hash is of the document the place was converted in.
#[test]
fn a_places_hash_is_that_of_its_document() {
    let (mut db, file) = workspace();
    let (_, other) = db.add_file_at("/w/A.java", "class A {}", Language::Java);
    let uris = mapper(LibraryUris::content());
    let mut converter = Converter::new(db.db(), &uris, Encoding::Utf16);
    for (destination, text) in [
        (in_workspace(file), TEXT),
        (in_workspace(other), "class A {}"),
        (in_library(&document("p/FKt")), TEXT),
    ] {
        let hash = converter.content_hash(&destination).unwrap();
        assert_eq!(hash, Some(ContentHash::of(text)));
    }
}

/// A result names one class many times, and its copy is asked for once. Two
/// classes are two documents.
#[test]
fn a_library_document_is_named_once_per_request() {
    static COPIES: AtomicUsize = AtomicUsize::new(0);
    let db = TestDb::new();
    let uris = mapper(LibraryUris::copies(
        || true,
        |document| {
            COPIES.fetch_add(1, Ordering::Relaxed);
            Some(Path::new("/copies").join(document.path()))
        },
    ));
    let mut converter = Converter::new(db.db(), &uris, Encoding::Utf16);
    for (name, copies) in [("p/A", 1), ("p/A", 1), ("p/B", 2), ("p/A", 2)] {
        let location = converter.location(&in_library(&document(name)));
        let uri = location.unwrap().unwrap().uri.0;
        assert_eq!(uri, format!("file:///copies/0a1b/{name}.kt"));
        assert_eq!(COPIES.load(Ordering::Relaxed), copies, "{name}");
    }
}
