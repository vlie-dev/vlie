// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::pgo::bolt::*;
    use std::fs;

    #[test]
    fn every_profile_of_a_run_is_merged() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["profile.fdata.12", "profile.fdata", "merged.fdata", "vlied"] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        assert_eq!(
            written_profiles(dir.path()).unwrap(),
            ["profile.fdata", "profile.fdata.12"].map(|name| dir.path().join(name))
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_engine_is_replaced_whole_and_keeps_its_permissions() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = tempfile::tempdir().unwrap();
        let [engine, link, before, optimized] =
            ["vlied", "link", "before", "optimized"].map(|name| dir.path().join(name));
        fs::write(&engine, "old").unwrap();
        fs::set_permissions(&engine, fs::Permissions::from_mode(0o750)).unwrap();
        symlink("vlied", &link).unwrap();
        // A second name of the old file, which a copy into it would change.
        fs::hard_link(&engine, &before).unwrap();
        fs::write(&optimized, "new").unwrap();
        let files = || fs::read_dir(dir.path()).unwrap().count();

        assert!(replace(&engine, &dir.path().join("missing")).is_err());
        assert_eq!(fs::read_to_string(&engine).unwrap(), "old");
        assert_eq!(files(), 4, "a failure leaves no copy");

        replace(&link, &optimized).unwrap();
        assert_eq!(fs::read_to_string(&engine).unwrap(), "new");
        assert_eq!(fs::read_to_string(&before).unwrap(), "old");
        assert!(link.is_symlink());
        let mode = fs::metadata(&engine).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);
        assert_eq!(files(), 4);
    }

    #[test]
    fn an_elf_file_is_known_by_its_first_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vlied");
        for (bytes, expected) in [
            (&b"\x7fELF\x02"[..], true),
            (b"\x7fEL", false),
            (b"\xcf\xfa\xed\xfe", false),
        ] {
            fs::write(&file, bytes).unwrap();
            assert_eq!(is_elf(&file).unwrap(), expected);
        }
    }
}
