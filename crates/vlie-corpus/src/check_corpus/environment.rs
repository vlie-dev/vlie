// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which environment measured a project, so a comparison uses like with like.
//!
//! A machine's network egress and installed JDKs change the classpath a sync
//! resolves, so two machines can measure different projects. A baseline or run
//! artifact therefore records the [`Environment`] that wrote it, and a
//! comparison across environments reads as stale (`REQ-3761`). Unavailable
//! identity is unknown, and unknown never proves a match.

use std::hash::{BuildHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Bump when what an [`Environment`] means changes, so an older stamp reads as
/// a different environment rather than a matching one.
const VERSION: u32 = 1;

/// Names the machine id, in place of the persisted one. CI sets one value per
/// runner image, so ephemeral runners sharing an image compare as one
/// environment.
pub(crate) const MACHINE_ID_VARIABLE: &str = "VLIE_CORPUS_MACHINE_ID";

/// What measured a project: an opaque machine id and a toolchain fingerprint.
/// Neither holds a hostname, timestamp, credential or absolute path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Environment {
    pub(crate) version: u32,
    /// The machine, or the shared CI id.
    pub(crate) machine: String,
    /// The OS, architecture and JDK the harness runs with.
    pub(crate) toolchain: String,
}

/// How a recorded environment relates to the current one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Provenance {
    /// Both are known and equal.
    Same,
    /// The record is from another machine, toolchain or version.
    Different(String),
    /// The record or the current environment has no identity.
    Unknown(String),
}

impl Provenance {
    /// Whether a measurement on one side may be compared with the other.
    pub(crate) fn is_comparable(&self) -> bool {
        matches!(self, Self::Same)
    }

    /// Why the comparison is stale, or `None` when it is not.
    pub(crate) fn staleness(&self) -> Option<&str> {
        match self {
            Self::Same => None,
            Self::Different(why) | Self::Unknown(why) => Some(why),
        }
    }
}

impl Environment {
    /// The environment this process measures in, or `None` when no machine id
    /// can be read or created. Computed once per process.
    pub(crate) fn current() -> Option<&'static Self> {
        static CURRENT: OnceLock<Option<Environment>> = OnceLock::new();
        CURRENT
            .get_or_init(|| {
                let machine = std::env::var(MACHINE_ID_VARIABLE)
                    .ok()
                    .map(|id| id.trim().to_owned())
                    .filter(|id| !id.is_empty())
                    .or_else(persisted_machine_id)?;
                Some(Self {
                    version: VERSION,
                    machine,
                    toolchain: toolchain(),
                })
            })
            .as_ref()
    }

    /// How `recorded` relates to `current`.
    pub(crate) fn compare(recorded: Option<&Self>, current: Option<&Self>) -> Provenance {
        let (Some(recorded), Some(current)) = (recorded, current) else {
            let side = if recorded.is_none() {
                "the baseline records no environment"
            } else {
                "this machine has no environment identity"
            };
            return Provenance::Unknown(side.to_owned());
        };
        if recorded.version != current.version {
            Provenance::Different("it was recorded by another harness version".to_owned())
        } else if recorded.machine != current.machine {
            Provenance::Different("it was recorded on another machine".to_owned())
        } else if recorded.toolchain != current.toolchain {
            Provenance::Different("it was recorded with another toolchain".to_owned())
        } else {
            Provenance::Same
        }
    }

    /// A stable digest for keys, so an environment change is a cache miss.
    pub(crate) fn digest(&self) -> String {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.version.hash(&mut hasher);
        self.machine.hash(&mut hasher);
        self.toolchain.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }
}

/// A random id kept in the user's state directory, created on first use.
fn persisted_machine_id() -> Option<String> {
    let path = state_directory()?.join("vlie").join("corpus-machine-id");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let id = text.trim();
        if !id.is_empty() {
            return Some(id.to_owned());
        }
    }
    let id = random_id();
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(&path, format!("{id}\n")).ok()?;
    Some(id)
}

fn state_directory() -> Option<PathBuf> {
    let base = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    base("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| base("HOME").map(|home| PathBuf::from(home).join(".local").join("state")))
}

/// 128 bits from the standard library's randomly keyed hasher.
fn random_id() -> String {
    let state = std::collections::hash_map::RandomState::new();
    let word = |salt: u8| state.hash_one(salt);
    format!("{:016x}{:016x}", word(0), word(1))
}

/// The OS, architecture and `java -version` text. A JDK that cannot run
/// contributes `no-java`, which is a fact about the environment.
fn toolchain() -> String {
    let java = std::process::Command::new("java")
        .arg("-version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stderr).trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "no-java".to_owned());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    java.hash(&mut hasher);
    format!(
        "{}-{}-{:016x}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        hasher.finish()
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn env(machine: &str, toolchain: &str) -> Environment {
        Environment {
            version: VERSION,
            machine: machine.to_owned(),
            toolchain: toolchain.to_owned(),
        }
    }

    #[test]
    fn the_same_machine_and_toolchain_compare_as_the_same() {
        let a = env("m1", "jdk21");
        assert_eq!(
            Environment::compare(Some(&a), Some(&a.clone())),
            Provenance::Same
        );
    }

    #[test]
    fn another_machine_or_toolchain_reads_as_stale() {
        let here = env("m1", "jdk21");
        for other in [env("m2", "jdk21"), env("m1", "jdk17")] {
            let provenance = Environment::compare(Some(&other), Some(&here));
            assert!(
                matches!(provenance, Provenance::Different(_)),
                "{provenance:?}"
            );
            assert!(provenance.staleness().is_some());
        }
        let mut old = here.clone();
        old.version = 0;
        assert!(!Environment::compare(Some(&old), Some(&here)).is_comparable());
    }

    #[test]
    fn a_missing_identity_never_proves_a_match() {
        let a = env("m1", "jdk21");
        for (recorded, current) in [(None, Some(&a)), (Some(&a), None), (None, None)] {
            let provenance = Environment::compare(recorded, current);
            assert!(
                matches!(provenance, Provenance::Unknown(_)),
                "{provenance:?}"
            );
            assert!(!provenance.is_comparable());
        }
    }

    #[test]
    fn the_digest_follows_every_field() {
        let a = env("m1", "jdk21");
        assert_eq!(a.digest(), env("m1", "jdk21").digest());
        assert_ne!(a.digest(), env("m2", "jdk21").digest());
        assert_ne!(a.digest(), env("m1", "jdk17").digest());
    }

    #[test]
    fn a_random_id_is_32_hex_digits_and_differs_between_calls() {
        let (a, b) = (random_id(), random_id());
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
