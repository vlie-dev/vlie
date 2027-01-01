// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_oracle::kotlinc::*;
    use std::path::Path;
    use vlie_oracle::jdk::staging_of;

    #[test]
    fn each_patch_release_stages_beside_its_own_home() {
        let staging = |version| staging_of(&cached_home(version), version);
        assert_eq!(
            staging("2.4.21"),
            cached_home("2.4.21").with_file_name("2.4.21.partial")
        );
        assert_ne!(staging("2.4.21"), staging("2.4.20"));
        let jdk = |version| staging_of(&Path::new("/jdk").join(version), version);
        assert_eq!(jdk("27.0.1.1"), Path::new("/jdk/27.0.1.1.partial"));
    }

    #[test]
    fn the_version_comes_from_build_txt() {
        assert_eq!(parse_build("2.4.21\n"), "2.4.21");
        assert_eq!(parse_build("2.5.0-release-301\n"), "2.5.0");
        assert_eq!(parse_build("2.5.0-RC2\n"), "2.5.0-RC2");
    }
}
