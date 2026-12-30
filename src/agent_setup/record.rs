// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What `vlie agent` wrote into agent configuration files, so `uninstall`
//! reverses only its own writes (`REQ-6225`).

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;

use super::agents::HostEnv;
use super::agents::UserPathKind;
use super::skills::sha256_hex;

const SCHEMA_VERSION: u32 = 1;

/// Where the record lives, in the user's configuration directory.
const LOCATION: UserPathKind = UserPathKind::XdgOrAppData {
    unix: "vlie/agent-setup.json",
    windows: "vlie/agent-setup.json",
};

/// What the record knows about one configuration file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ConfigRecord {
    /// Digest of the file before Vlie added its entry, `None` when Vlie
    /// created the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original: Option<String>,
    /// Digest of the file as Vlie last wrote it.
    written: String,
    /// Digest of the `.bak` backup, when Vlie created it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup: Option<String>,
}

/// The record file's content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Records {
    schema_version: u32,
    configs: BTreeMap<String, ConfigRecord>,
}

impl Default for Records {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            configs: BTreeMap::new(),
        }
    }
}

/// A loaded record file alongside its resolved path and raw text.
pub(super) struct LoadedRecords {
    pub path: Option<PathBuf>,
    pub text: Option<String>,
    pub records: Records,
}

/// How `uninstall` leaves one configuration file.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Removal {
    /// The file's text afterwards, `None` to delete it.
    pub after: Option<String>,
    /// Delete the `.bak` backup, which Vlie created.
    pub drop_backup: bool,
    /// Back the file up first, as any rewrite of the user's content does.
    pub back_up: bool,
}

impl Records {
    /// The record's path, `None` without a home directory.
    pub(super) fn path(env: &HostEnv) -> Option<PathBuf> {
        LOCATION.resolve(env)
    }

    /// Reads the record file's text, `None` being no record yet.
    pub(super) fn parse(text: Option<&str>) -> Result<Self, String> {
        let Some(text) = text else {
            return Ok(Self::default());
        };
        let records: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if records.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "unsupported schema version {}",
                records.schema_version
            ));
        }
        Ok(records)
    }

    /// The record file's text, `None` when there is nothing to record.
    pub(super) fn render(&self) -> Option<String> {
        if self.configs.is_empty() {
            return None;
        }
        let mut text = serde_json::to_string_pretty(self).expect("invariant: records serialize");
        text.push('\n');
        Some(text)
    }

    /// Records that `path` went from `before` to `after`. `had_entry` says
    /// that `before` already had a `vlie` entry, and `backed_up` that the
    /// write created the backup of `before`.
    ///
    /// Only an unbroken chain of Vlie's writes, started by adding the entry,
    /// is kept.
    pub(super) fn wrote(
        &mut self,
        path: &Path,
        before: Option<&str>,
        after: &str,
        had_entry: bool,
        backed_up: bool,
    ) {
        let key = path.to_string_lossy().into_owned();
        let previous = self.configs.remove(&key);
        let before_digest = before.map(digest);
        let backup = before_digest.clone().filter(|_| backed_up);
        let record = if had_entry {
            previous
                .filter(|record| Some(&record.written) == before_digest.as_ref())
                .map(|record| ConfigRecord {
                    written: digest(after),
                    backup: record.backup.or(backup),
                    original: record.original,
                })
        } else {
            Some(ConfigRecord {
                original: before_digest,
                written: digest(after),
                backup,
            })
        };
        if let Some(record) = record {
            self.configs.insert(key, record);
        }
    }

    /// Whether setup added an entry to this file.
    pub(super) fn contains(&self, path: &Path) -> bool {
        self.configs.contains_key(path.to_string_lossy().as_ref())
    }

    pub(super) fn matches(&self, path: &Path, text: Option<&str>) -> bool {
        self.configs
            .get(path.to_string_lossy().as_ref())
            .is_some_and(|record| text.is_some_and(|text| record.written == digest(text)))
    }

    pub(super) fn load_with_text(env: &HostEnv) -> Result<LoadedRecords, String> {
        let path = Self::path(env);
        let text = match &path {
            Some(path) => match std::fs::read_to_string(path) {
                Ok(text) => Some(text),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            },
            None => None,
        };
        let records = Self::parse(text.as_deref()).map_err(|error| {
            let display_path = path.as_deref().unwrap_or(Path::new(""));
            format!("{}: {error}", display_path.display())
        })?;
        Ok(LoadedRecords {
            path,
            text,
            records,
        })
    }

    pub(super) fn load(env: &HostEnv) -> Result<Self, String> {
        Self::load_with_text(env).map(|loaded| loaded.records)
    }

    /// Drops what is known about `path`.
    pub(super) fn forget(&mut self, path: &Path) {
        self.configs.remove(path.to_string_lossy().as_ref());
    }

    /// Decides how to remove the entry from `path`, which holds `current`;
    /// `removed` is `current` without the entry and `backup` the text of the
    /// `.bak` file.
    pub(super) fn removal(
        &self,
        path: &Path,
        current: &str,
        removed: String,
        backup: Option<&str>,
    ) -> Removal {
        let record = self
            .configs
            .get(path.to_string_lossy().as_ref())
            .filter(|record| record.written == digest(current));
        let Some(record) = record else {
            return Removal {
                after: Some(removed),
                drop_backup: false,
                back_up: true,
            };
        };
        let backup_digest = backup.map(digest);
        let drop_backup = record.backup.is_some() && record.backup == backup_digest;
        let after = match &record.original {
            None => None,
            Some(original) if *original == digest(&removed) => Some(removed),
            Some(original) if Some(original) == backup_digest.as_ref() => backup.map(str::to_owned),
            Some(_) => {
                return Removal {
                    after: Some(removed),
                    drop_backup: false,
                    back_up: true,
                };
            }
        };
        Removal {
            after,
            drop_backup,
            back_up: false,
        }
    }
}

fn digest(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "/h/mcp.json";

    fn removal(records: &Records, current: &str, backup: Option<&str>) -> Removal {
        records.removal(Path::new(PATH), current, "removed".to_owned(), backup)
    }

    #[test]
    fn only_an_unbroken_chain_of_writes_is_reversed() {
        let mut records = Records::default();
        records.wrote(Path::new(PATH), None, "one", false, false);
        records.wrote(Path::new(PATH), Some("one"), "two", true, true);

        let chained = removal(&records, "two", Some("one"));
        assert_eq!(chained.after, None);
        assert!(chained.drop_backup);
        // Edited since, so only the entry goes.
        assert_eq!(
            removal(&records, "edited", None).after.as_deref(),
            Some("removed")
        );

        records.wrote(Path::new(PATH), Some("edited"), "three", true, false);
        assert_eq!(records.render(), None);
    }

    #[test]
    fn an_entry_the_user_added_is_never_recorded_or_its_backup_dropped() {
        let mut records = Records::default();
        records.wrote(Path::new(PATH), Some("manual"), "refreshed", true, true);

        let manual = removal(&records, "refreshed", Some("manual"));

        assert_eq!(manual.after.as_deref(), Some("removed"));
        assert!(!manual.drop_backup);
    }

    #[test]
    fn parse_rejects_malformed_json_and_unsupported_schema_version() {
        assert_eq!(Records::parse(None).unwrap(), Records::default());
        assert!(Records::parse(Some("{not json")).is_err());
        let bad_version = r#"{"schema_version": 99, "configs": {}}"#;
        let err = Records::parse(Some(bad_version)).unwrap_err();
        assert!(err.contains("99"), "unexpected error: {err}");
    }

    #[test]
    fn removal_restores_from_backup_and_falls_back_when_original_unrecoverable() {
        let mut records = Records::default();
        records.wrote(Path::new(PATH), Some("orig-bytes"), "patched", false, true);

        // When unpatched text differs from original, restore from matching `.bak`.
        let restored = removal(&records, "patched", Some("orig-bytes"));
        assert_eq!(restored.after.as_deref(), Some("orig-bytes"));
        assert!(restored.drop_backup);
        assert!(!restored.back_up);

        // When neither unpatched text nor `.bak` matches original, keep only entry removal + backup.
        let fallback = removal(&records, "patched", None);
        assert_eq!(fallback.after.as_deref(), Some("removed"));
        assert!(!fallback.drop_backup);
        assert!(fallback.back_up);
    }

    #[test]
    fn load_missing_and_malformed_record_includes_path() {
        let dir = tempfile::tempdir().unwrap();
        let env = HostEnv::new(
            crate::agent_setup::agents::TargetOs::Linux,
            dir.path(),
            Vec::new(),
        );
        assert_eq!(Records::load(&env).unwrap(), Records::default());

        let record_path = Records::path(&env).unwrap();
        std::fs::create_dir_all(record_path.parent().unwrap()).unwrap();
        std::fs::write(&record_path, "{broken").unwrap();
        let err = Records::load(&env).unwrap_err();
        assert!(
            err.contains(&record_path.display().to_string()),
            "expected path in error: {err}"
        );
    }

    #[test]
    fn records_render_and_parse_roundtrip_property() {
        let mut state: u64 = 0x1234_2744_ABCD;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            state
        };
        for case in 0..20 {
            let mut records = Records::default();
            let count = 1 + (next() as usize % 5);
            for i in 0..count {
                let path = PathBuf::from(format!("/tmp/case-{case}/cfg-{i}.json"));
                let has_before = (next() & 1) == 0;
                let backed_up = has_before && (next() & 1) == 0;
                let before = has_before.then(|| format!("before-{case}-{i}"));
                let after = format!("after-{case}-{i}");
                records.wrote(&path, before.as_deref(), &after, false, backed_up);
            }
            let rendered = records.render().expect("non-empty records render");
            let parsed = Records::parse(Some(&rendered)).unwrap();
            assert_eq!(parsed, records, "case {case}");
        }
    }
}
