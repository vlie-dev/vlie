// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release packaging, publishing, version and PGO contracts.

use vlie_test_support as _;

#[path = "release_contracts/acceptance.rs"]
mod acceptance;
#[path = "release_contracts/archive.rs"]
mod archive;
#[path = "release_contracts/bolt.rs"]
mod bolt;
#[path = "release_contracts/bundle.rs"]
mod bundle;
#[path = "release_contracts/checksums.rs"]
mod checksums;
#[path = "release_contracts/cli.rs"]
mod cli;
#[path = "release_contracts/commands.rs"]
mod commands;
#[path = "release_contracts/compare.rs"]
mod compare;
#[path = "release_contracts/family.rs"]
mod family;
#[cfg(target_os = "linux")]
#[path = "release_contracts/first_use.rs"]
mod first_use;
#[path = "release_contracts/installer_smoke.rs"]
mod installer_smoke;
#[path = "release_contracts/linux.rs"]
mod linux;
#[path = "release_contracts/macos.rs"]
mod macos;
#[path = "release_contracts/notes.rs"]
mod notes;
#[path = "release_contracts/npm.rs"]
mod npm;
#[path = "release_contracts/pair.rs"]
mod pair;
#[path = "release_contracts/passes.rs"]
mod passes;
#[path = "release_contracts/pgo_train.rs"]
mod pgo_train;
#[path = "release_contracts/platforms.rs"]
mod platforms;
#[path = "release_contracts/ports.rs"]
mod ports;
#[path = "release_contracts/prepare.rs"]
mod prepare;
#[path = "release_contracts/profile.rs"]
mod profile;
#[path = "release_contracts/publish.rs"]
mod publish;
#[path = "release_contracts/readiness.rs"]
mod readiness;
#[path = "release_contracts/sbom.rs"]
mod sbom;
#[path = "release_contracts/server.rs"]
mod server;
#[path = "release_contracts/smoke.rs"]
mod smoke;
#[path = "release_contracts/sources.rs"]
mod sources;
#[path = "release_contracts/tools.rs"]
mod tools;
#[path = "release_contracts/version.rs"]
mod version;
#[path = "release_contracts/zip_archive.rs"]
mod zip_archive;
