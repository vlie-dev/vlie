// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes an archive's class files name and the archive doesn't
//! declare (SPC-0270).
//!
//! A file that calls a library resolves against whatever the library's
//! signatures name: an overload's parameter types, their supertypes, a type
//! argument. When such a name is a workspace type, the file depends on it
//! without spelling it. This set is what tells the workspace types a library
//! can name from the rest, so it takes in every class name a class file's
//! constant pool holds and not only the ones in signatures.
//!
//! It depends only on the archive's content and target release, so the
//! shared library cache keeps it beside the archive's symbol index.

use rustc_hash::FxHashSet;

use crate::class_parser::ClassCursor;

/// The key of the top-level class of a binary name, `p/Outer$Inner`: the
/// 64-bit hash of `p/Outer`. A name that shares a key with another only
/// adds a dependency.
pub fn top_level_class_key(binary: &str) -> u64 {
    key_of(binary.as_bytes())
}

fn key_of(binary: &[u8]) -> u64 {
    let simple = binary
        .iter()
        .rposition(|&b| b == b'/')
        .map_or(0, |at| at + 1);
    // A `$` that starts the simple name is part of it.
    let end = binary
        .iter()
        .skip(simple + 1)
        .position(|&b| b == b'$')
        .map_or(binary.len(), |at| simple + 1 + at);
    xxhash_rust::xxh3::xxh3_64(&binary[..end])
}

/// The outside classes the class files of one archive, or of a classpath,
/// name.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ClassReferences {
    /// The [`top_level_class_key`] of each, sorted.
    keys: Box<[u64]>,
    /// Whether the archive holds declarations whose names aren't read here,
    /// a klib's, so it may name any class.
    open: bool,
}

impl ClassReferences {
    /// Whether a class file may name the class with `key`.
    pub fn may_name(&self, key: u64) -> bool {
        self.open || self.keys.binary_search(&key).is_ok()
    }

    /// The references of several archives as one set.
    pub(crate) fn joined<'a>(archives: impl IntoIterator<Item = &'a ClassReferences>) -> Self {
        let mut keys: FxHashSet<u64> = FxHashSet::default();
        for archive in archives {
            if archive.open {
                return Self::new(FxHashSet::default(), true);
            }
            keys.extend(&archive.keys);
        }
        Self::new(keys, false)
    }

    fn new(keys: FxHashSet<u64>, open: bool) -> Self {
        let mut keys: Vec<u64> = keys.into_iter().collect();
        keys.sort_unstable();
        ClassReferences {
            keys: keys.into(),
            open,
        }
    }
}

/// Collects the references of one archive, a class at a time.
#[derive(Default)]
pub(crate) struct Collector {
    declared: FxHashSet<u64>,
    named: FxHashSet<u64>,
    open: bool,
}

impl Collector {
    /// Take in a class the archive declares, by its dotted binary name.
    pub(crate) fn declare(&mut self, binary: &str) {
        if self.open {
            return;
        }
        self.declared
            .insert(top_level_class_key(&binary.replace('.', "/")));
    }

    /// The archive holds a declaration that names types this collector
    /// doesn't read.
    pub(crate) fn open(&mut self) {
        self.open = true;
    }

    /// Take in every class name in the constant pool of the class file
    /// `bytes`. A pool that can't be walked is a class file that declares
    /// nothing, since no stub is read from it either.
    pub(crate) fn class_file(&mut self, bytes: &[u8]) {
        if self.open {
            return;
        }
        let Some(pool) = NamePool::read(bytes) else {
            return;
        };
        for text in &pool.texts {
            self.text(text);
            if self.open {
                return;
            }
        }
        for text in pool.class_names() {
            self.named.insert(key_of(text));
        }
    }

    pub(crate) fn finish(self) -> ClassReferences {
        if self.open {
            return ClassReferences::new(FxHashSet::default(), true);
        }
        let mut named = self.named;
        named.retain(|key| !self.declared.contains(key));
        ClassReferences::new(named, self.open)
    }

    /// Take in the class names within one `CONSTANT_Utf8` entry: a
    /// descriptor's, a generic signature's, a Kotlin metadata string's.
    fn text(&mut self, text: &[u8]) {
        // A character outside the Basic Multilingual Plane is encoded here
        // as a surrogate pair and in a source name as one sequence.
        if text.windows(2).any(|w| w[0] == 0xED && w[1] >= 0xA0) {
            self.open = true;
            return;
        }
        let ends_name = |b: &u8| {
            matches!(
                b,
                b'.' | b';' | b'[' | b'<' | b'>' | b':' | b'(' | b')' | b'^'
            )
        };
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.iter().position(ends_name).unwrap_or(rest.len());
            let (word, after) = rest.split_at(end);
            // `IJLp/A;` lists two primitives before the class, and a
            // wildcard's bound follows its sign.
            let marker = word
                .iter()
                .position(|b| {
                    !matches!(
                        b,
                        b'B'..=b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b'+' | b'-' | b'*'
                    )
                })
                .filter(|&at| word[at] == b'L')
                .map(|at| &word[at + 1..]);
            if word.contains(&b'/') {
                self.named.insert(key_of(word));
                self.named.extend(marker.map(key_of));
            } else if matches!(after.first(), Some(b';' | b'<')) {
                // A class of the unnamed package.
                self.named.extend(marker.map(key_of));
            }
            rest = after.get(1..).unwrap_or_default();
        }
    }
}

/// The text entries of a class file's constant pool.
struct NamePool<'a> {
    texts: Vec<&'a [u8]>,
    /// Each pool slot's position in `texts`, for a text entry.
    slots: Vec<Option<u32>>,
    /// The slots the `CONSTANT_Class` entries name.
    classes: FxHashSet<u16>,
}

impl<'a> NamePool<'a> {
    fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut pool = NamePool {
            texts: Vec::new(),
            slots: vec![None],
            classes: FxHashSet::default(),
        };
        ClassCursor::at_pool(bytes).pool(|entry| {
            // A long's second slot holds no text.
            pool.slots.resize(entry.index, None);
            let mut text = None;
            match (entry.tag, entry.body) {
                (1, body) => {
                    // A pool holds fewer than 2^16 entries.
                    text = Some(pool.texts.len() as u32);
                    pool.texts.push(body);
                }
                (7, &[high, low]) => {
                    pool.classes.insert(u16::from_be_bytes([high, low]));
                }
                _ => {}
            }
            pool.slots.push(text);
        })?;
        Some(pool)
    }

    /// The names of the `CONSTANT_Class` entries that name a class and not
    /// an array, whose descriptor [`Collector::text`] reads.
    fn class_names(&self) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.classes
            .iter()
            .filter_map(|&slot| {
                let text = (*self.slots.get(usize::from(slot))?)?;
                self.texts.get(text as usize).copied()
            })
            .filter(|name| !name.starts_with(b"["))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A class file's header and constant pool, of the text entries
    /// `texts`, a class entry that names the first, and a long before them.
    fn pool(texts: &[&str]) -> Vec<u8> {
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
        out.extend((texts.len() as u16 + 4).to_be_bytes());
        out.extend([5, 0, 0, 0, 0, 0, 0, 0, 1]);
        out.extend([7, 0, 4]);
        for text in texts {
            out.push(1);
            out.extend((text.len() as u16).to_be_bytes());
            out.extend(text.as_bytes());
        }
        out
    }

    fn named(texts: &[&str], names: &[&str]) -> Vec<bool> {
        let mut collector = Collector::default();
        collector.class_file(&pool(texts));
        let found = collector.finish();
        names
            .iter()
            .map(|name| found.may_name(top_level_class_key(name)))
            .collect()
    }

    #[test]
    fn every_form_of_a_class_name_is_read() {
        let texts = [
            "Super",
            "(IJLq/Param;[Lq/Element;)Lq/Return;",
            "<T:Lq/Bound;:Lq/Face;>Lq/Gen<-Lq/Lower;*+[Lq/Upper;>.Inner;^Lq/Thrown;",
            "Lq/Outer$Nested;",
            "q/Metadata.Nested",
            "(LUnnamed;)V",
            "plain words, and a.dotted.Name",
        ];
        let names = [
            "Super",
            "q/Param",
            "q/Element",
            "q/Return",
            "q/Bound",
            "q/Face",
            "q/Gen",
            "q/Lower",
            "q/Upper",
            "q/Thrown",
            "q/Outer",
            "q/Metadata",
            "Unnamed",
        ];
        assert_eq!(named(&texts, &names), [true; 13]);
        assert_eq!(named(&texts, &["q/Other", "Inner", "Name"]), [false; 3]);
    }

    #[test]
    fn an_archives_own_classes_are_left_out() {
        let mut collector = Collector::default();
        collector.declare("q.Own$Nested");
        collector.class_file(&pool(&["q/Own", "Lq/Outside;"]));
        let found = collector.finish();
        assert!(!found.may_name(top_level_class_key("q/Own")));
        assert!(found.may_name(top_level_class_key("q/Outside$Nested")));
    }

    #[test]
    fn class_read_guard_hashes_each_referenced_text_slot_once() {
        let mut bytes = pool(&["Name"]);
        bytes.extend([7, 0, 4]);
        bytes[9] += 1;
        assert_eq!(NamePool::read(&bytes).unwrap().class_names().count(), 1);
    }

    #[test]
    fn what_cannot_be_read_may_name_any_class() {
        let mut klib = Collector::default();
        klib.class_file(&pool(&["p/Before"]));
        klib.open();
        klib.class_file(&pool(&["p/After"]));
        let klib = klib.finish();
        assert!(klib.may_name(top_level_class_key("q/Any")));
        assert!(klib.keys.is_empty());
        let joined = ClassReferences::joined([&ClassReferences::default(), &klib]);
        assert!(joined.may_name(top_level_class_key("q/Any")));
        // A cut-off pool names nothing.
        let mut cut = Collector::default();
        cut.class_file(&pool(&["q/A"])[..12]);
        assert_eq!(cut.finish(), ClassReferences::default());
    }
}
