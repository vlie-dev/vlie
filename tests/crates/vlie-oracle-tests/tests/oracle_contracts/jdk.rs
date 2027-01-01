// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_oracle::jdk::*;
    use std::fs;

    #[test]
    fn the_version_comes_from_javac_dash_version() {
        assert_eq!(
            parse_javac_version("javac 25.0.5\n").as_deref(),
            Some("25.0.5")
        );
        assert_eq!(
            parse_javac_version("Picked up JAVA_TOOL_OPTIONS: -Xmx1g\njavac 21.0.2\n").as_deref(),
            Some("21.0.2")
        );
        assert_eq!(parse_javac_version("openjdk 25.0.5\n"), None);
    }

    #[test]
    fn the_query_names_a_range_holding_the_pinned_version_alone() {
        let q = release_query("25.0.5", "mac", "aarch64").unwrap();
        assert!(q.contains("/version/%5B25.0.5%2C25.0.6%29?"), "{q}");
        assert!(
            q.contains("os=mac") && q.contains("architecture=aarch64"),
            "{q}"
        );
        assert!(next_patch("25").is_err());
    }

    #[test]
    fn the_package_is_the_pinned_releases_archive() {
        let body = r#"[
          {"release_name": "jdk-25.0.6+3", "binaries": [{"package":
            {"name": "x_25.0.6.tar.gz", "link": "https://a/6", "checksum": "6"}}]},
          {"release_name": "jdk-25.0.5+8", "binaries": [{"package":
            {"name": "OpenJDK25U-jdk_aarch64_mac_hotspot_25.0.5_8.tar.gz",
             "link": "https://a/5", "checksum": "5"}}]}
        ]"#;
        let p = pick_package(body, "25.0.5").unwrap();
        assert_eq!((p.link.as_str(), p.checksum.as_str()), ("https://a/5", "5"));
        assert!(pick_package("[]", "25.0.5").is_err());
    }

    #[test]
    fn the_home_is_where_bin_javac_is() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("jdk-25.0.5+8/Contents/Home");
        fs::create_dir_all(home.join("bin")).unwrap();
        fs::write(javac(&home), "").unwrap();
        assert_eq!(find_home(dir.path()).as_deref(), Some(home.as_path()));
    }

    /// A stored zip holding `jdk-x/bin/javac` and `jdk-x/bin/javac.exe`, each
    /// with the content `javac`.
    const JDK_ZIP: &[u8] = b"\
        PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00!\x00qv\x1bn\x05\x00\x00\x00\x05\
        \x00\x00\x00\x0f\x00\x00\x00jdk-x/bin/javacjavacPK\x03\x04\x14\x00\x00\x00\
        \x00\x00\x00\x00!\x00qv\x1bn\x05\x00\x00\x00\x05\x00\x00\x00\x13\x00\x00\
        \x00jdk-x/bin/javac.exejavacPK\x01\x02\x14\x03\x14\x00\x00\x00\x00\x00\x00\
        \x00!\x00qv\x1bn\x05\x00\x00\x00\x05\x00\x00\x00\x0f\x00\x00\x00\x00\x00\
        \x00\x00\x00\x00\x00\x00\x80\x01\x00\x00\x00\x00jdk-x/bin/javacPK\x01\x02\
        \x14\x03\x14\x00\x00\x00\x00\x00\x00\x00!\x00qv\x1bn\x05\x00\x00\x00\x05\
        \x00\x00\x00\x13\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x80\x012\x00\
        \x00\x00jdk-x/bin/javac.exePK\x05\x06\x00\x00\x00\x00\x02\x00\x02\x00~\x00\
        \x00\x00h\x00\x00\x00\x00\x00";

    #[test]
    fn a_zip_archive_unpacks_into_a_jdk_home() {
        let staging = tempfile::tempdir().unwrap();
        unpack("jdk-x.zip", JDK_ZIP, staging.path()).unwrap();

        let home = find_home(staging.path()).unwrap();
        assert_eq!(home, staging.path().join("jdk-x"));
        assert_eq!(fs::read(javac(&home)).unwrap(), b"javac");
    }

    #[test]
    fn a_tar_gz_archive_unpacks_into_a_jdk_home() {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut builder = tar::Builder::new(gzip);
        let mut header = tar::Header::new_gnu();
        header.set_size(5);
        header.set_mode(0o755);
        let entry = if cfg!(windows) {
            "jdk-x/bin/javac.exe"
        } else {
            "jdk-x/bin/javac"
        };
        builder
            .append_data(&mut header, entry, b"javac".as_slice())
            .unwrap();
        let archive = builder.into_inner().unwrap().finish().unwrap();

        let staging = tempfile::tempdir().unwrap();
        unpack("jdk-x.tar.gz", &archive, staging.path()).unwrap();

        let home = find_home(staging.path()).unwrap();
        assert_eq!(home, staging.path().join("jdk-x"));
        assert_eq!(fs::read(javac(&home)).unwrap(), b"javac");
    }

    #[test]
    fn the_pin_is_read_from_reference_toml() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("tests/oracle")).unwrap();
        fs::write(
            dir.path().join("tests/oracle/reference.toml"),
            "[javac]\nversion = \"25.0.5\"\n[javac.releases]\n26 = \"26.0.2.1\"\n\
             [kotlinc]\nversion = \"2.4.20\"\n",
        )
        .unwrap();
        assert_eq!(pinned_version(dir.path()).unwrap(), "25.0.5");
        assert_eq!(pins(dir.path()).unwrap().javac.releases["26"], "26.0.2.1");
    }
}
