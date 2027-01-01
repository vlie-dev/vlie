// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_oracle::oracle::staged::*;

    #[test]
    fn a_printed_path_names_a_staged_file_by_whole_components_only() {
        let one = StagedPaths::new(
            PathBuf::from("/elsewhere"),
            [
                (Path::new("/w/src/m0/a.kt"), "a"),
                (Path::new("/w/src/m0/ba.kt"), "ba"),
            ],
        );
        assert_eq!(one.find("/w/src/m0/a.kt"), Some("a"));
        assert_eq!(one.find("src/m0/ba.kt"), Some("ba"));
        assert_eq!(one.find("./a.kt"), Some("a"));
        assert_eq!(one.find("a.kt"), Some("a"));
        assert_eq!(one.find("c.kt"), None);
        assert_eq!(one.find("m0"), None);
        assert_eq!(one.find(""), None);

        let twins = [(Path::new("/w/a.kt"), "w"), (Path::new("/w/x/w/a.kt"), "x")];
        let elsewhere = StagedPaths::new(PathBuf::from("/elsewhere"), twins);
        assert_eq!(elsewhere.find("a.kt"), None);
        assert_eq!(elsewhere.find("x/w/a.kt"), Some("x"));
        // The directory the tool ran in settles what the names leave open.
        let root = StagedPaths::new(PathBuf::from("/"), twins);
        assert_eq!(root.find("w/a.kt"), Some("w"));
    }
}
