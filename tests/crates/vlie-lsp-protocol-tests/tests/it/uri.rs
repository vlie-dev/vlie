// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use std::path::Path;
use vlie_lsp_protocol::uri::*;

#[test]
fn a_file_uri_round_trips() {
    let path = Path::new("/work/my project/A b.java");
    let uri = from_path(path);
    assert_eq!(uri.0, "file:///work/my%20project/A%20b.java");
    assert_eq!(to_client_path(&uri).as_deref(), Some(path));
    #[cfg(unix)]
    assert_eq!(to_path(&uri).as_deref(), Some(path));
    #[cfg(windows)]
    {
        assert!(to_path(&uri).is_none());
        let host = Path::new("C:/work/my project/A b.java");
        assert_eq!(to_path(&from_path(host)).as_deref(), Some(host));
    }
}

#[test]
fn only_local_absolute_file_uris_name_files() {
    assert_eq!(
        to_client_path(&Uri::from("file://localhost/a/B.kt")).as_deref(),
        Some(Path::new("/a/B.kt"))
    );
    assert!(to_path(&Uri::from("untitled:Untitled-1")).is_none());
    assert!(to_path(&Uri::from("file://server/share/A.java")).is_none());
    assert!(to_path(&Uri::from("file:///a/%ZZ")).is_none());
    assert!(to_path(&Uri::from("file:///a/%FF")).is_none());
}

#[test]
fn a_library_uri_round_trips_and_names_no_file() {
    let uri = library("0a1b/java/util/Map$Entry.java");
    assert_eq!(uri.0, "vlie-lib:///0a1b/java/util/Map%24Entry.java");
    assert_eq!(
        library_path(&uri).as_deref(),
        Some("/0a1b/java/util/Map$Entry.java")
    );
    assert!(to_path(&uri).is_none());
    assert!(library_path(&Uri::from("file:///0a1b/A.java")).is_none());
    assert!(library_path(&Uri::from("vlie-lib://host/0a1b/A.java")).is_none());
}

#[test]
fn a_library_uri_may_omit_its_empty_authority() {
    for (spelled, path) in [
        (
            "vlie-lib:///0a1b/java/util/Properties.java",
            "/0a1b/java/util/Properties.java",
        ),
        (
            "vlie-lib:/0a1b/java/util/Properties.java",
            "/0a1b/java/util/Properties.java",
        ),
        (
            "vlie-lib:///0a1b/java/util/Map%24Entry.java",
            "/0a1b/java/util/Map$Entry.java",
        ),
        (
            "vlie-lib:/0a1b/java/util/Map%24Entry.java",
            "/0a1b/java/util/Map$Entry.java",
        ),
        ("vlie-lib:/0a1b/a%2520b.java", "/0a1b/a%20b.java"),
    ] {
        let uri = Uri::from(spelled);
        assert_eq!(library_path(&uri).as_deref(), Some(path), "{spelled}");
        assert!(to_path(&uri).is_none());
        let canonical = library(path.trim_start_matches('/'));
        assert_eq!(library_path(&canonical).as_deref(), Some(path), "{spelled}");
    }
}

#[test]
fn a_malformed_library_uri_names_no_document() {
    for spelled in [
        "vlie-lib://0a1b/A.java",
        "vlie-lib:0a1b/A.java",
        "vlie-lib:",
        "vlie-lib://",
        "vlie-libx:/0a1b/A.java",
        "file:/0a1b/A.java",
        "vlie-lib:/0a1b/%ZZ.java",
        "vlie-lib:/0a1b/%FF.java",
        "vlie-lib:///0a1b/%",
        "vlie-lib:/0a1b/%+F.java",
    ] {
        assert!(library_path(&Uri::from(spelled)).is_none(), "{spelled}");
    }
}

#[test]
fn from_path_strips_windows_verbatim_prefixes() {
    let drive_ordinary = from_path(Path::new(r"C:\Users\dev\App.java"));
    let drive_verbatim = from_path(Path::new(r"\\?\C:\Users\dev\App.java"));
    assert_eq!(drive_ordinary.0, "file:///C:/Users/dev/App.java");
    assert_eq!(drive_verbatim, drive_ordinary);
    assert!(to_client_path(&drive_verbatim).is_some());

    let unc_ordinary = from_path(Path::new(r"\\server\share\App.java"));
    let unc_verbatim = from_path(Path::new(r"\\?\UNC\server\share\App.java"));
    assert_eq!(unc_ordinary.0, "file:////server/share/App.java");
    assert_eq!(unc_verbatim, unc_ordinary);
    assert_eq!(
        to_client_path(&unc_verbatim).as_deref(),
        Some(Path::new("//server/share/App.java"))
    );

    #[cfg(windows)]
    {
        assert_eq!(
            to_path(&drive_verbatim).as_deref(),
            Some(Path::new("C:/Users/dev/App.java"))
        );
        assert_eq!(
            to_path(&unc_verbatim).as_deref(),
            Some(Path::new(r"\\server\share\App.java"))
        );
    }
}

#[test]
fn uri_paths_do_not_consume_queries_or_fragments() {
    for path in ["/a/A.java?query", "/a/A.kt#fragment", "/a/%00.kt"] {
        assert!(to_client_path(&Uri(format!("file://{path}"))).is_none());
        assert!(library_path(&Uri(format!("vlie-lib://{path}"))).is_none());
    }
    assert_eq!(
        to_client_path(&Uri::from("file:/a/A%3F%23.java")).as_deref(),
        Some(Path::new("/a/A?#.java"))
    );
    assert_eq!(
        library_path(&Uri::from("vlie-lib:/a/A%3F%23.kt")).as_deref(),
        Some("/a/A?#.kt")
    );
}

#[cfg(unix)]
#[test]
fn literal_backslashes_in_posix_paths_round_trip() {
    let path = Path::new(r"/workspace/A\B.java");
    assert_eq!(from_path(path).0, "file:///workspace/A%5CB.java");
    assert_eq!(to_path(&from_path(path)).as_deref(), Some(path));
}

/// The scheme decides, in any case, whether or not the rest is a path.
#[test]
fn a_file_uri_is_told_by_its_scheme() {
    for (uri, is_file) in [
        ("file:///a/A.java", true),
        ("FILE:///a/A.java", true),
        ("file:", true),
        ("file:relative", true),
        ("file", false),
        ("files:///a", false),
        ("untitled:file:", false),
        ("vlie-lib:/a/A.java", false),
        ("", false),
    ] {
        assert_eq!(is_file_uri(uri), is_file, "{uri:?}");
    }
}

/// RFC 3986 compares schemes and host names without case, and an escape's
/// digits too.
#[test]
fn schemes_hosts_and_escapes_ignore_case() {
    for uri in [
        "FILE:///a/B%2dC.java",
        "File://LocalHost/a/B%2DC.java",
        "file:/a/B-C.java",
    ] {
        assert_eq!(
            to_client_path(&Uri::from(uri)).as_deref(),
            Some(Path::new("/a/B-C.java")),
            "{uri}"
        );
    }
    let library = Uri::from("VLIE-LIB:/0a1b/A%2eJAVA");
    assert_eq!(library_path(&library).as_deref(), Some("/0a1b/A.JAVA"));
}

/// Only an absolute path of this host is one, and the characters a URI has to
/// escape don't stand in it.
#[test]
fn a_malformed_file_uri_names_no_file() {
    for uri in [
        "",
        "file",
        "file:",
        "file://",
        "file://localhost",
        "file:a/A.java",
        "file://a/A.java",
        "file:///a/A b.java",
        "file:///a\\A.java",
        "file:///a/A\n.java",
        "file:///a/A\u{7f}.java",
        "file:///a/%",
        "file:///a/%4",
        "file:///a/%+1",
        "file:///a/%é",
        "file:///a/%C3",
        "http://localhost/a/A.java",
    ] {
        assert!(to_client_path(&Uri::from(uri)).is_none(), "{uri:?}");
        assert!(to_path(&Uri::from(uri)).is_none(), "{uri:?}");
    }
}

/// Every byte outside the unreserved characters, `/` and `:` is escaped, so
/// any path comes back from its URI.
#[test]
fn every_character_of_a_path_survives_its_uri() {
    assert_eq!(
        from_path(Path::new("/a-b_c.d~e:f/é%20")).0,
        "file:///a-b_c.d~e:f/%C3%A9%2520"
    );
    assert_eq!(
        library("/0a1b/p/Ünï$1.kt").0,
        "vlie-lib:///0a1b/p/%C3%9Cn%C3%AF%241.kt"
    );
    let printable: String = (' '..='~').filter(|c| !matches!(c, '\\' | '/')).collect();
    let path = format!("/w/{printable}é漢😀\t.java");
    assert_eq!(
        to_client_path(&from_path(Path::new(&path))).as_deref(),
        Some(Path::new(&path))
    );
    assert_eq!(library_path(&library(&path)).as_deref(), Some(&*path));
}

/// A path without a root is put under one, as a URI has no relative form.
#[test]
fn a_relative_path_gets_a_root() {
    assert_eq!(from_path(Path::new("src/A.java")).0, "file:///src/A.java");
}
