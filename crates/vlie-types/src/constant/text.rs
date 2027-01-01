// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value of a constant string, in memory that its length doesn't bound.

use std::borrow::Cow;
use std::sync::Arc;

use vlie_salsa::JvmString;

/// The most UTF-16 units of a constant string that are kept. No class file
/// holds a constant of more than 65,535 bytes, so a longer value only leads
/// to an error or takes part in a comparison.
pub const MAX_KEPT_UNITS: usize = 1 << 20;

/// The characters that name a value to a person, and the units of a longer
/// value that are kept for them.
const START_CHARS: usize = 20;
const START_UNITS: usize = 2 * START_CHARS;

/// The value of a constant string. Its units are kept up to 2^20 of them. A
/// longer value is known by its length, its start and a fingerprint, so a
/// chain of constants that each double the one before takes no more memory
/// than its links.
///
/// Two values are equal when their units are. Longer ones compare by length
/// and fingerprint, as file contents do by their hash.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConstantString(Repr);

/// A value has one representation, so derived equality compares units.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Repr {
    Kept(JvmString),
    Long(Arc<Digest>),
}

impl ConstantString {
    /// The value's units, or `None` for a value too long to keep.
    pub fn text(&self) -> Option<&JvmString> {
        match &self.0 {
            Repr::Kept(text) => Some(text),
            Repr::Long(_) => None,
        }
    }

    /// The number of UTF-16 code units, as `String.length` counts it.
    pub fn utf16_len(&self) -> usize {
        match &self.0 {
            Repr::Kept(text) => text.utf16_len(),
            Repr::Long(digest) => digest.units,
        }
    }

    /// The value's first 20 characters, with U+FFFD for a lone surrogate.
    pub fn start(&self) -> String {
        let start = |text: Cow<'_, str>| text.chars().take(START_CHARS).collect();
        match &self.0 {
            Repr::Kept(text) => start(text.to_string_lossy()),
            Repr::Long(digest) => start(String::from_utf16_lossy(&digest.start).into()),
        }
    }

    /// `self` followed by `other`.
    pub fn concat(&self, other: &Self) -> Self {
        if let (Repr::Kept(left), Repr::Kept(right)) = (&self.0, &other.0)
            && left.utf16_len() + right.utf16_len() <= MAX_KEPT_UNITS
        {
            return Self(Repr::Kept(left.concat(right)));
        }
        Self(Repr::Long(Arc::new(self.digest().then(&other.digest()))))
    }

    fn digest(&self) -> Digest {
        match &self.0 {
            Repr::Kept(text) => Digest::of(text),
            Repr::Long(digest) => Digest::clone(digest),
        }
    }
}

impl<T: Into<JvmString>> From<T> for ConstantString {
    fn from(text: T) -> Self {
        let text = text.into();
        Self(if text.utf16_len() <= MAX_KEPT_UNITS {
            Repr::Kept(text)
        } else {
            Repr::Long(Arc::new(Digest::of(&text)))
        })
    }
}

/// The length and the start of a string and the values, at two fixed points
/// and modulo a prime, of the polynomial whose coefficients are its units.
/// The digest of two strings joined follows from theirs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Digest {
    units: usize,
    start: Box<[u16]>,
    values: [u64; 2],
}

/// The Mersenne prime 2^61 - 1.
const PRIME: u64 = (1 << 61) - 1;

/// Two arbitrary points below [`PRIME`].
const POINTS: [u64; 2] = [0x1357_9bdf_0246_8ace, 0x0fed_cba9_8765_4321];

/// `a * b + c` modulo [`PRIME`], for `a` and `b` below it.
fn multiply_add(a: u64, b: u64, c: u64) -> u64 {
    let value = u128::from(a) * u128::from(b) + u128::from(c);
    // 2^61 is 1 modulo the prime, so the bits above it are added to those
    // below. Both parts fit: the value is below 2^123.
    ((value as u64 & PRIME) + (value >> 61) as u64) % PRIME
}

/// `base` to the power `exponent` modulo [`PRIME`].
fn power(mut base: u64, mut exponent: usize) -> u64 {
    let mut result = 1;
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = multiply_add(result, base, 0);
        }
        base = multiply_add(base, base, 0);
        exponent >>= 1;
    }
    result
}

impl Digest {
    fn of(text: &JvmString) -> Self {
        let units = text.to_units();
        Self {
            units: units.len(),
            start: units.iter().take(START_UNITS).copied().collect(),
            values: POINTS.map(|point| {
                units.iter().fold(0, |value, &unit| {
                    multiply_add(value, point, u64::from(unit))
                })
            }),
        }
    }

    fn then(&self, other: &Self) -> Self {
        let mut values = other.values;
        for ((value, left), point) in values.iter_mut().zip(self.values).zip(POINTS) {
            *value = multiply_add(left, power(point, other.units), *value);
        }
        let start = self.start.iter().chain(&other.start);
        Self {
            // A length past `usize` belongs to no string that can exist.
            units: self.units.saturating_add(other.units),
            start: start.take(START_UNITS).copied().collect(),
            values,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doubled(text: &str, times: usize) -> ConstantString {
        (0..times).fold(text.into(), |text: ConstantString, _| text.concat(&text))
    }

    /// Thirty constants that each double the one before would take 16
    /// gigabytes.
    #[test]
    fn a_long_string_keeps_its_length_and_no_text() {
        let kept = doubled("0123456789abcdef", 16);
        assert_eq!(kept.utf16_len(), MAX_KEPT_UNITS);
        assert!(kept.text().is_some());
        let long = doubled("0123456789abcdef", 30);
        assert_eq!(long.utf16_len(), 16 << 30);
        assert_eq!(long.text(), None);
        assert_eq!(long.start(), "0123456789abcdef0123");
    }

    /// The value decides, however it was put together.
    #[test]
    fn long_strings_are_equal_when_their_units_are() {
        let whole: ConstantString = "ab".repeat(MAX_KEPT_UNITS).into();
        assert_eq!(doubled("ab", 20), whole);
        assert_eq!(doubled("abab", 19), whole);
        let first: ConstantString = "a".into();
        let shifted: ConstantString = format!("{}b", "ba".repeat(MAX_KEPT_UNITS - 1)).into();
        assert_eq!(first.concat(&shifted), whole);

        assert_ne!(doubled("ba", 20), whole);
        assert_ne!(doubled("ab", 21), whole);
        let end = |text: &str| doubled("ab", 20).concat(&text.into());
        assert_ne!(end("a"), end("b"));
        assert_ne!(end("\0"), end("\0\0"));
        assert_eq!(end(""), whole);
    }

    /// A surrogate pair that two constants share is one character, as in
    /// the string that holds both.
    #[test]
    fn a_pair_split_between_long_strings_joins() {
        let high = JvmString::from_units(&[0xD83D]);
        let low = JvmString::from_units(&[0xDE00]);
        let body = "x".repeat(MAX_KEPT_UNITS);
        let joined = ConstantString::from(body.as_str())
            .concat(&high.clone().into())
            .concat(&low.clone().into());
        assert_eq!(joined, ConstantString::from(format!("{body}\u{1F600}")));
        let split = ConstantString::from(high).concat(&ConstantString::from(low).concat(&joined));
        assert_eq!(
            split,
            ConstantString::from(format!("\u{1F600}{body}\u{1F600}"))
        );
        assert!(split.start().starts_with("\u{1F600}x"));
    }
}
