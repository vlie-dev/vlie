// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::build::*;


    #[test]
    fn build_phase_line_formats_skipped_and_fallback_outcomes() {
        assert_eq!(
            build_phase_line(&BuildPhase::Skipped("no annotation processor")),
            "Maven build phase: skipped, no annotation processor"
        );
        assert_eq!(
            build_phase_line(&BuildPhase::Ran {
                goal: "test-compile",
                failed: true,
                fallback: Some(true),
                seconds: 12.34,
            }),
            "Maven build phase: ran test-compile (failed) then compile (succeeded), 12.3 s"
        );
    }

    #[cfg(unix)]
    #[test]
    fn newest_modified_does_not_recurse_on_cyclic_directory_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("src");
        let linked_target = dir.path().join("external");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&linked_target).unwrap();
        std::fs::write(sub.join("A.java"), "class A {}").unwrap();
        std::os::unix::fs::symlink(&sub, sub.join("loop")).unwrap();
        std::os::unix::fs::symlink(&linked_target, sub.join("linked")).unwrap();

        let before = newest_modified(&sub).unwrap();
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let ext_file = linked_target.join("B.java");
        std::fs::write(&ext_file, "class B {}").unwrap();
        let f = std::fs::File::options()
            .write(true)
            .open(&ext_file)
            .unwrap();
        f.set_modified(future).unwrap();

        let after = newest_modified(&sub).unwrap();
        assert!(
            after > before,
            "non-cyclic symlinked source directory must still be walked: before={before:?} after={after:?}"
        );
    }
}
