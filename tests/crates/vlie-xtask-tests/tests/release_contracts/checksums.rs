// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::fs;
    use vlie_xtask_release::release::checksums::*;
    use vlie_xtask_release::release::platforms::PLATFORMS;

    fn archives(version: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for platform in &PLATFORMS {
            fs::write(dir.path().join(platform.archive(version)), platform.name).unwrap();
        }
        dir
    }

    #[test]
    fn a_changed_or_missing_file_fails_the_check() {
        let dir = archives("1.2.3");
        write(dir.path(), "1.2.3").unwrap();
        let archive = dir.path().join("vlie-1.2.3-win32-x64.zip");
        fs::write(&archive, "tampered").unwrap();
        assert!(check(dir.path()).is_err());
        assert!(check_file(dir.path(), "vlie-1.2.3-win32-x64.zip").is_err());
        check_file(dir.path(), "vlie-1.2.3-darwin-x64.tar.gz").unwrap();
        fs::remove_file(&archive).unwrap();
        assert!(check(dir.path()).is_err());
    }
}
