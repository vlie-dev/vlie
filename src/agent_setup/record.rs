// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What `vlie agent` wrote into agent configuration files, so `uninstall`
//! reverses only its own writes (`REQ-6225`).

use std::collections::BTreeMap;
use std::path::Path;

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
    pub(super) fn path(env: &HostEnv) -> Option<std::path::PathBuf> {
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

    pub(super) fn load(env: &HostEnv) -> Result<Self, String> {
        let text = match Self::path(env).map(std::fs::read_to_string) {
            Some(Ok(text)) => Some(text),
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => None,
        };
        Self::parse(text.as_deref())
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
}
