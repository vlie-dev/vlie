// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::io;
use std::path::{Path, PathBuf};

use vlie_core::{
    Backslash, RootSpelling, below_logical_root, canonical_target, join_path, logical_path,
    path_from_bytes, path_from_logical, replace_root, repo_group_cache_dir, require_under,
    user_cache_dir,
};

#[test]
fn repo_group_cache_dir_is_under_repos() {
    assert_eq!(
        repo_group_cache_dir(Path::new("/c/vlie"), "ab12"),
        Path::new("/c/vlie/repos/ab12")
    );
}

/// Each path of a path list and of quoted debug output is replaced, and a
/// path that only shares the root's spelling is not.
#[test]
fn a_root_is_replaced_only_as_a_whole_path() {
    let cases = [
        ("/w/main", "@"),
        ("/w/main/src/A.java", "@/src/A.java"),
        ("[\"/w/main/a\", \"/w/main\"]", "[\"@/a\", \"@\"]"),
        (
            "-cp=/w/main/a.jar:/w/main:/m2/b.jar",
            "-cp=@/a.jar:@:/m2/b.jar",
        ),
        ("/w/main2/A.java", "/w/main2/A.java"),
        ("/home/w/main/A.java", "/home/w/main/A.java"),
    ];
    for (text, expected) in cases {
        assert_eq!(replace_root(text, "/w/main", "@"), expected, "{text}");
    }
    assert_eq!(replace_root("/a", "/", "@"), "/a", "the whole filesystem");
    assert_eq!(replace_root("/a\\b/c", "/a\\b", "@"), "@/c", "a Unix name");
    assert_eq!(replace_root("/W/main", "/w/main", "@"), "/W/main");
}

/// The canonical form of a Windows directory has a verbatim prefix, and a
/// build tool writes the drive-letter form of it, with either separator.
#[test]
fn a_windows_root_is_replaced_in_each_spelling() {
    let drive = [
        (r"\\?\C:\w\main\src", r"@\src"),
        (r"C:\w\main\src\A.java", r"@\src\A.java"),
        (r"c:/w/Main/build", "@/build"),
        (r"\\?\C:/w/main/A.java", "@/A.java"),
        (
            r"-cp=C:\w\main\a.jar;C:\m2\b.jar",
            r"-cp=@\a.jar;C:\m2\b.jar",
        ),
        (r"C:\w\main", "@"),
        (r"C:\w\main2\A.java", r"C:\w\main2\A.java"),
        (r"D:\w\main\A.java", r"D:\w\main\A.java"),
    ];
    for root in [r"\\?\C:\w\main", r"C:\w\main\", r"\\?\C:/w/main"] {
        for (text, expected) in drive {
            assert_eq!(replace_root(text, root, "@"), expected, "{text} in {root}");
        }
    }
    let share = [
        (r"\\?\UNC\host\w\main\src", r"@\src"),
        (r"\\host\w\main\src", r"@\src"),
        (r"\\other\w\main\src", r"\\other\w\main\src"),
    ];
    for root in [r"\\?\UNC\host\w\main", r"\\host\w\main"] {
        for (text, expected) in share {
            assert_eq!(replace_root(text, root, "@"), expected, "{text} in {root}");
        }
    }
    assert_eq!(replace_root(r"C:\a", r"C:\", "@"), r"C:\a", "a whole drive");
}

/// Text may double each backslash, and a logical path mixes separators.
#[test]
fn a_root_is_stripped_in_each_spelling() {
    use Backslash::{Escaped, Plain};
    for (root, text, backslash, rest) in [
        ("/w", "/w/A.java", Plain, Some("/A.java")),
        ("/w", "/W/A.java", Plain, None),
        ("/", "/A.java", Plain, Some("/A.java")),
        (r"\\?\D:\", r"\\?\D:\A.java", Plain, Some(r"\A.java")),
        (r"\\?\D:\", "d:/A.java", Plain, Some("/A.java")),
        (r"\\?\D:\w", r"D:\\w\\A.java", Escaped, Some(r"\\A.java")),
        (r"\\?\D:\w", r"D:\\w\\A.java", Plain, None),
        (r"\\?\D:\w", r"D:\w\A.java", Escaped, None),
        (
            r"\\?\UNC\host\share\a",
            r"\\?\UNC\host\share/a/A.java",
            Plain,
            Some("/A.java"),
        ),
        (
            r"\\?\UNC\host\share\a",
            r"\\\\?\\UNC\\host\\share/a/A.java",
            Escaped,
            Some("/A.java"),
        ),
    ] {
        let spelling = RootSpelling::of(root).unwrap();
        assert_eq!(spelling.strip(text, backslash), rest, "{text} in {root}");
    }
    assert!(RootSpelling::of("D:w").is_none(), "relative to a drive");
    for (root, volume) in [
        ("/", true),
        (r"\\?\D:\", true),
        ("D:/", true),
        ("/w", false),
        (r"\\?\UNC\host\share\", false),
    ] {
        assert_eq!(
            RootSpelling::of(root).unwrap().is_volume(),
            volume,
            "{root}"
        );
    }
}

#[test]
fn user_cache_dir_is_absolute() {
    assert!(user_cache_dir().is_absolute());
}

#[test]
fn logical_paths_are_below_their_root_at_a_segment_boundary() {
    for (path, root, below) in [
        ("/ws/src/A.java", "/ws", Some("src/A.java")),
        ("/ws", "/ws", Some("")),
        ("/ws2/A.java", "/ws", None),
        ("/A.java", "/", Some("A.java")),
        ("src/A.java", "", Some("src/A.java")),
        (r"\\?\C:/ws/src/A.java", r"\\?\C:/ws", Some("src/A.java")),
        (r"\\?\C:/ws2/A.java", r"\\?\C:/ws", None),
        (r"\\?\C:/A.java", r"\\?\C:/", Some("A.java")),
        (
            r"\\?\UNC\server\share/ws/B.kt",
            r"\\?\UNC\server\share/ws",
            Some("B.kt"),
        ),
    ] {
        assert_eq!(below_logical_root(path, root), below, "{path} in {root}");
    }
}

#[test]
fn windows_verbatim_logical_paths_restore_native_separators() {
    for (logical, native) in [
        (r"\\?\C:/work/src/A.java", r"\\?\C:\work\src\A.java"),
        (
            r"\\?\UNC\server\share/src/B.kt",
            r"\\?\UNC\server\share\src\B.kt",
        ),
        ("C:/work/src/A.java", "C:/work/src/A.java"),
    ] {
        let expected = if cfg!(windows) { native } else { logical };
        assert_eq!(path_from_logical(logical).as_os_str(), expected);
    }
}

/// `..` after a missing name has no target the file system agrees on, so
/// it is refused, and the error names the path.
#[test]
fn a_parent_of_a_missing_directory_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    assert_eq!(
        canonical_target(&root.join("new/A.java")).unwrap(),
        root.join("new/A.java")
    );
    let path = root.join("new/../../A.java");
    let error = canonical_target(&path).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(
        error.to_string().contains(&path.display().to_string()),
        "{error}"
    );
}

#[test]
fn logical_path_round_trips_to_a_canonical_filesystem_target() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("A.java");
    std::fs::write(&file, "class A {}").unwrap();
    for path in [file, root.join("missing").join("New.kt")] {
        let logical = logical_path(&path);
        let native = path_from_logical(&logical);
        assert_eq!(native, path);
        assert_eq!(canonical_target(&native).unwrap(), path);
    }
}

#[test]
fn absolute_path_joined_with_slashes() {
    let p = logical_path(Path::new("/project/moduleA/com/Foo.java"));
    assert_eq!(p.as_str(), "/project/moduleA/com/Foo.java");
}

#[test]
fn module_info_is_prefix_of_members() {
    let mi = logical_path(Path::new("/p/moduleA/module-info.java"));
    let member = logical_path(Path::new("/p/moduleA/com/Foo.java"));
    let dir = mi.strip_suffix("/module-info.java").unwrap();
    assert!(member.starts_with(&format!("{dir}/")));
}

#[test]
fn relative_path_no_leading_slash() {
    let p = logical_path(Path::new("moduleA/com/Foo.java"));
    assert_eq!(p.as_str(), "moduleA/com/Foo.java");
}

#[test]
fn join_path_preserves_native_join_for_ordinary_paths() {
    let base = Path::new("/w/project");
    assert_eq!(
        join_path(base, Path::new("src/main/java")),
        PathBuf::from("/w/project/src/main/java")
    );
    // Non-verbatim paths preserve `..` for OS symlink resolution.
    assert_eq!(
        join_path(base, Path::new("../sibling")),
        PathBuf::from("/w/project/../sibling")
    );
    assert_eq!(
        join_path(base, Path::new("/other/src")),
        PathBuf::from("/other/src")
    );
    #[cfg(windows)]
    {
        let ordinary = Path::new(r"C:\Users\alice\project");
        assert_eq!(
            join_path(ordinary, Path::new("../sibling")),
            ordinary.join("../sibling")
        );
        let verbatim = Path::new(r"\\?\C:\Users\alice\project");
        assert_eq!(
            join_path(verbatim, Path::new("src/main/java")),
            PathBuf::from(r"\\?\C:\Users\alice\project\src\main\java")
        );
        assert_eq!(
            join_path(verbatim, Path::new("./src/../src/main/java")),
            PathBuf::from(r"\\?\C:\Users\alice\project\src\main\java")
        );
    }
}

#[cfg(unix)]
#[test]
fn join_path_preserves_symlink_parent_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let real_parent = dir.path().join("real");
    let real_child = real_parent.join("child");
    let sibling = real_parent.join("module");
    std::fs::create_dir_all(&real_child).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real_child, &link).unwrap();

    let joined = join_path(&link, Path::new("../module"));
    assert_eq!(joined, link.join("../module"));
    assert_eq!(
        joined.canonicalize().unwrap(),
        sibling.canonicalize().unwrap()
    );
}

/// Windows opens a verbatim path as it stands, so the join resolves each
/// `..`, and at the root one has no directory to take away.
#[cfg(windows)]
#[test]
fn join_path_never_climbs_above_a_verbatim_root() {
    for (base, sub, joined) in [
        (r"\\?\C:\", "../x", r"\\?\C:\x"),
        (r"\\?\C:\", "../../x/../y", r"\\?\C:\y"),
        (r"\\?\C:\a", "../../x", r"\\?\C:\x"),
        (r"\\?\UNC\server\share\", "../x", r"\\?\UNC\server\share\x"),
        (r"\\?\C:\a\b", "..", r"\\?\C:\a"),
    ] {
        assert_eq!(
            join_path(Path::new(base), Path::new(sub)).as_os_str(),
            joined,
            "{sub} at {base}"
        );
    }
}

/// A canonical path holds neither component, so a logical path has no place
/// for one.
#[test]
fn a_logical_path_drops_the_components_that_name_no_directory() {
    for (path, logical) in [
        ("/w/./src/../A.java", "/w/src/A.java"),
        ("./A.java", "A.java"),
        ("../A.java", "A.java"),
        ("/w//src/", "/w/src"),
        ("/", "/"),
        ("", ""),
    ] {
        assert_eq!(logical_path(Path::new(path)), logical, "{path:?}");
    }
}

/// Two names that aren't Unicode keep their places, and a path from bytes is
/// the path they came from.
#[cfg(unix)]
#[test]
fn a_name_that_is_not_unicode_survives_as_bytes_and_is_replaced_as_text() {
    use std::os::unix::ffi::OsStrExt;
    let bytes = b"/w/a\xFFb/\xC3/A.java";
    let path = path_from_bytes(bytes);
    assert_eq!(path.as_os_str().as_bytes(), bytes);
    assert_eq!(path.components().count(), 5);
    assert_eq!(logical_path(&path), "/w/a\u{FFFD}b/\u{FFFD}/A.java");
}

#[test]
fn a_path_from_the_bytes_of_text_is_that_text() {
    for text in ["", "/w/A.java", "\u{e9}/\u{1F600}.kt"] {
        assert_eq!(path_from_bytes(text.as_bytes()), Path::new(text));
    }
}

#[test]
fn only_an_absolute_path_has_a_canonical_target() {
    for path in ["", "A.java", "./A.java", "../A.java"] {
        let error = canonical_target(Path::new(path)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path:?}");
        assert_eq!(error.to_string(), format!("invalid absolute path {path}"));
    }
}

/// A link gives its target's name, also where the rest is missing.
#[cfg(unix)]
#[test]
fn a_canonical_target_follows_links_and_refuses_a_dangling_one() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("real")).unwrap();
    symlink("real", root.join("link")).unwrap();
    symlink("absent", root.join("dangling")).unwrap();
    for (path, target) in [
        ("link", "real"),
        ("link/new/A.java", "real/new/A.java"),
        ("link/../real/A.java", "real/A.java"),
    ] {
        assert_eq!(
            canonical_target(&root.join(path)).unwrap(),
            root.join(target),
            "{path}"
        );
    }
    // Creating either would create a file at a place its name doesn't tell.
    for path in ["dangling", "dangling/A.java"] {
        let error = canonical_target(&root.join(path)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound, "{path}");
    }
}

/// A symlink resolution error cannot be mistaken for an absent suffix.
#[cfg(unix)]
#[test]
fn a_canonical_target_preserves_link_resolution_errors() {
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("loop", dir.path().join("loop")).unwrap();
    for path in [dir.path().join("loop"), dir.path().join("loop/A.java")] {
        let native = path.canonicalize().unwrap_err();
        let actual = canonical_target(&path).unwrap_err();
        assert_eq!(actual.raw_os_error(), native.raw_os_error());
        assert_ne!(actual.kind(), io::ErrorKind::NotFound);
    }
}

/// A file holds no directory to create a target in.
#[cfg(unix)]
#[test]
fn a_target_below_a_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A.java");
    std::fs::write(&file, "").unwrap();
    let error = canonical_target(&file.join("B.java")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotADirectory);
}

/// The roots bound whole names, and no root allows nothing.
#[test]
fn a_path_has_to_lie_under_one_of_the_roots() {
    let roots = [Path::new("/w/a"), Path::new("/w/b")];
    for path in ["/w/a", "/w/a/A.java", "/w/b/c/B.java"] {
        require_under(Path::new(path), roots).unwrap();
    }
    for path in ["/w", "/w/ab/A.java", "/w/c", "w/a/A.java", ""] {
        let error = require_under(Path::new(path), roots).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{path:?}");
        assert_eq!(
            error.to_string(),
            format!("path {path} is outside the allowed roots")
        );
    }
    assert!(require_under(Path::new("/w/a"), []).is_err());
}

#[test]
fn only_a_drive_or_a_share_is_a_windows_root() {
    for (root, windows) in [
        ("/w", false),
        ("/", false),
        ("w", false),
        ("1:/w", false),
        ("C:/w", true),
        (r"\\?\c:\w", true),
        (r"\\host\share", true),
        (r"\\?\UNC\host\share", true),
    ] {
        assert_eq!(
            RootSpelling::of(root).unwrap().is_windows(),
            windows,
            "{root}"
        );
    }
    for root in ["C:", r"\\?\C:", "C:w"] {
        assert!(RootSpelling::of(root).is_none(), "{root}");
    }
    assert_eq!(Backslash::Plain.text(), r"\");
    assert_eq!(Backslash::Escaped.text(), r"\\");
}

/// Text without the root is given back as it is, and each of several roots in
/// a row is replaced.
#[test]
fn a_replacement_copies_the_text_around_it() {
    use std::borrow::Cow;
    assert!(matches!(
        replace_root("nothing here", "/w/main", "@"),
        Cow::Borrowed("nothing here")
    ));
    for (text, expected) in [
        ("", ""),
        ("/w/main /w/main", "/w/main @"),
        ("/w/main:/w/main", "@:@"),
        ("\u{e9} /w/main/\u{e9}", "\u{e9} @/\u{e9}"),
        ("/w/main-2:/w/main.old:/w/main", "/w/main-2:/w/main.old:@"),
        ("a/w/main", "a/w/main"),
        ("_/w/main", "_/w/main"),
        ("\u{e9}/w/main", "\u{e9}/w/main"),
        ("=/w/main;", "=@;"),
        ("'/w/main',", "'/w/main',"),
        ("\"/w/main\",", "\"@\","),
    ] {
        assert_eq!(replace_root(text, "/w/main", "@"), expected, "{text}");
    }
    assert_eq!(replace_root("a", "", "@"), "a", "an empty root");
}
