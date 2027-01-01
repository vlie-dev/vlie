// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::Value;

    use std::path::Path;
    use vlie_xtask_release::release::linux::*;

    fn needed(library: &str) -> String {
        format!(" 0x0000000000000001 (NEEDED)             Shared library: [{library}]\n")
    }

    #[test]
    fn a_binary_needs_only_what_the_packages_declare() {
        let known: String = LIBRARIES.iter().map(|name| needed(name)).collect();
        let dynamic = known + &needed("ld-linux-x86-64.so.2");
        let symbols =
            "  0x0010:   Name: GLIBC_2.35  Flags: none\n  Name: GLIBC_2.4  Name: GLIBC_2.2.5";
        check_dependencies(&dynamic, symbols).unwrap();
        check_dependencies("", "").unwrap();
        assert!(check_dependencies(&needed("libssl.so.3"), "").is_err());
        for newer in ["GLIBC_2.36", "GLIBC_2.35.1", "GLIBC_3.0", "GLIBC_2.100"] {
            assert!(check_dependencies("", newer).is_err(), "{newer}");
        }
    }

    #[test]
    fn the_configuration_declares_the_dependencies_and_the_files() {
        let text = nfpm_config("x64", "0.1.0-pre-alpha", Path::new("/stage")).unwrap();
        let config: Value = oneyaml::from_str(&text).unwrap();
        assert_eq!(config["arch"], "amd64");
        assert_eq!(config["version"], "0.1.0~pre.alpha");
        assert_eq!(
            config["overrides"]["deb"]["depends"][0],
            format!("libc6 (>= {GLIBC})")
        );
        assert_eq!(
            config["overrides"]["rpm"]["depends"][0],
            format!("glibc >= {GLIBC}")
        );
        let contents = config["contents"].as_array().unwrap();
        let targets = |packager: &str| {
            contents
                .iter()
                .filter(|entry| {
                    entry["packager"]
                        .as_str()
                        .is_none_or(|name| name == packager)
                })
                .map(|entry| entry["dst"].as_str().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets("deb"),
            [
                "/usr/bin/vlie",
                "/usr/bin/vlied",
                "/usr/share/doc/vlie/copyright",
                "/usr/share/doc/vlie/THIRD-PARTY-NOTICES.txt",
            ]
        );
        assert_eq!(
            targets("rpm"),
            [
                "/usr/bin/vlie",
                "/usr/bin/vlied",
                "/usr/share/licenses/vlie",
                "/usr/share/licenses/vlie/LICENSE",
                "/usr/share/licenses/vlie/THIRD-PARTY-NOTICES.txt",
            ]
        );
        assert!(nfpm_config("x86", "0.1.0", Path::new("/stage")).is_err());
    }

    #[test]
    fn each_image_is_pinned_by_its_digest() {
        for image in CURRENT.iter().chain(&OLDER) {
            let (name, digest) = image.split_once("@sha256:").unwrap();
            assert!(name.contains(':') && digest.len() == 64, "{image}");
        }
        assert_eq!(CURRENT.map(format_of), ["deb", "deb", "rpm"]);
        assert_eq!(OLDER.map(format_of), ["deb", "rpm"]);
    }
}
