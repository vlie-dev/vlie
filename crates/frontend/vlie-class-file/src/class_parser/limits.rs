// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural limits checked before the class reader follows pool references
//! or descends into attributes. The reader owns semantic decoding. This walk
//! visits reference positions only, leaving code and unknown payloads opaque.

use super::ParseError;
use super::class_file::ClassCursor;

/// Shared allowance for repeated text and the tables that reference it.
/// Modified UTF-8 can require a separate owned string at each reference.
const MAX_EXPANSION: usize = 64 << 20;
/// The dependency reads nested annotations and arrays recursively. Each
/// container occupies one slot on the guard's explicit stack (JVMS 4.7.16.1).
const MAX_ANNOTATION_DEPTH: usize = 32;

/// One slot, including unused halves of longs and doubles.
#[derive(Copy, Clone, Default)]
struct Slot<'a> {
    tag: u8,
    body: &'a [u8],
    expanded: usize,
}

struct Guard<'a> {
    pool: Vec<Slot<'a>>,
    remaining: Option<usize>,
    nesting_error: Option<String>,
}

pub(super) fn check(bytes: &[u8]) -> Result<(), ParseError> {
    let mut cursor = ClassCursor::at_pool(bytes);
    let mut guard = Guard {
        pool: vec![Slot::default()],
        remaining: Some(MAX_EXPANSION),
        nesting_error: None,
    };
    cursor
        .pool(|entry| {
            guard.pool.push(Slot {
                tag: entry.tag,
                body: entry.body,
                expanded: if entry.tag == 1 { entry.body.len() } else { 0 },
            });
            if matches!(entry.tag, 5 | 6) {
                guard.pool.push(Slot::default());
            }
        })
        .ok_or_else(|| ParseError::ParseFailed("invalid or truncated constant pool".into()))?;
    // The dependency uses a u16 pool counter. A final long or double
    // without its second slot could increment it past u16::MAX.
    let count = ClassCursor::at_pool(bytes)
        .u2()
        .ok_or(ParseError::Truncated)?;
    if guard.pool.len() != usize::from(count) {
        return Err(ParseError::ParseFailed(
            "invalid constant pool slot count".into(),
        ));
    }
    guard.link_pool()?;
    guard.class(&mut cursor).ok_or_else(|| {
        let reason = if guard.remaining.is_none() {
            "class file exceeds the expanded declaration limit"
        } else {
            "invalid class structure"
        };
        ParseError::ParseFailed(guard.nesting_error.unwrap_or_else(|| reason.into()))
    })
}

impl<'a> Guard<'a> {
    /// JVM 4.4 links have three levels above the leaves. Process each level
    /// after all its targets, including forward references. Checking kinds
    /// before the dependency links reference-counted entries prevents cycles.
    fn link_pool(&mut self) -> Result<(), ParseError> {
        let mut first_invalid = None;
        for level in 1..=3 {
            // A later pass may find an earlier bad link. Only the prefix
            // before the first known failure can change the reported entry.
            let end = first_invalid.unwrap_or(self.pool.len());
            for index in 1..end {
                let Slot { tag, body, .. } = self.pool[index];
                let target = |at: usize, allowed: &[u8]| {
                    body.get(at..at + 2)
                        .and_then(|b| self.pool.get(usize::from(u16::from_be_bytes([b[0], b[1]]))))
                        .filter(|s| allowed.contains(&s.tag))
                        .map(|s| s.expanded)
                };
                let expanded = match (level, tag) {
                    (1, 7 | 8 | 16 | 19 | 20) => target(0, &[1]),
                    (1, 12) => target(0, &[1]).zip(target(2, &[1])).map(|(a, b)| a + b),
                    (2, 9..=11) => target(0, &[7]).zip(target(2, &[12])).map(|(a, b)| a + b),
                    (2, 17 | 18) => target(2, &[12]),
                    (3, 15) => target(1, &[9, 10, 11]),
                    _ => continue,
                };
                let Some(expanded) = expanded else {
                    first_invalid = Some(index);
                    break;
                };
                // A reference expands to at most three u16-sized texts.
                self.pool[index].expanded = expanded;
                self.charge(expanded).ok_or_else(|| {
                    ParseError::ParseFailed(
                        "constant pool exceeds the expanded declaration limit".into(),
                    )
                })?;
                if tag == 12 {
                    // EnclosingMethod may be the only user of a NameAndType.
                    // The reader validates its name but assumes the descriptor
                    // is decodable when following that attribute.
                    let desc = usize::from(u16::from_be_bytes([body[2], body[3]]));
                    cesu8::from_java_cesu8(self.pool[desc].body).map_err(|_| {
                        ParseError::ParseFailed(format!(
                            "invalid descriptor text in pool entry {index}"
                        ))
                    })?;
                }
            }
        }
        if let Some(first_invalid) = first_invalid {
            return Err(ParseError::ParseFailed(format!(
                "constant pool entry {first_invalid} refers to an entry of the wrong kind"
            )));
        }
        Ok(())
    }

    fn charge(&mut self, size: usize) -> Option<()> {
        self.remaining = self.remaining?.checked_sub(size);
        self.remaining.map(|_| ())
    }

    fn reference(&mut self, cur: &mut ClassCursor<'_>) -> Option<&'a [u8]> {
        let slot = *self.pool.get(usize::from(cur.u2()?))?;
        self.charge(slot.expanded + size_of::<smol_str::SmolStr>())?;
        Some(slot.body)
    }

    fn references(&mut self, cur: &mut ClassCursor<'_>) -> Option<()> {
        for _ in 0..cur.u2()? {
            self.reference(cur)?;
        }
        Some(())
    }

    fn class(&mut self, cur: &mut ClassCursor<'_>) -> Option<()> {
        cur.skip(2)?;
        self.reference(cur)?;
        self.reference(cur)?;
        self.references(cur)?;
        for _ in 0..2 {
            for _ in 0..cur.u2()? {
                cur.skip(2)?;
                self.reference(cur)?;
                self.descriptor(cur, false)?;
                self.attributes(cur, 0)?;
            }
        }
        // The reader checks the class attributes for every bootstrap
        // reference, including repeated uses of the same method.
        let dynamic = self
            .pool
            .iter()
            .filter(|s| matches!(s.tag, 17 | 18))
            .count();
        let count = usize::from(cur.u2()?);
        self.charge(dynamic * count)?;
        self.attribute_table(cur, 0, count)
    }

    /// Charge each type and array wrapper once. The reference already
    /// accounts for the bytes of class names and type variables.
    fn descriptor(&mut self, cur: &mut ClassCursor<'_>, generic: bool) -> Option<()> {
        let text = self.reference(cur)?;
        let mut types = 0;
        let mut in_name = false;
        let mut array = false;
        for &byte in text {
            if in_name {
                if byte == b';' {
                    in_name = false;
                    continue;
                }
                if !generic || !matches!(byte, b'<' | b'.' | b':') {
                    continue;
                }
                in_name = false;
            }
            match byte {
                b'L' | b'T' | b'.' => {
                    types += 1;
                    in_name = true;
                }
                b'[' if !array => types += 1,
                b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b'V' | b'*' => types += 1,
                _ => {}
            }
            array = byte == b'[';
        }
        self.charge(types * size_of::<vlie_binary_declarations::TypeRef>())
    }

    /// Only Code and Record contain attribute tables. Neither may occur in
    /// a nested table, so descent here has a fixed depth of one.
    fn attributes(&mut self, cur: &mut ClassCursor<'_>, depth: u8) -> Option<()> {
        let count = usize::from(cur.u2()?);
        self.attribute_table(cur, depth, count)
    }

    fn attribute_table(
        &mut self,
        cur: &mut ClassCursor<'_>,
        depth: u8,
        count: usize,
    ) -> Option<()> {
        self.charge(count * size_of::<cafebabe::attributes::AttributeInfo<'_>>())?;
        for _ in 0..count {
            let name = self.reference(cur)?;
            let len = usize::try_from(cur.u4()?).ok()?;
            let mut data = cur.section(len)?;
            match name {
                b"Code" | b"Record" if depth != 0 => {
                    self.nesting_error = Some("Code and Record attributes cannot be nested".into());
                    return None;
                }
                b"Code" => {
                    data.skip(4)?;
                    let code_len = usize::try_from(data.u4()?).ok()?;
                    data.skip(code_len)?;
                    for _ in 0..data.u2()? {
                        data.skip(6)?;
                        self.reference(&mut data)?;
                    }
                    self.attributes(&mut data, 1)?;
                }
                b"Record" => {
                    for _ in 0..data.u2()? {
                        self.reference(&mut data)?;
                        self.descriptor(&mut data, false)?;
                        self.attributes(&mut data, 1)?;
                    }
                }
                b"Signature" => self.descriptor(&mut data, true)?,
                b"RuntimeVisibleAnnotations" | b"RuntimeInvisibleAnnotations" => {
                    self.annotations(&mut data)?;
                }
                b"RuntimeVisibleParameterAnnotations" | b"RuntimeInvisibleParameterAnnotations" => {
                    for _ in 0..data.u1()? {
                        self.annotations(&mut data)?;
                    }
                }
                b"RuntimeVisibleTypeAnnotations" | b"RuntimeInvisibleTypeAnnotations" => {
                    for _ in 0..data.u2()? {
                        skip_type_target(&mut data)?;
                        self.value(&mut data, b'@')?;
                    }
                }
                b"AnnotationDefault" => {
                    let tag = data.u1()?;
                    self.value(&mut data, tag)?;
                }
                b"StackMapTable" => self.stack_map(&mut data)?,
                b"MethodParameters" => {
                    for _ in 0..data.u1()? {
                        self.reference(&mut data)?;
                        data.skip(2)?;
                    }
                }
                b"LocalVariableTable" | b"LocalVariableTypeTable" => {
                    for _ in 0..data.u2()? {
                        data.skip(4)?;
                        self.reference(&mut data)?;
                        self.reference(&mut data)?;
                        data.skip(2)?;
                    }
                }
                b"ConstantValue" | b"SourceFile" | b"ModuleMainClass" | b"NestHost" => {
                    self.reference(&mut data)?;
                }
                b"EnclosingMethod" => {
                    self.reference(&mut data)?;
                    self.reference(&mut data)?;
                }
                b"Exceptions" | b"ModulePackages" | b"NestMembers" | b"PermittedSubclasses" => {
                    self.references(&mut data)?;
                }
                b"InnerClasses" => {
                    for _ in 0..data.u2()? {
                        self.reference(&mut data)?;
                        self.reference(&mut data)?;
                        self.reference(&mut data)?;
                        data.skip(2)?;
                    }
                }
                b"Module" => self.module(&mut data)?,
                b"BootstrapMethods" => self.groups(&mut data)?,
                _ => continue,
            }
            if data.at != len {
                return None;
            }
        }
        Some(())
    }

    fn groups(&mut self, cur: &mut ClassCursor<'_>) -> Option<()> {
        for _ in 0..cur.u2()? {
            self.reference(cur)?;
            self.references(cur)?;
        }
        Some(())
    }

    fn module(&mut self, cur: &mut ClassCursor<'_>) -> Option<()> {
        // The module itself and its requirements each have a name, flags
        // and optional version. Exports and opens have qualified targets.
        self.reference(cur)?;
        cur.skip(2)?;
        self.reference(cur)?;
        for _ in 0..cur.u2()? {
            self.reference(cur)?;
            cur.skip(2)?;
            self.reference(cur)?;
        }
        for _ in 0..2 {
            for _ in 0..cur.u2()? {
                self.reference(cur)?;
                cur.skip(2)?;
                self.references(cur)?;
            }
        }
        self.references(cur)?;
        self.groups(cur)
    }

    fn annotations(&mut self, cur: &mut ClassCursor<'_>) -> Option<()> {
        for _ in 0..cur.u2()? {
            self.value(cur, b'@')?;
        }
        Some(())
    }

    /// Each pending group is a count of remaining elements, either
    /// annotation name/value pairs or unnamed array elements.
    fn value(&mut self, cur: &mut ClassCursor<'_>, mut tag: u8) -> Option<()> {
        let mut pending = Vec::new();
        loop {
            match tag {
                b'@' | b'[' => {
                    if pending.len() == MAX_ANNOTATION_DEPTH {
                        self.nesting_error = Some(format!(
                            "annotation values nest more than {MAX_ANNOTATION_DEPTH} deep"
                        ));
                        return None;
                    }
                    if tag == b'@' {
                        self.reference(cur)?;
                    }
                    let count = cur.u2()?;
                    self.charge(
                        usize::from(count)
                            * size_of::<cafebabe::attributes::AnnotationElementValue<'_>>(),
                    )?;
                    pending.push((count, tag));
                }
                b'e' => {
                    self.reference(cur)?;
                    self.reference(cur)?;
                }
                b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' | b'c' => {
                    self.reference(cur)?;
                }
                _ => return None,
            }
            while let Some((0, _)) = pending.last() {
                pending.pop();
            }
            let Some((left, parent)) = pending.last_mut() else {
                return Some(());
            };
            *left -= 1;
            if *parent == b'@' {
                self.reference(cur)?;
            }
            tag = cur.u1()?;
        }
    }

    fn stack_map(&mut self, cur: &mut ClassCursor<'_>) -> Option<()> {
        let count = cur.u2()?;
        self.charge(usize::from(count) * size_of::<cafebabe::attributes::StackMapEntry<'_>>())?;
        for _ in 0..count {
            let frame = cur.u1()?;
            if frame >= 247 {
                cur.skip(2)?;
            }
            match frame {
                0..=63 | 248..=251 => {}
                64..=127 | 247 => self.verification_types(cur, 1)?,
                252..=254 => self.verification_types(cur, u16::from(frame - 251))?,
                255 => {
                    for _ in 0..2 {
                        let count = cur.u2()?;
                        self.verification_types(cur, count)?;
                    }
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn verification_types(&mut self, cur: &mut ClassCursor<'_>, count: u16) -> Option<()> {
        self.charge(usize::from(count) * size_of::<cafebabe::attributes::VerificationType<'_>>())?;
        for _ in 0..count {
            match cur.u1()? {
                0..=6 => {}
                7 => {
                    self.reference(cur)?;
                }
                8 => cur.skip(2)?,
                _ => return None,
            }
        }
        Some(())
    }
}

fn skip_type_target(cur: &mut ClassCursor<'_>) -> Option<()> {
    let bytes = match cur.u1()? {
        0x00 | 0x01 | 0x16 => 1,
        0x10..=0x12 | 0x17 | 0x42..=0x46 => 2,
        0x13..=0x15 => 0,
        0x40 | 0x41 => 6 * usize::from(cur.u2()?),
        0x47..=0x4b => 3,
        _ => return None,
    };
    cur.skip(bytes)?;
    let path_len = cur.u1()?;
    cur.skip(2 * usize::from(path_len))
}
