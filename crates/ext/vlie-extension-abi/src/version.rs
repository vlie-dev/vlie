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

/// Whether `range` admits `host` or an earlier minor version in the same
/// major line whose stable script calls `host` still offers. The earlier
/// offers start at minor one for major zero and minor zero otherwise.
pub fn admits_script_api_for(range: &semver::VersionReq, host: &semver::Version) -> bool {
    let first_minor = u64::from(host.major == 0);
    range.matches(host)
        || (first_minor..host.minor)
            .any(|minor| range.matches(&semver::Version::new(host.major, minor, 0)))
}
