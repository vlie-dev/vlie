// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which environment measured a project, so a comparison uses like with like.
//!
//! A machine's network egress and installed JDKs change the classpath a sync
//! resolves, so two machines can measure different projects. A baseline or run
//! artifact therefore records the [`Environment`] that wrote it, and a
//! comparison across environments reads as stale (`REQ-3761`). Unavailable
//! identity is unknown, and unknown never proves a match.

use std::ffi::{OsStr, OsString};
use std::hash::BuildHasher;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::Xxh3;

/// Bump when what an [`Environment`] means changes, so an older stamp reads as
/// a different environment rather than a matching one.
pub const VERSION: u32 = 1;

/// Names the machine id, in place of the persisted one. CI sets one value per
/// runner image, so ephemeral runners sharing an image compare as one
/// environment.
pub(crate) const MACHINE_ID_VARIABLE: &str = "VLIE_CORPUS_MACHINE_ID";

/// What measured a project: an opaque machine id and a toolchain fingerprint.
/// Neither holds a hostname, timestamp, credential or absolute path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub version: u32,
    /// The machine, or the shared CI id.
    pub machine: String,
    /// The OS, architecture and JDK the harness runs with.
    pub toolchain: String,
}

impl std::fmt::Display for Environment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "v{} machine {} ({})",
            self.version, self.machine, self.toolchain
        )
    }
}

/// How a recorded environment relates to the current one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provenance {
    /// Both are known and equal.
    Same,
    /// The record is from another machine, toolchain or version.
    Different(String),
    /// The record or the current environment has no identity.
    Unknown(String),
}

impl Provenance {
    /// Whether a measurement on one side may be compared with the other.
    pub fn is_comparable(&self) -> bool {
        matches!(self, Self::Same)
    }

    /// Why the comparison is stale, or `None` when it is not.
    pub fn staleness(&self) -> Option<&str> {
        match self {
            Self::Same => None,
            Self::Different(why) | Self::Unknown(why) => Some(why),
        }
    }
}

impl Environment {
    /// The environment this process measures in, or `None` when no machine id
    /// can be read or created. `root` is where the JDK discovery runs, as a
    /// sync's does.
    pub(crate) fn detect(root: &Path) -> Option<Self> {
        let variable = std::env::var(MACHINE_ID_VARIABLE).ok();
        let state = state_directory(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"));
        let machine = machine_id(variable.as_deref(), state.as_deref())?;
        let toolchain = toolchain(
            root,
            std::env::var_os("JAVA_HOME").as_deref(),
            std::env::var_os("PATH").as_deref(),
        );
        Some(Self {
            version: VERSION,
            machine,
            toolchain,
        })
    }

    /// How `recorded` relates to `current`.
    pub fn compare(recorded: Option<&Self>, current: Option<&Self>) -> Provenance {
        match (recorded, current) {
            (None, None) => Provenance::Unknown(
                "the baseline records no environment and this machine has no environment identity"
                    .to_owned(),
            ),
            (None, Some(current)) => Provenance::Unknown(format!(
                "the baseline records no environment; current is {current}"
            )),
            (Some(recorded), None) => Provenance::Unknown(format!(
                "this machine has no environment identity; recorded on {recorded}"
            )),
            (Some(recorded), Some(current)) => {
                let summary = match (
                    recorded.version != current.version,
                    recorded.machine != current.machine,
                    recorded.toolchain != current.toolchain,
                ) {
                    (false, false, false) => return Provenance::Same,
                    (true, false, false) => "harness version differs",
                    (false, true, false) => "machine differs",
                    (false, false, true) => "toolchain differs",
                    (true, true, false) => "harness version and machine differ",
                    (true, false, true) => "harness version and toolchain differ",
                    (false, true, true) => "machine and toolchain differ",
                    (true, true, true) => "harness version, machine and toolchain differ",
                };
                Provenance::Different(format!(
                    "{summary}: recorded on {recorded}, current is {current}"
                ))
            }
        }
    }

    /// A digest for keys, so an environment change is a cache miss. XXH3 over
    /// framed fields, because the digest is committed and must not depend on
    /// the Rust release.
    pub fn digest(&self) -> String {
        let mut hasher = Xxh3::new();
        frame(&mut hasher, &self.version.to_string());
        frame(&mut hasher, &self.machine);
        frame(&mut hasher, &self.toolchain);
        format!("{:016x}", hasher.digest())
    }
}

/// Writes `field` with its length, so adjacent fields cannot run together.
fn frame(hasher: &mut Xxh3, field: &str) {
    hasher.update(&(field.len() as u64).to_le_bytes());
    hasher.update(field.as_bytes());
}

/// The machine id: the variable when non-blank, else the one persisted in
/// `state`.
pub fn machine_id(variable: Option<&str>, state: Option<&Path>) -> Option<String> {
    match variable.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => Some(id.to_owned()),
        None => persisted_machine_id(&state?.join("vlie").join("corpus-machine-id")),
    }
}

/// The id in `file`, created on first use. Two first runs agree: the id is
/// written to a private file and linked into place, which fails if another
/// run linked first, and then both read that run's id. An unreadable file is
/// no identity and is never replaced.
pub fn persisted_machine_id(file: &Path) -> Option<String> {
    for _ in 0..3 {
        match std::fs::read_to_string(file) {
            Ok(text) => {
                let id = text.trim();
                return (!id.is_empty()).then(|| id.to_owned());
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        let directory = file.parent()?;
        std::fs::create_dir_all(directory).ok()?;
        let id = random_id();
        let private = directory.join(format!(".corpus-machine-id.{id}"));
        let written = std::fs::File::create_new(&private)
            .and_then(|mut f| f.write_all(format!("{id}\n").as_bytes()));
        let linked = written.and_then(|()| std::fs::hard_link(&private, file));
        let _ = std::fs::remove_file(&private);
        match linked {
            Ok(()) => return Some(id),
            // Another run linked first: read its id.
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

/// The directory `XDG_STATE_HOME` or `~/.local/state` names. A relative value
/// counts as unset, so the id never lands inside a checkout.
pub fn state_directory(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute =
        |value: Option<OsString>| value.map(PathBuf::from).filter(|path| path.is_absolute());
    absolute(xdg).or_else(|| absolute(home).map(|home| home.join(".local").join("state")))
}

/// 128 bits from the standard library's randomly keyed hasher.
fn random_id() -> String {
    let state = std::collections::hash_map::RandomState::new();
    let word = |salt: u8| state.hash_one(salt);
    format!("{:016x}{:016x}", word(0), word(1))
}

/// The OS, architecture and a digest of the `release` file of the JDK a sync
/// selects (`JAVA_HOME` with a javac, else the `java` on the path), which is
/// what the classpath a sync resolves depends on. No JDK, or one without a
/// readable `release` file, is a fact about the environment too.
pub fn toolchain(root: &Path, java_home: Option<&OsStr>, path: Option<&OsStr>) -> String {
    let jdk = match vlie_sync_dispatch::sync::selected_jdk_in(root, java_home, path) {
        None => "no-jdk".to_owned(),
        Some(home) => match std::fs::read_to_string(home.join("release")) {
            Ok(release) => {
                let mut hasher = Xxh3::new();
                frame(&mut hasher, &release);
                format!("{:016x}", hasher.digest())
            }
            Err(_) => "no-release".to_owned(),
        },
    };
    format!("{}-{}-{jdk}", std::env::consts::OS, std::env::consts::ARCH)
}
