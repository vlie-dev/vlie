// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Download-failure schema stored in `.vlie/project.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Why a download failed, the most telling first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadFailureKind {
    /// The proxy refused the request, or couldn't be reached.
    Proxy,
    /// The repository refused the credentials.
    Credentials,
    /// The server's certificate isn't trusted.
    Certificate,
    /// The repository doesn't have the artifact.
    NotFound,
    /// The host couldn't be reached.
    Unreachable,
    /// The sync ran offline and the local caches don't have the artifact.
    Offline,
}

/// A download a build tool couldn't make (REQ-1140). Neither `detail` nor
/// `host` holds a credential.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadFailure {
    /// Why it failed.
    pub kind: DownloadFailureKind,
    /// The host the download was from, when the report names it.
    pub host: Option<String>,
    /// The settings file that decides how the build tool reaches it.
    pub settings: Option<PathBuf>,
    /// The line of the build tool's output that names the failure.
    pub detail: String,
    /// Whether the sync already ran offline.
    pub offline: bool,
}

impl std::fmt::Display for DownloadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = self.host.as_deref().unwrap_or("the repository");
        let file = self.settings.as_deref().map_or_else(
            || "the build tool's settings".to_owned(),
            |path| path.display().to_string(),
        );
        match self.kind {
            DownloadFailureKind::Proxy => write!(
                f,
                "download from {host} failed at the proxy; check the proxy settings in {file}"
            ),
            DownloadFailureKind::Credentials => write!(
                f,
                "download from {host} failed: the credentials were refused; check the \
                 credentials for that repository in {file}"
            ),
            DownloadFailureKind::Certificate => write!(
                f,
                "download from {host} failed: its certificate isn't trusted; add its \
                 certificate authority to the trust store that {file} names"
            ),
            DownloadFailureKind::NotFound => write!(
                f,
                "download from {host} failed: the artifact was not found; check the \
                 repositories and mirrors in {file}"
            ),
            DownloadFailureKind::Unreachable => {
                write!(
                    f,
                    "network required but unavailable: {host} couldn't be reached; "
                )?;
                f.write_str(if self.offline {
                    "build the project once with its own build tool so its dependencies are cached"
                } else {
                    "run `vlie sync --offline` to resolve from the local caches, or build the \
                     project once with its own build tool so its dependencies are cached"
                })?;
                write!(f, ", or check {file}")
            }
            DownloadFailureKind::Offline => write!(
                f,
                "download from {host} not attempted: the build ran offline and the local caches \
                 lack the artifact; {}, or check {file}",
                if self.offline {
                    "build the project once online with its own build tool"
                } else {
                    "turn the build tool's offline mode off"
                }
            ),
        }?;
        write!(f, ": {}", self.detail)
    }
}

/// Format a slice of download failures as newline-separated diagnostics.
#[must_use]
pub fn listed(failures: &[DownloadFailure]) -> String {
    let lines: Vec<String> = failures.iter().map(ToString::to_string).collect();
    lines.join("\n")
}
