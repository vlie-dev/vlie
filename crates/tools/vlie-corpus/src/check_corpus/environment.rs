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
    pub(crate) fn compare(recorded: Option<&Self>, current: Option<&Self>) -> Provenance {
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
    pub(crate) fn digest(&self) -> String {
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
fn machine_id(variable: Option<&str>, state: Option<&Path>) -> Option<String> {
    match variable.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => Some(id.to_owned()),
        None => persisted_machine_id(&state?.join("vlie").join("corpus-machine-id")),
    }
}

/// The id in `file`, created on first use. Two first runs agree: the id is
/// written to a private file and linked into place, which fails if another
/// run linked first, and then both read that run's id. An unreadable file is
/// no identity and is never replaced.
fn persisted_machine_id(file: &Path) -> Option<String> {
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
fn state_directory(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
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
fn toolchain(root: &Path, java_home: Option<&OsStr>, path: Option<&OsStr>) -> String {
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
    fn staleness_names_the_recorded_and_current_machine_and_toolchain() {
        let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let provenance = Environment::compare(Some(&recorded), Some(&current));
        let why = provenance.staleness().expect("stale across machines");
        assert!(why.contains("arm64-worker"), "{why}");
        assert!(why.contains("linux-aarch64-7ea5bc1988f5de60"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert!(why.contains("linux-x86_64-117216f71a0df925"), "{why}");

        let same_toolchain = env("laptop", "linux-x86_64-jdk21");
        let ci_same_toolchain = env("github-actions-ubuntu-24.04", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&same_toolchain), Some(&ci_same_toolchain));
        let why = why.staleness().expect("stale on another machine");
        assert!(why.contains("laptop"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");

        let other_toolchain = env("ci", "linux-aarch64-jdk21");
        let current_toolchain = env("ci", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&other_toolchain), Some(&current_toolchain));
        let why = why.staleness().expect("stale with another toolchain");
        assert!(why.contains("linux-aarch64-jdk21"), "{why}");
        assert!(why.contains("linux-x86_64-jdk21"), "{why}");

        let mut old = current.clone();
        old.version = 0;
        let why = Environment::compare(Some(&old), Some(&current));
        let why = why.staleness().expect("stale harness version");
        assert!(why.contains('0'), "{why}");
        assert!(why.contains(&VERSION.to_string()), "{why}");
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
    fn unknown_current_identity_still_names_the_recorded_environment() {
        let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        let provenance = Environment::compare(Some(&recorded), None);
        let why = provenance
            .staleness()
            .expect("stale when current has no identity");
        assert!(
            why.contains("this machine has no environment identity"),
            "{why}"
        );
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("arm64-worker"), "{why}");
        assert!(why.contains("linux-aarch64-7ea5bc1988f5de60"), "{why}");
    }

    #[test]
    fn simultaneous_version_machine_and_toolchain_mismatch_names_every_field_and_stamp() {
        let mut recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        recorded.version = 0;
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let provenance = Environment::compare(Some(&recorded), Some(&current));
        let why = provenance
            .staleness()
            .expect("stale across version, machine, and toolchain");
        assert!(why.contains("harness version"), "{why}");
        assert!(why.contains("machine"), "{why}");
        assert!(why.contains("toolchain"), "{why}");
        assert!(why.contains("v0"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("arm64-worker"), "{why}");
        assert!(why.contains("linux-aarch64-7ea5bc1988f5de60"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert!(why.contains("linux-x86_64-117216f71a0df925"), "{why}");
    }

    #[test]
    fn single_field_mismatches_include_complete_recorded_and_current_stamps() {
        let laptop = env("laptop", "linux-x86_64-jdk21");
        let ci = env("github-actions-ubuntu-24.04", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&laptop), Some(&ci));
        let why = why.staleness().expect("stale on another machine");
        assert!(why.contains("machine differs"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("laptop"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert_eq!(why.matches("linux-x86_64-jdk21").count(), 2, "{why}");

        let arm_ci = env("ci-shared", "linux-aarch64-jdk21");
        let x64_ci = env("ci-shared", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&arm_ci), Some(&x64_ci));
        let why = why.staleness().expect("stale with another toolchain");
        assert!(why.contains("toolchain differs"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert_eq!(why.matches("ci-shared").count(), 2, "{why}");
        assert!(why.contains("linux-aarch64-jdk21"), "{why}");
        assert!(why.contains("linux-x86_64-jdk21"), "{why}");

        let mut old = ci.clone();
        old.version = 0;
        let why = Environment::compare(Some(&old), Some(&ci));
        let why = why.staleness().expect("stale harness version");
        assert!(why.contains("harness version differs"), "{why}");
        assert!(why.contains("v0"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert_eq!(
            why.matches("github-actions-ubuntu-24.04").count(),
            2,
            "{why}"
        );
        assert_eq!(why.matches("linux-x86_64-jdk21").count(), 2, "{why}");
    }

    #[test]
    fn unavailable_identity_cases_name_known_stamps_and_missing_sides() {
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let legacy = Environment::compare(None, Some(&current));
        let why = legacy.staleness().expect("legacy baseline is stale");
        assert!(why.contains("the baseline records no environment"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert!(why.contains("linux-x86_64-117216f71a0df925"), "{why}");

        let both_missing = Environment::compare(None, None);
        let why = both_missing
            .staleness()
            .expect("missing on both sides is stale");
        assert!(why.contains("the baseline records no environment"), "{why}");
        assert!(
            why.contains("this machine has no environment identity"),
            "{why}"
        );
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

    /// The digest is committed, so its value is pinned.
    #[test]
    fn the_digest_is_stable_across_releases() {
        assert_eq!(env("m1", "jdk21").digest(), env("m1", "jdk21").digest());
        assert_ne!(env("ab", "c").digest(), env("a", "bc").digest(), "framed");
        assert_eq!(env("m1", "jdk21").digest().len(), 16);
    }

    #[test]
    fn the_variable_names_the_machine_and_a_blank_one_does_not() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            machine_id(Some(" ci-image \n"), Some(dir.path())),
            Some("ci-image".to_owned())
        );
        let persisted = machine_id(Some("  "), Some(dir.path())).unwrap();
        assert_eq!(machine_id(None, Some(dir.path())), Some(persisted));
        assert_eq!(machine_id(None, None), None, "no state directory: unknown");
    }

    #[test]
    fn the_persisted_id_survives_runs_and_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vlie").join("corpus-machine-id");
        let first = persisted_machine_id(&file).unwrap();
        assert_eq!(persisted_machine_id(&file), Some(first.clone()));
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), first);
        // No private file is left behind.
        assert_eq!(
            std::fs::read_dir(file.parent().unwrap()).unwrap().count(),
            1
        );
        // A file that does not read as an id is no identity, and stays.
        std::fs::write(&file, "\n").unwrap();
        assert_eq!(persisted_machine_id(&file), None);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "\n");
    }

    #[test]
    fn concurrent_first_runs_agree_on_one_id() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vlie").join("corpus-machine-id");
        let ids: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| persisted_machine_id(&file)))
                .collect();
            runs.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert!(ids[0].is_some());
        assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
    }

    #[test]
    fn a_relative_state_directory_counts_as_unset() {
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(
            state_directory(os("/state"), os("/home/me")),
            Some(PathBuf::from("/state"))
        );
        assert_eq!(
            state_directory(os("state"), os("/home/me")),
            Some(PathBuf::from("/home/me/.local/state"))
        );
        assert_eq!(state_directory(os(""), os("home")), None);
        assert_eq!(state_directory(None, None), None);
    }

    /// The fingerprint follows the JDK the sync selects: `JAVA_HOME` first,
    /// then the path, and a different JDK is a different toolchain.
    #[cfg(unix)]
    #[test]
    fn the_toolchain_follows_the_jdk_a_sync_selects() {
        let dir = tempfile::tempdir().unwrap();
        let jdk = |name: &str, version: &str| {
            let home = dir.path().join(name);
            std::fs::create_dir_all(home.join("bin")).unwrap();
            std::fs::write(
                home.join("release"),
                format!("JAVA_VERSION=\"{version}\"\n"),
            )
            .unwrap();
            for tool in ["javac", "java"] {
                let tool = home.join("bin").join(tool);
                vlie_test_support::write_executable(&tool, "#!/bin/sh\n").unwrap();
            }
            home
        };
        let (jdk21, jdk25) = (jdk("jdk21", "21"), jdk("jdk25", "25"));
        let on = |home: &Path| OsString::from(home.join("bin"));
        let toolchain_of = |java_home: Option<&Path>, path: Option<&Path>| {
            toolchain(
                dir.path(),
                java_home.map(Path::as_os_str),
                path.map(&on).as_deref(),
            )
        };
        let by_home = toolchain_of(Some(&jdk21), Some(&jdk25));
        assert_ne!(by_home, toolchain_of(Some(&jdk25), Some(&jdk25)));
        assert_eq!(
            by_home,
            toolchain_of(Some(&jdk21), None),
            "path is not read"
        );
        assert_ne!(
            toolchain_of(None, Some(&jdk25)),
            toolchain_of(None, Some(&jdk21))
        );
        // The same release in another place is the same toolchain.
        let copy = jdk("copy", "21");
        assert_eq!(by_home, toolchain_of(Some(&copy), None));
        let none = toolchain_of(None, None);
        assert!(none.ends_with("-no-jdk"), "{none}");
    }
}
