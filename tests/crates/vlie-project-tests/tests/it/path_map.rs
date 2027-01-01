// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a path map reads the spellings of a Windows directory.

/// A canonical root, a working directory and a file URI spell one directory
/// with and without the verbatim prefix, on either side.
#[cfg(windows)]
#[test]
fn a_verbatim_client_root_covers_plain_paths() {
    use std::path::{Path, PathBuf};
    use vlie_sync_dispatch::path_map::PathMap;

    let daemon = tempfile::tempdir().unwrap();
    let root = daemon.path().canonicalize().unwrap();
    for client in [r"\\?\C:\workspace", r"C:\workspace", "C:/workspace"] {
        let map = PathMap::new(&[format!("{client}:{}", root.display())]).unwrap();
        for source in [
            r"\\?\C:\workspace\A.java",
            r"C:\workspace\A.java",
            "C:/workspace/A.java",
        ] {
            assert_eq!(
                map.to_daemon(Path::new(source)).unwrap(),
                root.join("A.java"),
                "{client} {source}"
            );
        }
        let target = root.join("A.java");
        let plain = target.to_str().unwrap().strip_prefix(r"\\?\").unwrap();
        for target in [
            target.clone(),
            PathBuf::from(plain),
            PathBuf::from(plain.replace('\\', "/")),
        ] {
            assert_eq!(
                map.to_client(&target).unwrap(),
                Path::new(r"C:\workspace\A.java"),
                "{client} {}",
                target.display()
            );
        }
    }
    let share = PathMap::new(&[format!(r"\\?\UNC\server\share\ws:{}", root.display())]).unwrap();
    assert_eq!(
        share
            .to_daemon(Path::new(r"\\server\share\ws\A.java"))
            .unwrap(),
        root.join("A.java")
    );
}
