// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The URI a client knows a file by.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use vlie_core::FileId;
use vlie_lsp_protocol::library_uris::LibraryUris;
use vlie_lsp_protocol::uri_mapper::{OpenDocument, UriMapper};

/// Leaves a path as it is, as a file system without links does.
fn unresolved(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// A mapper of workspace folders, each its canonical path and the client's.
fn mapper(roots: &[(&str, &str)], resolve: fn(&Path) -> PathBuf) -> UriMapper {
    let roots = roots
        .iter()
        .map(|&(canonical, client)| (canonical.into(), client.into()))
        .collect();
    UriMapper::new(FxHashMap::default(), roots, LibraryUris::default(), resolve)
}

fn path_uri(mapper: &UriMapper, path: &str) -> String {
    mapper.path_uri(Path::new(path)).0
}

#[test]
fn a_path_maps_back_under_the_clients_folder() {
    let mapper = mapper(&[("/real/app", "/link/app")], unresolved);
    for (path, uri) in [
        ("/real/app/src/A.java", "file:///link/app/src/A.java"),
        ("/real/app/my file.kt", "file:///link/app/my%20file.kt"),
        (
            "/real/application/A.java",
            "file:///real/application/A.java",
        ),
        ("/real/A.java", "file:///real/A.java"),
        ("/link/app/A.java", "file:///link/app/A.java"),
    ] {
        assert_eq!(path_uri(&mapper, path), uri, "{path}");
    }
}

/// Of nested folders the deepest holds the file, in whatever order the client
/// lists them.
#[test]
fn the_deepest_folder_names_the_path() {
    let outer = ("/real", "/outer");
    let inner = ("/real/lib", "/inner");
    for roots in [[outer, inner], [inner, outer]] {
        let mapper = mapper(&roots, unresolved);
        assert_eq!(path_uri(&mapper, "/real/lib/A.kt"), "file:///inner/A.kt");
        assert_eq!(
            path_uri(&mapper, "/real/app/A.kt"),
            "file:///outer/app/A.kt"
        );
    }
}

/// Two spellings of one folder: the first one the client gave.
#[test]
fn the_first_spelling_of_a_folder_wins() {
    let mapper = mapper(&[("/real", "/first"), ("/real", "/second")], unresolved);
    assert_eq!(path_uri(&mapper, "/real/A.java"), "file:///first/A.java");
}

#[test]
fn uri_mapper_resolves_physical_aliases_through_the_filesystem_port() {
    fn resolve(path: &Path) -> PathBuf {
        assert_eq!(path, Path::new("/alias/A.java"));
        PathBuf::from("/canonical/A.java")
    }

    let mapper = mapper(&[("/canonical", "/client")], resolve);
    assert_eq!(path_uri(&mapper, "/alias/A.java"), "file:///client/A.java");
    // A path already inside the canonical folder never needs the port.
    assert_eq!(
        path_uri(&mapper, "/canonical/B.java"),
        "file:///client/B.java"
    );
}

/// A file outside every folder keeps the path it came by, also when its
/// resolved one is another.
#[test]
fn a_path_outside_every_folder_keeps_its_spelling() {
    let mapper = mapper(&[("/canonical", "/client")], |_| "/elsewhere/A.java".into());
    assert_eq!(path_uri(&mapper, "/alias/A.java"), "file:///alias/A.java");
}

/// An open document answers to the name the client opened it by, wherever its
/// file is. The others map by their path.
#[test]
fn an_open_document_keeps_the_name_it_was_opened_by() {
    let (open, closed) = (FileId::new(1), FileId::new(2));
    let mapper = UriMapper::new(
        [(open, PathBuf::from("/opened/As.java"))]
            .into_iter()
            .collect(),
        vec![("/real".into(), "/client".into())],
        LibraryUris::default(),
        unresolved,
    );
    let path = Path::new("/real/A.java");
    assert_eq!(mapper.uri(open, path).0, "file:///opened/As.java");
    assert_eq!(mapper.uri(closed, path).0, "file:///client/A.java");
    assert_eq!(mapper.path_uri(path).0, "file:///client/A.java");
}

#[test]
fn a_mapper_without_folders_names_files_by_their_path() {
    let mapper = UriMapper::default();
    assert_eq!(path_uri(&mapper, "/w/A.java"), "file:///w/A.java");
    assert_eq!(
        mapper.uri(FileId::new(1), Path::new("/w/B.kt")).0,
        "file:///w/B.kt"
    );
}

#[test]
fn open_document_preserves_file_id_version_clone_and_debug_output() {
    for (raw_id, version) in [(0, 0), (7, 42), (999, -1), (u32::MAX - 1, i32::MAX)] {
        let doc = OpenDocument {
            file: FileId::new(raw_id),
            version,
        };
        let cloned = doc.clone();
        assert_eq!(cloned.file, doc.file);
        assert_eq!(cloned.version, doc.version);
        assert_eq!(cloned.file, FileId::new(raw_id));
        assert_eq!(cloned.version, version);
        let formatted = format!("{cloned:?}");
        assert!(formatted.contains("OpenDocument"), "{formatted}");
        assert!(formatted.contains(&version.to_string()), "{formatted}");
    }
}

#[test]
fn four_nested_canonical_roots_always_pick_the_deepest_match_in_any_order() {
    let level_one = ("/real", "/client/root");
    let level_two = ("/real/services", "/client/svc");
    let level_three = ("/real/services/auth", "/client/auth");
    let level_four = ("/real/services/auth/api", "/client/auth-api");

    let permutations = [
        [level_one, level_two, level_three, level_four],
        [level_four, level_three, level_two, level_one],
        [level_two, level_four, level_one, level_three],
        [level_three, level_one, level_four, level_two],
    ];

    for roots in &permutations {
        let current = mapper(roots, unresolved);
        assert_eq!(
            path_uri(&current, "/real/Top.java"),
            "file:///client/root/Top.java"
        );
        assert_eq!(
            path_uri(&current, "/real/services/Common.kt"),
            "file:///client/svc/Common.kt"
        );
        assert_eq!(
            path_uri(&current, "/real/services/auth/Token.kt"),
            "file:///client/auth/Token.kt"
        );
        assert_eq!(
            path_uri(&current, "/real/services/auth/api/Login.java"),
            "file:///client/auth-api/Login.java"
        );
        assert_eq!(
            path_uri(&current, "/real/services/billing/Invoice.java"),
            "file:///client/svc/billing/Invoice.java"
        );
    }
}

#[test]
fn sibling_directory_prefixes_do_not_steal_each_others_files() {
    let current = mapper(
        &[
            ("/real/app", "/client/one"),
            ("/real/app2", "/client/two"),
            ("/real/app-core", "/client/core"),
        ],
        unresolved,
    );

    assert_eq!(
        path_uri(&current, "/real/app/Main.java"),
        "file:///client/one/Main.java"
    );
    assert_eq!(
        path_uri(&current, "/real/app2/Main.java"),
        "file:///client/two/Main.java"
    );
    assert_eq!(
        path_uri(&current, "/real/app-core/Main.java"),
        "file:///client/core/Main.java"
    );
    assert_eq!(
        path_uri(&current, "/real/app_extra/Main.java"),
        "file:///real/app_extra/Main.java"
    );
    assert_eq!(
        path_uri(&current, "/real/ap/Main.java"),
        "file:///real/ap/Main.java"
    );
}

#[test]
fn open_documents_override_nested_roots_while_closed_files_and_path_uri_use_roots() {
    let open_inside = FileId::new(10);
    let open_outside = FileId::new(11);
    let closed_inside = FileId::new(12);
    let closed_outside = FileId::new(13);

    let open = FxHashMap::from_iter([
        (open_inside, PathBuf::from("/symlink/editor/Inside.java")),
        (open_outside, PathBuf::from("/scratch/unsaved dir/Out.kt")),
    ]);
    let roots = vec![
        (PathBuf::from("/real"), PathBuf::from("/workspace")),
        (
            PathBuf::from("/real/module"),
            PathBuf::from("/workspace/sub"),
        ),
    ];
    let current = UriMapper::new(open, roots, LibraryUris::default(), unresolved);
    let cloned = current.clone();
    assert_eq!(format!("{cloned:?}"), format!("{current:?}"));
    assert!(format!("{cloned:?}").contains("UriMapper"));

    assert_eq!(
        cloned
            .uri(open_inside, Path::new("/real/module/Inside.java"))
            .0,
        "file:///symlink/editor/Inside.java"
    );
    assert_eq!(
        cloned.path_uri(Path::new("/real/module/Inside.java")).0,
        "file:///workspace/sub/Inside.java"
    );
    assert_eq!(
        cloned.uri(open_outside, Path::new("/other/Out.kt")).0,
        "file:///scratch/unsaved%20dir/Out.kt"
    );
    assert_eq!(
        cloned
            .uri(closed_inside, Path::new("/real/module/Closed.kt"))
            .0,
        "file:///workspace/sub/Closed.kt"
    );
    assert_eq!(
        cloned.uri(closed_outside, Path::new("/other/Closed.kt")).0,
        "file:///other/Closed.kt"
    );
}

#[test]
fn canonicalize_callback_handles_identical_mapped_nested_and_unmapped_targets() {
    fn resolve(path: &Path) -> PathBuf {
        match path.to_str() {
            Some("/direct/should_not_call") => panic!("already matched root"),
            Some("/same/Stay.java") => PathBuf::from("/same/Stay.java"),
            Some("/alias/deep/Use.kt") => PathBuf::from("/real/sub/Use.kt"),
            Some("/alias/stray/Gone.kt") => PathBuf::from("/nowhere/Gone.kt"),
            _ => path.to_path_buf(),
        }
    }

    let current = mapper(
        &[
            ("/direct", "/client-direct"),
            ("/real", "/client-top"),
            ("/real/sub", "/client-sub"),
        ],
        resolve,
    );

    assert_eq!(
        path_uri(&current, "/direct/should_not_call"),
        "file:///client-direct/should_not_call"
    );
    assert_eq!(
        path_uri(&current, "/same/Stay.java"),
        "file:///same/Stay.java"
    );
    assert_eq!(
        path_uri(&current, "/alias/deep/Use.kt"),
        "file:///client-sub/Use.kt"
    );
    assert_eq!(
        path_uri(&current, "/alias/stray/Gone.kt"),
        "file:///alias/stray/Gone.kt"
    );
}

#[test]
fn percent_encodes_spaces_reserved_characters_and_inner_class_dollars_in_mapped_roots() {
    let current = mapper(&[("/real/proj", "/client/my proj#1 [dev]")], unresolved);
    assert_eq!(
        path_uri(&current, "/real/proj/src/Outer$Inner 2.java"),
        "file:///client/my%20proj%231%20%5Bdev%5D/src/Outer%24Inner%202.java"
    );
}
