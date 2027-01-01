// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How an operating system string travels in a call. Serde's own form of an
//! `OsString` differs between Unix and Windows, so a daemon on one couldn't read
//! a client on the other. Text travels as text, and only a value that isn't
//! Unicode keeps the form of its platform.

use std::ffi::{OsStr, OsString};

use serde::de::{Deserializer, Error as _};
use serde::ser::{SerializeSeq as _, Serializer};
use serde::{Deserialize, Serialize};

/// Platform-independent wire representation of an operating system string.
#[derive(Serialize, Deserialize)]
pub enum Text {
    /// Unicode text travels identically on every platform.
    Unicode(String),
    /// The bytes of a Unix string.
    Unix(Vec<u8>),
    /// The code units of a Windows string.
    Windows(Vec<u16>),
}

impl Text {
    /// Convert a native string to its canonical wire representation.
    pub fn of(value: &OsStr) -> Self {
        if let Some(text) = value.to_str() {
            return Self::Unicode(text.to_owned());
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            Self::Unix(value.as_bytes().to_vec())
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt as _;
            Self::Windows(value.encode_wide().collect())
        }
    }

    /// Decode to a string on the current platform.
    ///
    /// # Errors
    /// Refuses non-Unicode data from a different platform.
    pub fn into_string(self) -> Result<OsString, &'static str> {
        match self {
            Self::Unicode(text) => Ok(text.into()),
            #[cfg(unix)]
            Self::Unix(bytes) => Ok(std::os::unix::ffi::OsStringExt::from_vec(bytes)),
            #[cfg(windows)]
            Self::Windows(units) => Ok(std::os::windows::ffi::OsStringExt::from_wide(&units)),
            _ => Err("a string that is not Unicode, from another platform"),
        }
    }
}

/// One string.
pub mod one {
    use super::*;

    /// Serialize native strings in the daemon's canonical wire form.
    ///
    /// # Errors
    /// Returns any serializer error.
    pub fn serialize<S: Serializer>(value: &OsString, to: S) -> Result<S::Ok, S::Error> {
        Text::of(value).serialize(to)
    }

    /// Read the daemon's wire form into native strings.
    ///
    /// # Errors
    /// Returns any deserializer error or a platform mismatch.
    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<OsString, D::Error> {
        Text::deserialize(from)?
            .into_string()
            .map_err(D::Error::custom)
    }
}

/// A list of strings.
pub mod list {
    use super::*;

    /// Serialize native strings in the daemon's canonical wire form.
    ///
    /// # Errors
    /// Returns any serializer error.
    pub fn serialize<S: Serializer>(values: &[OsString], to: S) -> Result<S::Ok, S::Error> {
        let mut list = to.serialize_seq(Some(values.len()))?;
        for value in values {
            list.serialize_element(&Text::of(value))?;
        }
        list.end()
    }

    /// Read the daemon's wire form into native strings.
    ///
    /// # Errors
    /// Returns any deserializer error or a platform mismatch.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Vec<OsString>, D::Error> {
        Vec::<Text>::deserialize(from)?
            .into_iter()
            .map(|text| text.into_string().map_err(D::Error::custom))
            .collect()
    }
}

/// A list of names and values.
pub mod pairs {
    use super::*;

    /// Serialize native strings in the daemon's canonical wire form.
    ///
    /// # Errors
    /// Returns any serializer error.
    pub fn serialize<S: Serializer>(
        values: &[(OsString, OsString)],
        to: S,
    ) -> Result<S::Ok, S::Error> {
        let mut list = to.serialize_seq(Some(values.len()))?;
        for (name, value) in values {
            list.serialize_element(&(Text::of(name), Text::of(value)))?;
        }
        list.end()
    }

    /// Read the daemon's wire form into native strings.
    ///
    /// # Errors
    /// Returns any deserializer error or a platform mismatch.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Vec<(OsString, OsString)>, D::Error> {
        Vec::<(Text, Text)>::deserialize(from)?
            .into_iter()
            .map(|(name, value)| {
                let name = name.into_string().map_err(D::Error::custom)?;
                let value = value.into_string().map_err(D::Error::custom)?;
                Ok((name, value))
            })
            .collect()
    }
}
