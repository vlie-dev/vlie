// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use std::path::PathBuf;

use tempfile::TempDir;
#[cfg(unix)]
use vlie_ipc::Endpoint;

/// A directory that holds sockets: private to the user, with a short path.
#[cfg(unix)]
pub(super) fn private_directory() -> TempDir {
    use std::os::unix::fs::PermissionsExt as _;

    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap()
}

/// A directory for the files of an endpoint, whose own rules make them private.
#[cfg(not(unix))]
pub(super) fn private_directory() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// Where the socket of `endpoint` is: beside its lock, under the same name.
#[cfg(unix)]
pub(super) fn socket_of(endpoint: &Endpoint) -> PathBuf {
    endpoint.lock_path().with_extension("sock")
}
