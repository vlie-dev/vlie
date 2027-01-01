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
fn compatible_compares_with_the_declared_interface_version() {
    let declared = Version::new(API_VERSION.major, API_VERSION.minor, API_VERSION.patch);
    assert!(compatible(&declared));
    assert!(compatible(&Version::new(
        API_VERSION.major,
        API_VERSION.minor,
        API_VERSION.patch + 9
    )));
    let with_build = Version::parse(&format!("{API_VERSION}+meta")).expect("a version");
    assert!(compatible(&with_build));
    let prerelease = Version::parse(&format!("{API_VERSION}-alpha.1")).expect("a version");
    assert!(!compatible(&prerelease));
    let newer = Version::new(API_VERSION.major, API_VERSION.minor + 1, 0);
    assert!(!compatible(&newer));
    assert!(!compatible(&Version::new(API_VERSION.major + 1, 0, 0)));
    if API_VERSION.major > 0 {
        assert!(!compatible(&Version::new(API_VERSION.major - 1, 0, 0)));
    }
}
