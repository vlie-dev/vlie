// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What `vlie agent` wrote into agent configuration files, so `uninstall`
//! reverses only its own writes (`REQ-6225`).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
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
pub struct Records {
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
pub struct LoadedRecords {
    /// Physical record path, when the host has a configuration directory.
    pub path: Option<PathBuf>,
    /// Raw file text used to verify a subsequent atomic update.
    pub text: Option<String>,
    /// Parsed configuration records.
    pub records: Records,
}

/// How `uninstall` leaves one configuration file.
#[derive(Debug, PartialEq, Eq)]
pub struct Removal {
    /// The file's text afterwards, `None` to delete it.
    pub after: Option<String>,
    /// Delete the `.bak` backup, which Vlie created.
    pub drop_backup: bool,
    /// Back the file up first, as any rewrite of the user's content does.
    pub back_up: bool,
}

impl Records {
    /// The record's path, `None` without a home directory.
    pub fn path(env: &HostEnv) -> Option<PathBuf> {
        LOCATION.resolve(env)
    }

    /// Reads the record file's text, `None` being no record yet.
    ///
    /// # Errors
    /// Returns the JSON decoding error or an unsupported schema version.
    pub fn parse(text: Option<&str>) -> Result<Self, String> {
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
    ///
    /// # Panics
    /// Panics if serialization of the record fails, an invariant for the
    /// record's string and integer fields.
    pub fn render(&self) -> Option<String> {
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
    pub fn wrote(
        &mut self,
        path: &Path,
        before: Option<&str>,
        after: &str,
        had_entry: bool,
        backed_up: bool,
    ) {
        let key = path_key(path).into_owned();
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
    pub fn contains(&self, path: &Path) -> bool {
        self.configs.contains_key(path_key(path).as_ref())
    }

    /// Whether the current bytes match the version Vlie last wrote.
    pub fn matches(&self, path: &Path, text: Option<&str>) -> bool {
        self.configs
            .get(path_key(path).as_ref())
            .is_some_and(|record| text.is_some_and(|text| record.written == digest(text)))
    }

    /// Load the record and capture the exact text for an atomic rewrite.
    ///
    /// # Errors
    /// Returns the path and read or parse error.
    pub fn load_with_text(env: &HostEnv) -> Result<LoadedRecords, String> {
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

    /// Read the setup records from the host configuration directory.
    ///
    /// # Errors
    /// Returns the path and read or parse error.
    pub fn load(env: &HostEnv) -> Result<Self, String> {
        Self::load_with_text(env).map(|loaded| loaded.records)
    }

    /// Drops what is known about `path`.
    pub fn forget(&mut self, path: &Path) {
        self.configs.remove(path_key(path).as_ref());
    }

    /// Decides how to remove the entry from `path`, which holds `current`;
    /// `removed` is `current` without the entry and `backup` the text of the
    /// `.bak` file.
    pub fn removal(
        &self,
        path: &Path,
        current: &str,
        removed: String,
        backup: Option<&str>,
    ) -> Removal {
        let record = self
            .configs
            .get(path_key(path).as_ref())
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

// Keep ordinary UTF-8 keys compatible with existing records. A NUL-prefixed
// native key cannot collide with an actual filesystem path. A replacement
// character in an older record is ambiguous because it might have been
// produced by a lossy conversion; do not allow it to claim a different file.
fn path_key(path: &Path) -> Cow<'_, str> {
    if let Some(text) = path.to_str()
        && !text.contains(['\0', '\u{fffd}'])
    {
        return Cow::Borrowed(text);
    }

    #[cfg(unix)]
    let encoded = {
        use std::os::unix::ffi::OsStrExt as _;
        let mut encoded = String::from("\0unix:");
        for byte in path.as_os_str().as_bytes() {
            write!(encoded, "{byte:02x}").expect("invariant: writing to String succeeds");
        }
        encoded
    };
    #[cfg(windows)]
    let encoded = {
        use std::os::windows::ffi::OsStrExt as _;
        let mut encoded = String::from("\0windows:");
        for unit in path.as_os_str().encode_wide() {
            write!(encoded, "{unit:04x}").expect("invariant: writing to String succeeds");
        }
        encoded
    };
    #[cfg(not(any(unix, windows)))]
    let encoded = {
        let mut encoded = String::from("\0native:");
        for byte in path.as_os_str().as_encoded_bytes() {
            write!(encoded, "{byte:02x}").expect("invariant: writing to String succeeds");
        }
        encoded
    };
    Cow::Owned(encoded)
}
