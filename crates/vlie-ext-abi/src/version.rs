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

impl ApiVersion {
    /// Whether this interface version is compatible with `built_for`, the
    /// version an extension was built for: exactly when both have the same
    /// major version (REQ-1432), whatever their minor versions.
    ///
    /// This compares two versions and doesn't decide what a release loads.
    /// A release may offer more than one major version (REQ-0804), and a
    /// Starlark extension is loaded by its manifest's `api` range, which
    /// can also demand a minimum minor version.
    pub const fn supports(self, built_for: ApiVersion) -> bool {
        self.major == built_for.major
    }
}

impl std::fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::ApiVersion;

    #[test]
    fn a_version_is_compatible_with_its_own_major_version_only() {
        let version = |major, minor, patch| ApiVersion {
            major,
            minor,
            patch,
        };
        let interface = version(2, 3, 1);
        for (built_for, compatible) in [
            (version(2, 3, 1), true),
            (version(2, 0, 0), true),
            (version(2, 3, 9), true),
            (version(2, 9, 0), true),
            (version(1, 3, 1), false),
            (version(3, 0, 0), false),
        ] {
            assert_eq!(
                interface.supports(built_for),
                compatible,
                "interface {interface}, extension built for {built_for}"
            );
        }
    }
}
