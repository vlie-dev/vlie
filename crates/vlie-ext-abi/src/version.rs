// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The extension interface's semantic version and its compatibility rule.

/// A semantic version of the extension interface.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ApiVersion {
    /// Raised for a new major interface, which may remove or rename parts.
    /// Versions with different majors are incompatible.
    pub major: u64,
    /// Raised by a change that only adds to the interface.
    pub minor: u64,
    /// Raised by a change that leaves the interface's shape alone.
    pub patch: u64,
}

/// The extension interface version this Vlie declares. A minor version adds
/// a field, a kind or a constructor; a major one may remove or rename one.
pub const API_VERSION: ApiVersion = ApiVersion {
    major: 2,
    minor: 0,
    patch: 0,
};

/// The version of the objects and calls a script's host gives it, apart
/// from [`API_VERSION`], which governs the declarations plugins read too.
/// While its major is 0, a minor version may change any call marked
/// experimental.
pub const SCRIPT_API_VERSION: ApiVersion = ApiVersion {
    major: 0,
    minor: 1,
    patch: 0,
};

impl std::fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Whether a pack built for version `pack` of the extension interface is
/// accepted (REQ-1432): exactly when its major version is [`API_VERSION`]'s,
/// its minor version is not newer, and it carries no pre-release identifier.
/// A newer minor version may use a part this interface lacks, and pre-release
/// versions precede a stable interface. The patch version and build metadata
/// do not change the shape, so they do not count.
pub fn compatible(pack: &semver::Version) -> bool {
    accepts(API_VERSION, pack)
}

/// [`compatible`] for any interface version.
fn accepts(interface: ApiVersion, pack: &semver::Version) -> bool {
    pack.pre.is_empty() && pack.major == interface.major && pack.minor <= interface.minor
}

#[cfg(test)]
mod tests {
    use semver::Version;

    use super::{API_VERSION, ApiVersion, accepts, compatible};

    #[test]
    fn a_pack_of_this_major_version_and_no_newer_minor_is_compatible() {
        let interface = ApiVersion {
            major: 2,
            minor: 3,
            patch: 1,
        };
        for (pack, accepted) in [
            ("2.3.1", true),
            ("2.3.0", true),
            ("2.0.0", true),
            ("2.2.9", true),
            ("2.3.9", true),
            ("2.3.1+build.1", true),
            ("2.3.1-rc.1", false),
            ("2.0.0-alpha.1", false),
            ("2.4.0", false),
            ("1.3.1", false),
            ("3.0.0", false),
        ] {
            let pack = Version::parse(pack).expect("a version");
            assert_eq!(
                accepts(interface, &pack),
                accepted,
                "interface {interface}, pack built for {pack}"
            );
        }
        let zero = ApiVersion {
            major: 0,
            minor: 1,
            patch: 0,
        };
        assert!(accepts(zero, &Version::new(0, 0, 0)));
        assert!(accepts(zero, &Version::new(0, 1, 9)));
        assert!(!accepts(zero, &Version::new(0, 2, 0)));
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
}
