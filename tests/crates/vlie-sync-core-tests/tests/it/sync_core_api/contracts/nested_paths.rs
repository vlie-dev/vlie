// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_sync_core::nested::paths::*;

    #[test]
    fn a_path_outside_the_root_never_reads_as_one_inside() {
        let root = BuildRoot::of(Path::new("/r"));
        assert_eq!(root.relative("/r/ext/src"), "ext/src");
        assert_eq!(root.relative("ext/./src/"), "ext/src");
        assert_eq!(root.relative("/ext/src"), "/ext/src");
        assert!(root.is_left_by("/ext/src"));
        assert!(root.is_left_by("/r/../ext/src"));
        assert!(root.is_left_by("../ext/src"));
        assert!(!root.is_left_by("/r/ext/src"));
        assert!(!root.is_left_by(""));
    }

    #[test]
    fn a_mount_spells_paths_and_ids_from_the_outer_root() {
        let mount = Mount::at("a/../tools/x");
        assert_eq!(mount.dir(), "tools/x");
        assert_eq!(mount.path(""), "tools/x");
        assert_eq!(mount.path("../y/src"), "tools/y/src");
        assert_eq!(mount.path("/abs/src"), "/abs/src");
        assert_eq!(mount.module_id(":root"), ":tools:x");
        assert_eq!(mount.module_id("lib"), ":tools:x:lib");
        assert_eq!(mount.module_id(":..:y"), ":tools:y");
    }

    #[test]
    fn a_mount_on_another_root_keeps_its_paths_absolute() {
        for root in ["D:/shared/build", "//host/share/build"] {
            let mount = Mount::at(root);
            assert_eq!(mount.dir(), root);
            assert_eq!(mount.path("."), root);
            assert_eq!(mount.path("src"), format!("{root}/src"));
            assert_eq!(
                mount.path("../lib"),
                format!("{}/lib", root.trim_end_matches("/build"))
            );
        }
    }

    /// A model names paths as the system it was written on does, and each
    /// spelling is taken for what it is on every system.
    #[test]
    fn a_windows_path_is_rooted_and_rebased_like_any_other() {
        let rooted = [
            "/shared",
            r"\shared",
            r"C:\shared",
            "c:/shared",
            r"\\host\share",
        ];
        for rooted in rooted {
            assert!(is_rooted(rooted), "{rooted}");
            assert_eq!(Mount::at("a").path(rooted), rooted);
        }
        for relative in ["shared", "../shared", r"..\shared", "", "."] {
            assert!(!is_rooted(relative), "{relative}");
        }
        assert_eq!(normalize_rel_path(r"..\core\.\src"), "../core/src");
        assert_eq!(Mount::at("a").path(r"..\core\src"), "core/src");
        assert_eq!(normalize_rooted(r"C:\..\shared\x\..\src"), "C:/shared/src");
        assert_eq!(normalize_rooted("/../shared"), "/shared");
        assert_eq!(normalize_rooted(r"\\host\share\src"), "//host/share/src");
    }

    #[test]
    fn a_windows_root_holds_what_lies_under_it_in_any_spelling() {
        let root = BuildRoot::of(Path::new(r"C:\r"));
        let inside = [
            r"C:\r\ext\src",
            "c:/R/ext/src",
            r"\\?\C:\r\ext\src",
            r"C:\r\x\..\ext\src",
        ];
        for inside in inside {
            assert_eq!(root.relative(inside), "ext/src", "{inside}");
            assert!(!root.is_left_by(inside), "{inside}");
        }
        let outside = [
            r"C:\ext\src",
            r"C:\rest\src",
            r"C:\r\..\src",
            r"D:\r\src",
            "/r/src",
            r"..\src",
        ];
        for outside in outside {
            assert!(root.is_left_by(outside), "{outside}");
        }
        assert_eq!(root.relative(r"C:\..\shared"), "C:/shared");
    }

    // A fictitious UNC share is a lexical path on Unix. On Windows,
    // BuildRoot probes the filesystem and would contact that server.
    #[cfg(not(windows))]
    #[test]
    fn unc_roots_match_both_separator_spellings() {
        let root = BuildRoot::of(Path::new(r"\\host\share\workspace"));
        for path in [
            r"\\HOST\SHARE\workspace\src",
            "//host/share/workspace/src",
            r"\\?\UNC\host\share\workspace\src",
        ] {
            assert_eq!(root.relative(path), "src", "{path}");
            assert!(!root.is_left_by(path));
        }
        let slash_root = BuildRoot::of(Path::new("//host/share/workspace"));
        assert_eq!(slash_root.relative(r"\\HOST\SHARE\workspace\src"), "src");
        assert!(root.is_left_by("//host/share/workspaces/src"));
        assert!(root.is_left_by("//host/another/workspace/src"));
        assert!(root.is_left_by("/host/share/workspace/src"));
    }

    #[test]
    fn unc_normalization_never_climbs_above_the_share() {
        assert_eq!(
            normalize_rooted("//host/share/../../src"),
            "//host/share/src"
        );
        assert_eq!(normalize_rooted(r"\\host\share\dir\.."), "//host/share");
        let normalized = normalize_rooted(r"\\host\share\dir\..\src");
        assert_eq!(normalize_rooted(&normalized), normalized);
    }

    #[test]
    fn repeated_posix_root_separators_do_not_create_a_unc_share() {
        assert_eq!(normalize_rooted("///host/share/../src"), "/host/src");
        assert_eq!(normalize_rooted("//host//share/../src"), "/host/src");
        assert_eq!(normalize_rooted("//host/share/../src"), "//host/share/src");
        assert_eq!(
            normalize_rooted(r"\\?\UNC\host\share\..\src"),
            "//host/share/src"
        );
        assert_eq!(normalize_rooted(r"\\?\C:\..\src"), "C:/src");
    }
}
