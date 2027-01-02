// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use semver::Version;

use vlie_extension_abi::{API_VERSION, compatible};

#[test]
fn a_pack_of_this_major_version_and_no_newer_minor_is_compatible() {
    for minor in 0..=API_VERSION.minor {
        assert!(compatible(&Version::new(API_VERSION.major, minor, 9)));
    }
    let next_minor = Version::new(API_VERSION.major, API_VERSION.minor + 1, 0);
    assert!(!compatible(&next_minor));
    let release = Version::parse(&format!("{API_VERSION}+build.1")).unwrap();
    assert!(compatible(&release));
    let prerelease = Version::parse(&format!("{API_VERSION}-rc.1")).unwrap();
    assert!(!compatible(&prerelease));
    assert!(!compatible(&Version::new(API_VERSION.major + 1, 0, 0)));
    if API_VERSION.major > 0 {
        assert!(!compatible(&Version::new(
            API_VERSION.major - 1,
            API_VERSION.minor,
            0
        )));
    }
}

#[test]
fn abi_version_display_round_trips_unsigned_boundaries() {
    use vlie_extension_abi::{ApiVersion, SCRIPT_API_VERSION};
    assert_eq!(SCRIPT_API_VERSION.to_string(), "0.1.0");
    for major in [0, 1, u64::MAX] {
        for minor in [0, 1, u64::MAX] {
            for patch in [0, 1, u64::MAX] {
                let version = ApiVersion {
                    major,
                    minor,
                    patch,
                };
                assert_eq!(
                    Version::parse(&version.to_string()).unwrap(),
                    Version::new(major, minor, patch)
                );
            }
        }
    }
}

#[test]
fn abi_compatible_is_independent_of_patch_and_build_metadata() {
    let minor_cases = [
        (0, true),
        (API_VERSION.minor.saturating_sub(1), true),
        (API_VERSION.minor, true),
        (
            API_VERSION.minor.saturating_add(1),
            API_VERSION.minor == u64::MAX,
        ),
        (u64::MAX, API_VERSION.minor == u64::MAX),
    ];
    for major in [
        0,
        API_VERSION.major.saturating_sub(1),
        API_VERSION.major,
        API_VERSION.major.saturating_add(1),
        u64::MAX,
    ] {
        for (minor, minor_accepted) in minor_cases {
            for patch in [0, API_VERSION.patch, u64::MAX] {
                for suffix in ["", "+build.1", "-alpha", "-rc.1+build.1"] {
                    let pack = Version::parse(&format!("{major}.{minor}.{patch}{suffix}")).unwrap();
                    let expected =
                        major == API_VERSION.major && minor_accepted && !suffix.starts_with('-');
                    assert_eq!(compatible(&pack), expected, "{pack}");
                }
            }
        }
    }
}

#[test]
fn abi_script_api_ranges_include_only_offered_minor_versions() {
    use semver::VersionReq;
    use vlie_extension_abi::admits_script_api_for;

    for major in [0, 1, 2] {
        for minor in 1..=4 {
            let host = Version::new(major, minor, 0);
            for candidate in 0..=5 {
                let requested = VersionReq::parse(&format!("={major}.{candidate}.0")).unwrap();
                let first_minor = u64::from(major == 0);
                assert_eq!(
                    admits_script_api_for(&requested, &host),
                    (first_minor..=minor).contains(&candidate)
                );
            }
            for other_major in [major + 1, major + 2] {
                let requested = VersionReq::parse(&format!("={other_major}.0.0")).unwrap();
                assert!(!admits_script_api_for(&requested, &host));
            }
        }
    }
    let host = Version::new(1, 3, 5);
    for (range, accepted) in [
        ("=1.3.5", true),
        ("=1.3.4", false),
        ("=1.2.0", true),
        ("=1.2.1", false),
        ("^1.0.0", true),
        ("<1.0.0", false),
        (">=1.1.0, <1.3.0", true),
        ("=1.3.5-rc.1", false),
    ] {
        assert_eq!(
            admits_script_api_for(&VersionReq::parse(range).unwrap(), &host),
            accepted,
            "{range}"
        );
    }
}
