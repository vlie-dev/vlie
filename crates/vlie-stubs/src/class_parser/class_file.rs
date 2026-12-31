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
/// for gigabytes. Two kinds of class file are refused before `cafebabe` reads
/// them. It links constant pool entries by reference count before it checks
/// their kinds, so entries that name each other would leak, and only the kinds
/// JVM Spec 4.4 allows can't. It recurses into annotation values and
/// attributes as deep as the file says, so past [`MAX_NESTING`] the native
/// stack overflows and the process aborts.
pub(crate) fn read_class(bytes: &[u8]) -> Result<ClassFile<'_>, ParseError> {
    if let Some(index) = pool_reference_of_wrong_kind(bytes) {
        return Err(ParseError::ParseFailed(format!(
            "constant pool entry {index} refers to an entry of the wrong kind"
        )));
    }
    if AttributeWalk::deepest(bytes) > MAX_NESTING {
        return Err(ParseError::ParseFailed(format!(
            "annotation values or attributes nest more than {MAX_NESTING} deep"
        )));
    }
    let mut options = ParseOptions::default();
    options.parse_bytecode(false);
    cafebabe::parse_class_with_options(bytes, &options)
        .map_err(|e| ParseError::ParseFailed(e.to_string()))
}

/// The deepest that annotation values may nest in one another, and attributes
/// in one another. An annotation inside an annotation takes two levels and one
/// in an array three, while a method's code and a record's components, the
/// only attributes that hold others, take two.
const MAX_NESTING: usize = 64;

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

/// The string constants `code` loads with `ldc` and `ldc_w`, in order, of the
/// class file `bytes`. The walk ends at a switch, which the code read this way
/// has none of.
pub(crate) fn loaded_strings(bytes: &[u8], code: &[u8]) -> Vec<SmolStr> {
    let constants = string_constants(bytes);
    let mut loaded = Vec::new();
    let mut at = 0;
    while let Some(&opcode) = code.get(at) {
        let operands = code.get(at + 1..).unwrap_or_default();
        let index = match (opcode, operands) {
            (LDC, &[index, ..]) => Some(u16::from(index)),
            (LDC_W, &[high, low, ..]) => Some(u16::from_be_bytes([high, low])),
            _ => None,
        };
        loaded.extend(index.and_then(|index| constants.get(&usize::from(index)).cloned()));
        // The instruction's length (JVM Spec 6.5).
        at += match opcode {
            0xAA | 0xAB => break,
            0x10 | LDC | 0x15..=0x19 | 0x36..=0x3A | 0xA9 | 0xBC => 2,
            0x11 | LDC_W | 0x14 | 0x84 | 0x99..=0xA8 | 0xB2..=0xB8 | 0xBB | 0xBD => 3,
            0xC0 | 0xC1 | 0xC6 | 0xC7 => 3,
            0xC5 => 4,
            0xB9 | 0xBA | 0xC8 | 0xC9 => 5,
            // `wide iinc` is the longer form of `wide`.
            0xC4 if operands.first() == Some(&0x84) => 6,
            0xC4 => 4,
            _ => 1,
        };
    }
    loaded
}

/// Whether a `CONSTANT_Utf8` entry of the class file `bytes` isn't modified
/// UTF-8 as JVM Spec 4.4.7 defines it, which javac's strict validation
/// rejects: a zero byte, a byte from `0xF0`, or a multi-byte sequence cut
/// short or continued by a byte that isn't `10xxxxxx`. `None` when the
/// constant pool can't be walked.
pub(super) fn invalid_utf8_in_pool(bytes: &[u8]) -> Option<bool> {
    let mut invalid = false;
    ClassCursor::at_pool(bytes).pool(|entry| {
        invalid |= entry.tag == 1 && !modified_utf8(entry.body);
    })?;
    Some(invalid)
}

/// An attribute whose bytes nest: JVM Spec 4.7.3, 4.7.30, 4.7.16 to 4.7.22.
#[derive(Copy, Clone)]
enum Nesting {
    Code,
    Record,
    Annotations,
    ParameterAnnotations,
    TypeAnnotations,
    AnnotationDefault,
}

impl Nesting {
    fn of(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"Code" => Self::Code,
            b"Record" => Self::Record,
            b"RuntimeVisibleAnnotations" | b"RuntimeInvisibleAnnotations" => Self::Annotations,
            b"RuntimeVisibleParameterAnnotations" | b"RuntimeInvisibleParameterAnnotations" => {
                Self::ParameterAnnotations
            }
            b"RuntimeVisibleTypeAnnotations" | b"RuntimeInvisibleTypeAnnotations" => {
                Self::TypeAnnotations
            }
            b"AnnotationDefault" => Self::AnnotationDefault,
            _ => return None,
        })
    }
}

/// What is left of an attribute table, or of a record's components, each of
/// which has an attribute table.
enum Pending {
    Attributes(u16),
    Components(u16),
}

/// A walk of the attributes of a class file in the order `cafebabe` reads
/// them, on an explicit stack, which measures how deep they nest.
///
/// Each step returns `None` where the walk ends early: past [`MAX_NESTING`],
/// or where the file is malformed, which ends `cafebabe`'s reading too. What
/// `deepest` holds then counts either way.
struct AttributeWalk<'a> {
    cursor: ClassCursor<'a>,
    /// The attributes that nest, by the constant pool index of their name.
    names: FxHashMap<u16, Nesting>,
    deepest: usize,
}

impl<'a> AttributeWalk<'a> {
    /// The deepest nesting in the class file `bytes`, or the first past
    /// [`MAX_NESTING`].
    fn deepest(bytes: &'a [u8]) -> usize {
        let mut walk = Self {
            cursor: ClassCursor::at_pool(bytes),
            names: FxHashMap::default(),
            deepest: 0,
        };
        let _ = walk.class();
        walk.deepest
    }

    fn reach(&mut self, nesting: usize) -> Option<()> {
        self.deepest = self.deepest.max(nesting);
        (nesting <= MAX_NESTING).then_some(())
    }

    fn class(&mut self) -> Option<()> {
        let names = &mut self.names;
        self.cursor.pool(|entry| {
            if entry.tag == 1
                && let Some(nesting) = Nesting::of(entry.body)
                && let Ok(index) = u16::try_from(entry.index)
            {
                names.insert(index, nesting);
            }
        })?;
        // The access flags, the class and its superclass, then the interfaces.
        self.cursor.skip(6)?;
        let interfaces = usize::from(self.cursor.u2()?);
        self.cursor.skip(2 * interfaces)?;
        // The fields, then the methods.
        for _ in 0..2 {
            for _ in 0..self.cursor.u2()? {
                self.cursor.skip(6)?;
                self.attributes()?;
            }
        }
        self.attributes()
    }

    /// Reads an attribute table and what its attributes hold.
    fn attributes(&mut self) -> Option<()> {
        let mut pending = vec![Pending::Attributes(self.cursor.u2()?)];
        while let Some(top) = pending.last_mut() {
            match top {
                Pending::Attributes(0) | Pending::Components(0) => {
                    pending.pop();
                }
                Pending::Components(left) => {
                    *left -= 1;
                    self.cursor.skip(4)?;
                    pending.push(Pending::Attributes(self.cursor.u2()?));
                }
                Pending::Attributes(left) => {
                    *left -= 1;
                    pending.extend(self.attribute()?);
                }
            }
            self.reach(pending.len())?;
        }
        Some(())
    }

    /// Reads one attribute, up to the table it holds if it holds one.
    fn attribute(&mut self) -> Option<Option<Pending>> {
        let name = self.cursor.u2()?;
        let length = usize::try_from(self.cursor.u4()?).ok()?;
        match self.names.get(&name).copied() {
            None => self.cursor.skip(length)?,
            Some(Nesting::Code) => {
                self.cursor.skip(4)?;
                let code = usize::try_from(self.cursor.u4()?).ok()?;
                self.cursor.skip(code)?;
                let handlers = usize::from(self.cursor.u2()?);
                self.cursor.skip(8 * handlers)?;
                return Some(Some(Pending::Attributes(self.cursor.u2()?)));
            }
            Some(Nesting::Record) => {
                return Some(Some(Pending::Components(self.cursor.u2()?)));
            }
            Some(Nesting::Annotations) => self.annotations()?,
            Some(Nesting::ParameterAnnotations) => {
                for _ in 0..self.cursor.u1()? {
                    self.annotations()?;
                }
            }
            Some(Nesting::TypeAnnotations) => self.type_annotations()?,
            Some(Nesting::AnnotationDefault) => self.values(1, false)?,
        }
        Some(None)
    }

    fn annotations(&mut self) -> Option<()> {
        for _ in 0..self.cursor.u2()? {
            self.annotation()?;
        }
        Some(())
    }

    fn annotation(&mut self) -> Option<()> {
        self.cursor.skip(2)?;
        let pairs = self.cursor.u2()?;
        self.values(pairs, true)
    }

    /// Reads type annotations, each with its target and its path (JVM Spec
    /// 4.7.20.1 and 4.7.20.2).
    fn type_annotations(&mut self) -> Option<()> {
        for _ in 0..self.cursor.u2()? {
            let target = match self.cursor.u1()? {
                0x13..=0x15 => 0,
                0x00 | 0x01 | 0x16 => 1,
                0x10..=0x12 | 0x17 | 0x42..=0x46 => 2,
                0x47..=0x4B => 3,
                0x40 | 0x41 => 6 * usize::from(self.cursor.u2()?),
                _ => return None,
            };
            self.cursor.skip(target)?;
            let path = usize::from(self.cursor.u1()?);
            self.cursor.skip(2 * path)?;
            self.annotation()?;
        }
        Some(())
    }

    /// Reads `count` annotation values (JVM Spec 4.7.16.1), each after its
    /// name when `named`, as an annotation has them and an array doesn't.
    fn values(&mut self, count: u16, named: bool) -> Option<()> {
        let mut pending = vec![(count, named)];
        while let Some((left, named)) = pending.last_mut() {
            if *left == 0 {
                pending.pop();
                continue;
            }
            *left -= 1;
            if *named {
                self.cursor.skip(2)?;
            }
            match self.cursor.u1()? {
                b'e' => self.cursor.skip(4)?,
                b'@' => {
                    self.cursor.skip(2)?;
                    pending.push((self.cursor.u2()?, true));
                }
                b'[' => pending.push((self.cursor.u2()?, false)),
                b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' | b'c' => {
                    self.cursor.skip(2)?;
                }
                _ => return None,
            }
            self.reach(pending.len())?;
        }
        Some(())
    }
}

/// The index of the first constant pool entry that refers to anything but the
/// kind of entry JVM Spec 4.4 names for it. `None` when every reference is
/// right, or the constant pool can't be walked and so can't be parsed either.
pub(super) fn pool_reference_of_wrong_kind(bytes: &[u8]) -> Option<usize> {
    const UTF8: &[u8] = &[1];
    const CLASS: &[u8] = &[7];
    const NAME_AND_TYPE: &[u8] = &[12];
    const MEMBER_REFS: &[u8] = &[9, 10, 11];

    // Each slot's tag, 0 for a slot that holds no entry.
    let mut tags = Vec::new();
    let mut references = Vec::new();
    ClassCursor::at_pool(bytes).pool(|entry| {
        tags.resize(entry.index, 0);
        tags.push(entry.tag);
        let mut refer = |at: usize, allowed: &'static [u8]| {
            if let Some(&[high, low]) = entry.body.get(at..at + 2) {
                let target = usize::from(u16::from_be_bytes([high, low]));
                references.push((entry.index, target, allowed));
            }
        };
        match entry.tag {
            7 | 8 | 16 | 19 | 20 => refer(0, UTF8),
            9..=11 => {
                refer(0, CLASS);
                refer(2, NAME_AND_TYPE);
            }
            12 => {
                refer(0, UTF8);
                refer(2, UTF8);
            }
            15 => refer(1, MEMBER_REFS),
            17 | 18 => refer(2, NAME_AND_TYPE),
            _ => {}
        }
    })?;
    references
        .into_iter()
        .find(|&(_, target, allowed)| !tags.get(target).is_some_and(|tag| allowed.contains(tag)))
        .map(|(index, ..)| index)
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
    /// entry, and leaves the cursor past the pool. `None` at a tag JVM Spec
    /// 4.4 doesn't define or where the bytes end.
    pub(crate) fn pool(&mut self, mut entry: impl FnMut(PoolEntry<'a>)) -> Option<()> {
        let count = usize::from(self.u2()?);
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
        Some(())
    }

    pub(crate) fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(slice)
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
