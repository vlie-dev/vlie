// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The values only the semantic imports of `wit/vlie-ext.wit` carry.

use smol_str::SmolStr;

/// An opaque id by which the host names a syntax node to an extension. It
/// means something only to the host that gave it, during the call that
/// received it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

/// The coordinates of a library the project depends on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Dependency {
    pub group: SmolStr,
    pub artifact: SmolStr,
    pub version: SmolStr,
}
