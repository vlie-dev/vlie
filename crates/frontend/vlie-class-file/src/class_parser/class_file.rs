// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class file as bytes: the one guarded way into `cafebabe`, and the walks
//! of the constant pool it rests on.

use cafebabe::{ClassFile, ParseOptions};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use super::ParseError;

/// Reads the class file `bytes` with `cafebabe`, the one way the crate does.
///
/// Method code stays undecoded: javac's `ClassReader` reads none, and
/// `cafebabe` sizes a switch's table by a count the file states, which can ask
/// for gigabytes. The reader links constant pool entries by reference count
/// before it checks their kinds, so entries that name each other would leak.
/// It also recurses into annotation values and attributes, so unchecked
/// nesting can overflow the native stack and abort the process. The limits
/// walk checks both hazards before the reader starts.
pub fn read_class(bytes: &[u8]) -> Result<ClassFile<'_>, ParseError> {
    super::limits::check(bytes)?;
    let mut options = ParseOptions::default();
    options.parse_bytecode(false);
    cafebabe::parse_class_with_options(bytes, &options)
        .map_err(|e| ParseError::ParseFailed(e.to_string()))
}

pub(super) const LDC: u8 = 0x12;
pub(super) const LDC_W: u8 = 0x13;
pub(super) const ARETURN: u8 = 0xB0;

/// The text of each `CONSTANT_String` of the class file `bytes`, by its index,
/// decoded from modified UTF-8 (JVM Spec 4.4.7). A string with a lone
/// surrogate, which a Rust string can't hold, is left out.
pub(super) fn string_constants(bytes: &[u8]) -> FxHashMap<usize, SmolStr> {
    let mut texts = FxHashMap::default();
    let mut strings = Vec::new();
    let walked = ClassCursor::at_pool(bytes).pool(|entry| match (entry.tag, entry.body) {
        (1, body) => {
            texts.insert(entry.index, body);
        }
        (8, &[high, low]) => {
            strings.push((entry.index, usize::from(u16::from_be_bytes([high, low]))));
        }
        _ => {}
    });
    if walked.is_none() {
        return FxHashMap::default();
    }
    strings
        .into_iter()
        .filter_map(|(index, text)| {
            let text = cesu8::from_java_cesu8(texts.get(&text)?).ok()?;
            Some((index, SmolStr::new(text)))
        })
        .collect()
}

/// Follow the straight-line array initializer in the compiler's bundle.
/// Only integer pushes, array construction and string loads precede its
/// final return. An unresolved load or partial instruction invalidates
/// all the pairs, since continuing can shift values onto unrelated keys.
pub fn loaded_strings(bytes: &[u8], code: &[u8]) -> Option<Vec<SmolStr>> {
    // JVM Spec 4.7.3 bounds a single method's instructions.
    if code.len() > usize::from(u16::MAX) {
        return None;
    }
    let constants = string_constants(bytes);
    let mut loaded = Vec::new();
    let mut cur = ClassCursor { bytes: code, at: 0 };
    loop {
        let index = match cur.u1()? {
            LDC => u16::from(cur.u1()?),
            LDC_W => cur.u2()?,
            ARETURN if cur.at == code.len() && loaded.len().is_multiple_of(2) => {
                return Some(loaded);
            }
            // iconst, aastore and dup
            0x02..=0x08 | 0x53 | 0x59 => continue,
            0x10 => {
                // bipush
                cur.skip(1)?;
                continue;
            }
            0x11 | 0xBD => {
                // sipush or anewarray
                cur.skip(2)?;
                continue;
            }
            _ => return None,
        };
        loaded.push(constants.get(&usize::from(index))?.clone());
    }
}

/// Whether a `CONSTANT_Utf8` entry of the class file `bytes` isn't modified
/// UTF-8 as JVM Spec 4.4.7 defines it, which javac's strict validation
/// rejects: a zero byte, a byte from `0xF0`, or a multi-byte sequence cut
/// short or continued by a byte that isn't `10xxxxxx`. `None` when the
/// constant pool can't be walked.
pub fn invalid_utf8_in_pool(bytes: &[u8]) -> Option<bool> {
    let mut invalid = false;
    ClassCursor::at_pool(bytes).pool(|entry| {
        invalid |= entry.tag == 1 && !modified_utf8(entry.body);
    })?;
    Some(invalid)
}

/// A copy of the class file `bytes` whose `CONSTANT_Utf8` entries have each
/// byte of a malformed sequence replaced by `?`, which keeps every length
/// and offset; `None` when the constant pool can't be walked.
pub(super) fn lenient_utf8_pool(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = bytes.to_vec();
    ClassCursor::at_pool(bytes).pool(|entry| {
        if entry.tag != 1 {
            return;
        }
        let mut i = 0;
        while i < entry.body.len() {
            let width = utf8_width(&entry.body[i..]);
            if width == 0 {
                out[entry.at + i] = b'?';
                i += 1;
            } else {
                i += width;
            }
        }
    })?;
    Some(out)
}

/// The length of the modified UTF-8 sequence `s` starts with, or 0 when it
/// starts with a malformed one (JVM Spec 4.4.7).
fn utf8_width(s: &[u8]) -> usize {
    let continuation = |b: Option<&u8>| b.is_some_and(|b| b & 0xC0 == 0x80);
    let width = match s.first() {
        Some(0x01..=0x7F) => 1,
        Some(0xC0..=0xDF) => 2,
        Some(0xE0..=0xEF) => 3,
        _ => return 0,
    };
    if (1..width).all(|k| continuation(s.get(k))) {
        width
    } else {
        0
    }
}

/// Whether `s` is modified UTF-8 (JVM Spec 4.4.7).
pub(super) fn modified_utf8(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        let width = utf8_width(&s[i..]);
        if width == 0 {
            return false;
        }
        i += width;
    }
    true
}

/// One entry of a constant pool (JVM Spec 4.4).
pub(crate) struct PoolEntry<'a> {
    /// The entry's slot, counted from 1.
    pub(crate) index: usize,
    pub(crate) tag: u8,
    /// The offset of `body` in the class file.
    pub(crate) at: usize,
    /// What follows the tag, without the length of a `CONSTANT_Utf8`.
    pub(crate) body: &'a [u8],
}

/// A bounds-checked reader over class-file bytes, big-endian as the format is.
pub(crate) struct ClassCursor<'a> {
    bytes: &'a [u8],
    pub(super) at: usize,
}

impl<'a> ClassCursor<'a> {
    /// A cursor at the constant pool's count, past the magic number and the
    /// version.
    pub(crate) fn at_pool(bytes: &'a [u8]) -> Self {
        ClassCursor { bytes, at: 8 }
    }

    /// Reads the constant pool from its count, calling `entry` for each
    /// entry, and leaves the cursor past the pool, returning `constant_pool_count`.
    /// `None` when `constant_pool_count == 0`, at a tag JVM Spec 4.4 doesn't
    /// define, or where the bytes end.
    pub(crate) fn pool(&mut self, mut entry: impl FnMut(PoolEntry<'a>)) -> Option<u16> {
        let count_u16 = self.u2()?;
        if count_u16 == 0 {
            return None;
        }
        let count = usize::from(count_u16);
        let mut index = 1;
        while index < count {
            let tag = self.u1()?;
            // A long or a double takes two slots (JVM Spec 4.4.5).
            let (len, slots) = match tag {
                1 => (usize::from(self.u2()?), 1),
                3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => (4, 1),
                5 | 6 => (8, 2),
                7 | 8 | 16 | 19 | 20 => (2, 1),
                15 => (3, 1),
                _ => return None,
            };
            let at = self.at;
            let body = self.take(len)?;
            entry(PoolEntry {
                index,
                tag,
                at,
                body,
            });
            index += slots;
        }
        Some(count_u16)
    }

    pub(crate) fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(slice)
    }

    /// Advance past a length-delimited section and confine its reader to
    /// that section, even when a nested count is malformed.
    pub(super) fn section(&mut self, len: usize) -> Option<Self> {
        Some(Self {
            bytes: self.take(len)?,
            at: 0,
        })
    }

    pub(crate) fn skip(&mut self, len: usize) -> Option<()> {
        self.take(len).map(|_| ())
    }

    pub(crate) fn u1(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub(crate) fn u2(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    pub(crate) fn u4(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}
