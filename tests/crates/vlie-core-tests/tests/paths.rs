// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::io;
use std::path::{Path, PathBuf};

use vlie_core::{
    Backslash, RootSpelling, absolute_target_path, below_logical_root, canonical_existing_target,
    canonical_target, join_path, join_target_path, logical_path, path_from_logical, replace_root,
    repo_group_cache_dir, user_cache_dir,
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

/// Preserve the spelling of a path under a Windows verbatim root, where
/// PathBuf::join itself removes parent components.
fn spelled_path(root: &Path, suffix: &str) -> PathBuf {
    let mut path = root.as_os_str().to_os_string();
    path.push(std::path::MAIN_SEPARATOR_STR);
    path.push(suffix.replace('/', std::path::MAIN_SEPARATOR_STR));
    PathBuf::from(path)
}

/// `..` after a missing name has no target the file system agrees on, so
/// it is refused, and the error names the path.
#[test]
fn a_parent_of_a_missing_directory_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("A.kt"), "class A").unwrap();
    for spelling in [dir.path(), root.as_path()] {
        assert_eq!(
            canonical_target(&spelled_path(spelling, "new/A.java")).unwrap(),
            root.join("new/A.java")
        );
        for suffix in ["new/../../A.java", "new/../A.kt", "new/.."] {
            let path = spelled_path(spelling, suffix);
            // Callers looking up an existing target can distinguish a missing
            // directory from malformed input and keep a watch on that name.
            assert_eq!(
                canonical_existing_target(&path).unwrap_err().kind(),
                io::ErrorKind::NotFound
            );
            let error = canonical_target(&path).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(
                error.to_string().contains(&path.display().to_string()),
                "{error}"
            );
        }
        let file_parent = spelled_path(spelling, "A.kt/../A.java");
        assert_eq!(
            canonical_existing_target(&file_parent).unwrap_err().kind(),
            io::ErrorKind::NotADirectory
        );
        assert_eq!(
            canonical_target(&file_parent).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[test]
fn a_parent_of_an_existing_directory_can_name_a_missing_target() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("existing")).unwrap();
    for spelling in [dir.path(), root.as_path()] {
        assert_eq!(
            canonical_target(&spelled_path(spelling, "existing/../new/A.kt")).unwrap(),
            root.join("new/A.kt")
        );
        assert_eq!(
            canonical_target(&spelled_path(spelling, "existing/..")).unwrap(),
            root
        );
    }
}

#[test]
fn a_joined_target_retains_the_parent_component_for_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let relative = Path::new("missing/../A.java");
    let joined = join_target_path(&root, relative);
    assert!(
        absolute_target_path(relative)
            .unwrap()
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    );
    assert_eq!(joined, spelled_path(&root, "missing/../A.java"));
    assert_eq!(
        canonical_target(&joined).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    #[cfg(windows)]
    assert_eq!(
        canonical_target(&spelled_path(&root, "C:other/../A.java"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        join_target_path(&root, Path::new("./src/A.kt")),
        root.join("src").join("A.kt")
    );
}

#[test]
fn canonical_target_resolves_a_link_before_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let real_parent = root.join("real");
    let real_child = real_parent.join("child");
    std::fs::create_dir_all(&real_child).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real_child, root.join("link")).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dir.path().join("link"))
            .arg(dir.path().join("real").join("child"))
            .status()
            .unwrap();
        assert!(status.success());
    }
    for spelling in [dir.path(), root.as_path()] {
        assert_eq!(
            canonical_target(&spelled_path(spelling, "link/../Missing.java")).unwrap(),
            real_parent.join("Missing.java")
        );
    }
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
