// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use std::path::Path;
    use vlie_xtask::ci::coverage::export::*;

    #[test]
    fn instantiations_are_one_function_and_other_files_are_left_out() {
        let region =
            |line: u64, count: u64, kind: u64| json!([line, 1, line, 9, count, 0, 0, kind]);
        let function = |file: &str, count: u64| {
            json!({"count": count, "filenames": [file],
                   "regions": [region(3, count, CODE), region(4, 0, CODE), region(5, 1, 2)]})
        };
        let export = json!({"data": [{"functions": [
            function("/repo/src/a.rs", 0),
            function("/repo/src/a.rs", 7),
            function("/registry/dep.rs", 1),
        ]}]});
        let lcov = "SF:/repo/src/a.rs\nDA:3,7\nDA:4,0\nend_of_record\n\
                    SF:/registry/dep.rs\nDA:1,1\nend_of_record\n";
        let files = read(Path::new("/repo"), export.to_string().as_bytes(), lcov).expect("files");
        assert_eq!(files.keys().collect::<Vec<_>>(), ["src/a.rs"]);
        let figures = files["src/a.rs"].figures();
        assert_eq!((figures.lines.covered, figures.lines.total), (1, 2));
        assert_eq!((figures.regions.covered, figures.regions.total), (1, 2));
        assert_eq!((figures.functions.covered, figures.functions.total), (1, 1));
    }

    #[test]
    fn a_broken_export_is_refused() {
        let root = Path::new("/repo");
        assert!(read(root, b"not JSON", "").is_err());
        let broken = "SF:/repo/src/a.rs\nDA:3\n";
        assert!(read(root, br#"{"data": []}"#, broken).is_err());
    }
}

#[test]
fn malformed_counts_and_regions_cannot_become_coverage_hits() {
    use serde_json::json;
    use std::path::Path;
    use vlie_xtask::ci::coverage::export::read;
    let root = Path::new("/repo");
    let empty = br#"{"data": []}"#;
    for invalid in ["DA:3,abc", "DA:3,-1", "DA:0,1"] {
        assert!(read(root, empty, &format!("SF:/repo/src/a.rs\n{invalid}\n")).is_err());
    }
    let files = read(
        root,
        empty,
        "SF:/repo/src/a.rs\nDA:3,000\nDA:4,1\nSF:/outside/dep.rs\nDA:bad\n",
    )
    .unwrap();
    assert_eq!(
        files["src/a.rs"]
            .lines
            .hit
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [4]
    );
    for region in [
        [1, 1, 1, 9, 1, 1, 0, 0],
        [2, 1, 1, 9, 1, 0, 0, 0],
        [0, 1, 1, 9, 1, 0, 0, 0],
    ] {
        let export = json!({"data":[{"functions":[{"count":1,"filenames":["src/a.rs"],"regions":[region]}]}]});
        assert!(read(root, export.to_string().as_bytes(), "").is_err());
    }
}
