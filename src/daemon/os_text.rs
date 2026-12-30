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

#[derive(Serialize, Deserialize)]
enum Text {
    Unicode(String),
    /// The bytes of a Unix string.
    Unix(Vec<u8>),
    /// The code units of a Windows string.
    Windows(Vec<u16>),
}

impl Text {
    fn of(value: &OsStr) -> Self {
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

    fn into_string(self) -> Result<OsString, &'static str> {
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
pub(super) mod one {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(value: &OsString, to: S) -> Result<S::Ok, S::Error> {
        Text::of(value).serialize(to)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<OsString, D::Error> {
        Text::deserialize(from)?
            .into_string()
            .map_err(D::Error::custom)
    }
}

/// A list of strings.
pub(super) mod list {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(values: &[OsString], to: S) -> Result<S::Ok, S::Error> {
        let mut list = to.serialize_seq(Some(values.len()))?;
        for value in values {
            list.serialize_element(&Text::of(value))?;
        }
        list.end()
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Vec<OsString>, D::Error> {
        Vec::<Text>::deserialize(from)?
            .into_iter()
            .map(|text| text.into_string().map_err(D::Error::custom))
            .collect()
    }
}

/// A list of names and values.
pub(super) mod pairs {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(
        values: &[(OsString, OsString)],
        to: S,
    ) -> Result<S::Ok, S::Error> {
        let mut list = to.serialize_seq(Some(values.len()))?;
        for (name, value) in values {
            list.serialize_element(&(Text::of(name), Text::of(value)))?;
        }
        list.end()
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Strings {
        #[serde(with = "one")]
        one: OsString,
        #[serde(with = "list")]
        list: Vec<OsString>,
        #[serde(with = "pairs")]
        pairs: Vec<(OsString, OsString)>,
    }

    fn round_trip(value: OsString) {
        let strings = Strings {
            one: value.clone(),
            list: vec![value.clone()],
            pairs: vec![(value.clone(), value)],
        };
        let bytes = postcard::to_allocvec(&strings).unwrap();
        assert_eq!(postcard::from_bytes::<Strings>(&bytes).unwrap(), strings);
    }

    /// REQ-6222: Unicode has one form on the wire, whatever the platform: the
    /// first variant, a length and UTF-8 bytes.
    #[test]
    fn unicode_travels_as_text_on_every_platform() {
        let wire = [0, 2, 0xc3, 0xa9];
        let bytes = postcard::to_allocvec(&Text::of(OsStr::new("é"))).unwrap();
        assert_eq!(bytes, wire);
        let read: Text = postcard::from_bytes(&wire).unwrap();
        assert_eq!(read.into_string().unwrap(), "é");
        round_trip("é".into());
    }

    /// REQ-6222: a string that isn't Unicode keeps its bytes or code units
    /// between peers of one platform, and the other kind refuses it.
    #[test]
    fn what_is_not_unicode_stays_on_its_platform() {
        #[cfg(unix)]
        let (native, foreign) = (
            std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xff]),
            Text::Windows(vec![0xd800]),
        );
        #[cfg(windows)]
        let (native, foreign) = (
            std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xd800]),
            Text::Unix(vec![0xff]),
        );
        round_trip(native);
        assert!(foreign.into_string().is_err());
    }

    proptest! {
        #[test]
        fn os_text_round_trips_unicode_and_platform_strings(
            unicode in ".*",
            raw_bytes in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            round_trip(OsString::from(unicode));
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStringExt as _;
                round_trip(OsString::from_vec(raw_bytes));
            }
            #[cfg(windows)]
            {
                use std::os::windows::ffi::OsStringExt as _;
                let units: Vec<u16> = raw_bytes.into_iter().map(u16::from).collect();
                round_trip(OsString::from_wide(&units));
            }
        }
    }
}
