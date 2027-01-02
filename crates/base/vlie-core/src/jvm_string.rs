// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value of a JVM string: a sequence of UTF-16 code units in which a
//! surrogate may stand alone (JLS 3.10.5, JVMS 4.4.7), which a Rust string
//! can't hold.

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use smol_str::SmolStr;

/// A JVM string value. Two values are equal when their code units are.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct JvmString(Repr);

/// Well-formed UTF-16 is always `Text`, so derived equality compares units.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Repr {
    Text(SmolStr),
    Units(Arc<[u16]>),
}

impl JvmString {
    /// The string those UTF-16 code units spell.
    pub fn from_units(units: &[u16]) -> Self {
        match String::from_utf16(units) {
            Ok(text) => Self(Repr::Text(text.into())),
            Err(_) => Self(Repr::Units(units.into())),
        }
    }

    /// The text, or `None` when a surrogate stands alone.
    pub fn as_str(&self) -> Option<&str> {
        match &self.0 {
            Repr::Text(text) => Some(text),
            Repr::Units(_) => None,
        }
    }

    /// The text to show a person, with U+FFFD for each lone surrogate.
    pub fn to_string_lossy(&self) -> Cow<'_, str> {
        match &self.0 {
            Repr::Text(text) => Cow::Borrowed(text),
            Repr::Units(units) => Cow::Owned(String::from_utf16_lossy(units)),
        }
    }

    /// The UTF-16 code units.
    pub fn to_units(&self) -> Vec<u16> {
        match &self.0 {
            Repr::Text(text) => text.encode_utf16().collect(),
            Repr::Units(units) => units.to_vec(),
        }
    }

    /// The number of UTF-16 code units, as `String.length` counts it.
    pub fn utf16_len(&self) -> usize {
        match &self.0 {
            Repr::Text(text) => text.encode_utf16().count(),
            Repr::Units(units) => units.len(),
        }
    }

    /// `self` followed by `other`; a high surrogate that ends the one pairs
    /// with a low surrogate that starts the other.
    pub fn concat(&self, other: &Self) -> Self {
        if let (Repr::Text(a), Repr::Text(b)) = (&self.0, &other.0) {
            return Self(Repr::Text(smol_str::format_smolstr!("{a}{b}")));
        }
        let mut units = self.to_units();
        units.extend(other.to_units());
        Self::from_units(&units)
    }

    /// The modified UTF-8 a class file stores (JVMS 4.4.7): U+0000 takes two
    /// bytes and each surrogate, paired or not, three.
    pub fn to_modified_utf8(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for unit in self.to_units() {
            let low = |shift: u16| 0x80 | ((unit >> shift) & 0x3F) as u8;
            match unit {
                0x01..=0x7F => out.push(unit as u8),
                0 | 0x80..=0x7FF => out.extend([0xC0 | (unit >> 6) as u8, low(0)]),
                _ => out.extend([0xE0 | (unit >> 12) as u8, low(6), low(0)]),
            }
        }
        out
    }
}

impl From<&str> for JvmString {
    fn from(text: &str) -> Self {
        Self(Repr::Text(text.into()))
    }
}

impl From<String> for JvmString {
    fn from(text: String) -> Self {
        Self(Repr::Text(text.into()))
    }
}

impl From<SmolStr> for JvmString {
    fn from(text: SmolStr) -> Self {
        Self(Repr::Text(text))
    }
}

impl fmt::Debug for JvmString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let units = match &self.0 {
            Repr::Text(text) => return fmt::Debug::fmt(text.as_str(), f),
            Repr::Units(units) => units,
        };
        f.write_str("\"")?;
        for decoded in char::decode_utf16(units.iter().copied()) {
            match decoded {
                // A Rust string shows a single quote as it is.
                Ok('\'') => f.write_str("'")?,
                Ok(c) => write!(f, "{}", c.escape_debug())?,
                Err(lone) => write!(f, "\\u{{{:x}}}", lone.unpaired_surrogate())?,
            }
        }
        f.write_str("\"")
    }
}
