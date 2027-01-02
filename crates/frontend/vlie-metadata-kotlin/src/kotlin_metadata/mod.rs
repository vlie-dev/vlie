// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `@kotlin.Metadata` decoding for class files.
//!
//! The annotation's `d1` strings carry protobuf bytes in one of two
//! encodings (`BitEncoding`): UTF-8 mode, marked by a leading `\0`, where
//! each char's low byte is one byte, and the older 8-to-7 mode, optionally
//! marked by `\u{FFFF}`, where each char carries seven bits. The bytes are a
//! length-delimited `JvmProtoBuf.StringTableTypes` followed by the payload
//! the container kind `k` names: `ProtoBuf.Class` for `k = 1`,
//! `ProtoBuf.Package` for a file facade (`k = 2`) or multi-file part
//! (`k = 5`). A multi-file facade's (`k = 4`) `d1` is not protobuf at all
//! but the internal names of its parts; a synthetic class (`k = 3`) and any
//! kind not enumerated carry nothing to decode. `d2` is the string pool
//! the string table indexes (`JvmNameResolver`).
//!
//! Decoded declarations enrich the class-file stub in place: each Kotlin
//! function, constructor and property is matched to the JVM members it
//! compiles to by the name and descriptor its JVM signature records, and
//! metadata that fails to decode leaves the structural stub as it was.

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};

use crate::kotlin_proto::{Ctx, DecodedClass, Flavor, NameTable, ProtoError, Reader};
use vlie_binary_declarations::class_stub::{ClassStub, KotlinClassInfo, KotlinClassKind};
use vlie_binary_declarations::kotlin_model::KotlinType;

/// `\0` — marks UTF-8 encoding mode (Kotlin 2.x)
const UTF8_MODE_MARKER: char = '\u{0000}';
/// `￿` — marks explicit 8-to-7 encoding mode (Kotlin 1.x)
const EIGHT_TO_SEVEN_MARKER: char = '\u{FFFF}';

/// The elements of one `@kotlin.Metadata` annotation, as the class file
/// writes them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MetadataAnnotation {
    /// `k`, the container kind.
    pub kind: i32,
    /// `mv`, the metadata version `[major, minor, patch]`.
    pub version: [u32; 3],
    /// `d1`.
    pub data1: Vec<String>,
    /// `d2`.
    pub data2: Vec<String>,
    /// `xs`: a multi-file part's facade class, as an internal name.
    pub extra_string: Option<String>,
    /// `pn`: the Kotlin package when it differs from the JVM package.
    pub package_name: Option<String>,
    /// `xi`: extra flags.
    pub extra_int: i32,
}

// ── d1 decoding ──────────────────────────────────────────────────────────────

/// Decode the 7-to-8 bit format: 7 useful bits per input byte → 8-bit output bytes.
fn decode_7to8(data: &[u8]) -> Vec<u8> {
    let result_length = 7 * data.len() / 8;
    let mut result = Vec::with_capacity(result_length);
    let mut byte_index = 0usize;
    let mut bit = 0u32;
    for _ in 0..result_length {
        let (Some(&first), Some(&second)) = (data.get(byte_index), data.get(byte_index + 1)) else {
            break;
        };
        let first_part = u32::from(first) >> bit;
        byte_index += 1;
        let second_part = (u32::from(second) & ((1u32 << (bit + 1)) - 1)) << (7 - bit);
        result.push((first_part + second_part) as u8);
        if bit == 6 {
            byte_index += 1;
            bit = 0;
        } else {
            bit += 1;
        }
    }
    result
}

/// Decode `d1` strings to raw proto bytes, handling UTF-8 and 8-to-7 encoding modes.
pub fn decode_proto_bytes(data1: &[String]) -> Vec<u8> {
    let Some(first) = data1.first() else {
        return Vec::new();
    };
    let first_char = first.chars().next();
    if first_char == Some(UTF8_MODE_MARKER) {
        return data1
            .iter()
            .enumerate()
            .flat_map(|(i, s)| s.chars().skip(usize::from(i == 0)))
            .map(|c| c as u8)
            .collect();
    }
    let skip_first = first_char == Some(EIGHT_TO_SEVEN_MARKER);
    let raw: Vec<u8> = data1
        .iter()
        .enumerate()
        .flat_map(|(i, s)| s.chars().skip(usize::from(i == 0 && skip_first)))
        // Subtract 1 mod 128, the reverse of the encoder's +1.
        .map(|c| (c as u8).wrapping_add(0x7f) & 0x7f)
        .collect();
    decode_7to8(&raw)
}

// ── JvmNameResolver ──────────────────────────────────────────────────────────

/// The strings `JvmNameResolver` knows without a pool entry
/// (`JvmNameResolverBase.PREDEFINED_STRINGS`), by `predefined_index`.
const PREDEFINED_STRINGS: [&str; 44] = [
    "kotlin/Any",
    "kotlin/Nothing",
    "kotlin/Unit",
    "kotlin/Throwable",
    "kotlin/Number",
    "kotlin/Byte",
    "kotlin/Double",
    "kotlin/Float",
    "kotlin/Int",
    "kotlin/Long",
    "kotlin/Short",
    "kotlin/Boolean",
    "kotlin/Char",
    "kotlin/CharSequence",
    "kotlin/String",
    "kotlin/Comparable",
    "kotlin/Enum",
    "kotlin/Array",
    "kotlin/ByteArray",
    "kotlin/DoubleArray",
    "kotlin/FloatArray",
    "kotlin/IntArray",
    "kotlin/LongArray",
    "kotlin/ShortArray",
    "kotlin/BooleanArray",
    "kotlin/CharArray",
    "kotlin/Cloneable",
    "kotlin/Annotation",
    "kotlin/collections/Iterable",
    "kotlin/collections/MutableIterable",
    "kotlin/collections/Collection",
    "kotlin/collections/MutableCollection",
    "kotlin/collections/List",
    "kotlin/collections/MutableList",
    "kotlin/collections/Set",
    "kotlin/collections/MutableSet",
    "kotlin/collections/Map",
    "kotlin/collections/MutableMap",
    "kotlin/collections/Map.Entry",
    "kotlin/collections/MutableMap.MutableEntry",
    "kotlin/collections/Iterator",
    "kotlin/collections/MutableIterator",
    "kotlin/collections/ListIterator",
    "kotlin/collections/MutableListIterator",
];

/// The most string-table entries one class's records may describe, which
/// bounds what a hostile `range` can make the resolver allocate.
const MAX_STRING_RECORDS: usize = 1 << 20;

/// One `JvmProtoBuf.StringTableTypes.Record`.
#[derive(Clone, Debug, Default)]
struct Record {
    predefined: Option<u32>,
    string: Option<SmolStr>,
    operation: u64,
    substring: Option<(u32, u32)>,
    replace: Option<(u32, u32)>,
}

/// Default limit on cumulative name resolution work.
pub const MAX_RESOLVED_NAME_BYTES: usize = 64 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum NameKey {
    String(u32),
    Class(u32),
}

#[derive(Default)]
struct ResolvedNames {
    entries: FxHashMap<NameKey, SmolStr>,
    raw_classes: FxHashMap<u32, SmolStr>,
    bytes: usize,
}

/// Resolves a `@Metadata` message's string and class indices against its
/// `StringTableTypes` and `d2` (`JvmNameResolver`).
pub struct JvmNames<'d> {
    strings: &'d [String],
    records: Vec<Record>,
    /// Per string index, its record in `records`.
    by_index: Vec<u32>,
    // This cache is local to one synchronous decode. All projections
    // share one bound, including strings expanded from record ranges.
    resolved: RefCell<ResolvedNames>,
    byte_limit: usize,
}

impl<'d> JvmNames<'d> {
    /// Read JVM string table records and their backing pool.
    ///
    /// # Errors
    /// Returns an error for malformed or oversized string-table records.
    pub fn parse(types: &[u8], strings: &'d [String]) -> Result<Self, ProtoError> {
        Self::parse_with_budget(types, strings, MAX_RESOLVED_NAME_BYTES)
    }

    /// Read the name resolver with a caller-provided expansion limit.
    ///
    /// # Errors
    /// Returns an error for malformed or oversized string-table records.
    pub fn parse_with_budget(
        types: &[u8],
        strings: &'d [String],
        bytes: usize,
    ) -> Result<Self, ProtoError> {
        let mut records = Vec::new();
        let mut by_index = Vec::new();
        let mut r = Reader::new(types);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let msg = r.message(field, wire)?;
                    let (range, record) = parse_record(msg)?;
                    if range == 0 {
                        continue;
                    }
                    let range = usize::try_from(range).unwrap_or(usize::MAX);
                    if by_index.len().saturating_add(range) > MAX_STRING_RECORDS {
                        return Err(ProtoError::TooDeep);
                    }
                    // Each record adds at least one entry to `by_index`, bounded by `MAX_STRING_RECORDS`.
                    let at = records.len() as u32;
                    by_index.extend(std::iter::repeat_n(at, range));
                    records.push(record);
                }
                _ => r.skip(wire)?,
            }
        }
        Ok(JvmNames {
            strings,
            records,
            by_index,
            resolved: RefCell::default(),
            byte_limit: bytes.min(MAX_RESOLVED_NAME_BYTES),
        })
    }

    /// Bytes charged to the current name-resolution budget.
    pub fn resolved_bytes(&self) -> usize {
        self.resolved.borrow().bytes
    }

    fn resolve(&self, key: NameKey) -> Option<SmolStr> {
        {
            let resolved = self.resolved.borrow();
            if resolved.bytes > self.byte_limit {
                return None;
            }
            if let Some(name) = resolved.entries.get(&key) {
                return Some(name.clone());
            }
        }
        let name = match key {
            NameKey::String(index) => self.get(index)?,
            NameKey::Class(index) => {
                let text = self.string(index)?;
                self.charge(text.len())?;
                let trimmed = text.strip_prefix('.').unwrap_or(&text);
                let classes = trimmed.rsplit_once('/').map_or(trimmed, |(_, c)| c);
                if classes.contains('$') {
                    // Reuse the cached string unless a local class marker
                    // has to be stripped from the raw ClassId.
                    let raw = if trimmed.len() == text.len() {
                        text.clone()
                    } else {
                        self.charge(trimmed.len())?;
                        SmolStr::new(trimmed)
                    };
                    self.resolved.borrow_mut().raw_classes.insert(index, raw);
                }
                class_id_to_stub(&text)
            }
        };
        self.resolved.borrow_mut().entries.insert(key, name.clone());
        Some(name)
    }

    fn charge(&self, len: usize) -> Option<()> {
        let mut resolved = self.resolved.borrow_mut();
        resolved.bytes = resolved.bytes.saturating_add(len);
        (resolved.bytes <= self.byte_limit).then_some(())
    }

    fn get(&self, index: u32) -> Option<SmolStr> {
        let i = usize::try_from(index).ok()?;
        let record = self
            .by_index
            .get(i)
            .and_then(|r| self.records.get(*r as usize));
        let source = record
            .and_then(|r| {
                r.string
                    .as_deref()
                    .or_else(|| PREDEFINED_STRINGS.get(r.predefined? as usize).copied())
            })
            .or_else(|| self.strings.get(i).map(String::as_str))?;
        // Ranges share a source. Each distinct index can scan the entire
        // text for UTF-16 offsets even when the result is empty.
        self.charge(source.len())?;
        let Some(record) = record else {
            return Some(SmolStr::new(source));
        };
        let mut text = record
            .substring
            .and_then(|(begin, end)| jvm_substring(source, begin, end))
            .unwrap_or(source);
        let replaced;
        if let Some((from, to)) = record.replace
            && let (Some(from), Some(to)) = (char::from_u32(from), char::from_u32(to))
        {
            if to.len_utf8() > from.len_utf8() {
                let growth = text.matches(from).count() * (to.len_utf8() - from.len_utf8());
                self.charge(growth)?;
            }
            replaced = text.replace(from, &to.to_string());
            text = &replaced;
        }
        if record.operation == 2 {
            let mut chars = text.chars();
            if chars.next().is_some() && chars.next_back().is_some() {
                text = chars.as_str();
            }
        }
        if matches!(record.operation, 1 | 2) {
            Some(SmolStr::new(text.replace('$', ".")))
        } else {
            Some(SmolStr::new(text))
        }
    }
}

/// JVM string indices count UTF-16 code units. A range that splits a
/// surrogate pair cannot name a UTF-8 substring.
fn jvm_substring(text: &str, begin: u32, end: u32) -> Option<&str> {
    let mut units = 0usize;
    let mut start = None;
    for (offset, ch) in text.char_indices().chain([(text.len(), '\0')]) {
        if units == begin as usize {
            start = Some(offset);
        }
        if units == end as usize {
            return text.get(start?..offset);
        }
        units += ch.len_utf16();
    }
    None
}

fn parse_record(msg: &[u8]) -> Result<(u64, Record), ProtoError> {
    let mut range = 1u64;
    let mut record = Record::default();
    let mut substring = Vec::new();
    let mut replace = Vec::new();
    let mut r = Reader::new(msg);
    while !r.at_end() {
        let (field, wire) = r.tag()?;
        match field {
            1 => range = r.varint_field(field, wire)?,
            2 => record.predefined = Some(r.index_field(field, wire)?),
            6 => {
                let bytes = r.message(field, wire)?;
                record.string = Some(SmolStr::new(String::from_utf8_lossy(bytes)));
            }
            3 => record.operation = r.varint_field(field, wire)?,
            4 => r.repeated_index(wire, &mut substring)?,
            5 => r.repeated_index(wire, &mut replace)?,
            _ => r.skip(wire)?,
        }
    }
    if let [begin, end, ..] = substring[..] {
        record.substring = Some((begin, end));
    }
    if let [from, to, ..] = replace[..] {
        record.replace = Some((from, to));
    }
    Ok((range, record))
}

/// A Kotlin `ClassId` string, `kotlin/collections/Map.Entry`, in the stub
/// convention, `kotlin.collections.Map$Entry`.
pub fn class_id_to_stub(class_id: &str) -> SmolStr {
    let class_id = class_id.strip_prefix('.').unwrap_or(class_id);
    match class_id.rsplit_once('/') {
        Some((package, classes)) => format_smolstr!(
            "{}.{}",
            package.replace('/', "."),
            classes.replace('.', "$")
        ),
        None => SmolStr::new(class_id.replace('.', "$")),
    }
}

impl NameTable for JvmNames<'_> {
    fn string(&self, index: u32) -> Option<SmolStr> {
        self.resolve(NameKey::String(index))
    }

    fn class_name(&self, index: u32) -> Option<SmolStr> {
        self.resolve(NameKey::Class(index))
    }

    fn raw_class_name(&self, index: u32) -> Option<SmolStr> {
        self.class_name(index)?;
        self.resolved.borrow().raw_classes.get(&index).cloned()
    }
}

// ── Payload decoding ─────────────────────────────────────────────────────────

/// The payload of one `@Metadata` annotation.
pub enum Payload {
    /// Metadata for a class.
    Class(Box<DecodedClass>),
    /// Metadata for a package facade or multifile part.
    Package(crate::kotlin_proto::DecodedPackage),
    /// Binary names of a multifile facade’s parts.
    MultifileFacade(Vec<SmolStr>),
    /// A container with no decodable declarations.
    Nothing,
}

/// Decode the declarations and facade names in this metadata annotation.
///
/// # Errors
/// Returns an error for malformed or oversized metadata.
pub fn decode_payload(meta: &MetadataAnnotation) -> Result<Payload, ProtoError> {
    match meta.kind {
        1 | 2 | 5 => {
            let bytes = decode_proto_bytes(&meta.data1);
            if bytes.is_empty() {
                return Ok(Payload::Nothing);
            }
            let mut r = Reader::new(&bytes);
            let types = r.bytes()?;
            let names = JvmNames::parse(types, &meta.data2)?;
            let ctx = Ctx::new(&names, Flavor::Jvm);
            let rest = r.rest();
            let result = if meta.kind == 1 {
                ctx.decode_class(rest).map(|c| Payload::Class(Box::new(c)))
            } else {
                ctx.decode_package(rest).map(Payload::Package)
            };
            if names.resolved_bytes() > MAX_RESOLVED_NAME_BYTES {
                return Err(ProtoError::NamesTooLarge);
            }
            result
        }
        4 => Ok(Payload::MultifileFacade(
            meta.data1
                .iter()
                .map(|part| SmolStr::new(part.replace('/', ".")))
                .collect(),
        )),
        _ => Ok(Payload::Nothing),
    }
}

fn kotlin_class_kind(flags: u32) -> KotlinClassKind {
    match (flags >> 6) & 0x7 {
        1 => KotlinClassKind::Interface,
        2 => KotlinClassKind::EnumClass,
        3 => KotlinClassKind::EnumEntry,
        4 => KotlinClassKind::AnnotationClass,
        5 => KotlinClassKind::Object,
        6 => KotlinClassKind::CompanionObject,
        _ => KotlinClassKind::Class,
    }
}

/// A value class's wrapped property and its type, which the class's metadata
/// repeats only for a property that isn't public.
fn wrapped_property(decoded: &mut DecodedClass) -> Option<(SmolStr, KotlinType)> {
    let name = decoded.value_class_property.take()?;
    let ty = decoded.value_class_type.take().or_else(|| {
        let property = decoded
            .properties
            .iter()
            .find(|p| p.name == name && p.receiver.is_none() && p.context_parameters.is_empty())?;
        Some(property.return_type.clone())
    })?;
    Some((name, ty))
}

/// The class-level facts of a decoded `ProtoBuf.Class`, shared by the
/// class-file, built-ins and klib readers. Its members are still in `decoded`
/// then, for a value class's wrapped type is one's.
pub(crate) fn class_info_from_decoded(decoded: &mut DecodedClass) -> KotlinClassInfo {
    let flags = decoded.flags;
    let bit = |n: u32| (flags >> n) & 1 != 0;
    KotlinClassInfo {
        kind: kotlin_class_kind(flags),
        visibility: crate::kotlin_proto::visibility(flags),
        modality: crate::kotlin_proto::modality(flags),
        type_parameters: std::mem::take(&mut decoded.type_parameters),
        supertypes: std::mem::take(&mut decoded.supertypes),
        context_receivers: std::mem::take(&mut decoded.context_receivers),
        nested_classes: std::mem::take(&mut decoded.nested_classes),
        enum_entries: std::mem::take(&mut decoded.enum_entries),
        sealed_subclasses: std::mem::take(&mut decoded.sealed_subclasses),
        value_class: wrapped_property(decoded),
        annotations: std::mem::take(&mut decoded.annotations),
        hidden_api_since: decoded.hidden_api_since,
        type_aliases: std::mem::take(&mut decoded.type_aliases),
        module_name: decoded.module_name.take(),
        is_inner: bit(9),
        is_data: bit(10),
        is_external: bit(11),
        is_expect: bit(12),
        is_value: bit(13),
        is_fun: bit(14),
        has_enum_entries: bit(15),
        companion_object_name: decoded.companion_object_name.take(),
        ..KotlinClassInfo::default()
    }
}

/// Read `@Metadata` into `stub`, also passing the JVM methods the structural
/// class-file reader discarded (`ACC_SYNTHETIC` or `ACC_BRIDGE`) so
/// reconciliation never pairs their metadata onto a visible sibling or
/// resurrects them as metadata-only members.
pub fn enrich_class_stub_with_kotlin_metadata_with_discarded(
    stub: &mut ClassStub,
    meta: MetadataAnnotation,
    discarded: &[DiscardedJvmMethod],
) {
    let decoded = decode_payload(&meta);
    let container = u8::try_from(meta.kind).unwrap_or(0);
    // A class (`k = 1`) whose payload is missing or does not decode has lost
    // its class-level facts; they are unknown, not empty.
    let metadata_undecoded = match &decoded {
        Err(_) => true,
        Ok(payload) => meta.kind == 1 && !matches!(payload, Payload::Class(_)),
    };
    let payload = decoded.unwrap_or(Payload::Nothing);
    let (mut info, functions, properties, constructors, is_package) = match payload {
        Payload::Class(mut decoded) => {
            let info = KotlinClassInfo {
                container,
                metadata_undecoded: false,
                ..class_info_from_decoded(&mut decoded)
            };
            let functions = std::mem::take(&mut decoded.functions);
            let properties = std::mem::take(&mut decoded.properties);
            let constructors = std::mem::take(&mut decoded.constructors);
            (info, functions, properties, constructors, false)
        }
        Payload::Package(package) => {
            let info = KotlinClassInfo {
                container,
                is_file_facade: matches!(meta.kind, 2 | 4 | 5),
                metadata_undecoded,
                module_name: package.module_name,
                type_aliases: package.type_aliases,
                ..KotlinClassInfo::default()
            };
            (
                info,
                package.functions,
                package.properties,
                Vec::new(),
                true,
            )
        }
        Payload::MultifileFacade(parts) => {
            let info = KotlinClassInfo {
                container,
                is_file_facade: matches!(meta.kind, 2 | 4 | 5),
                metadata_undecoded,
                multifile_parts: parts,
                ..KotlinClassInfo::default()
            };
            (info, Vec::new(), Vec::new(), Vec::new(), false)
        }
        Payload::Nothing => {
            let info = KotlinClassInfo {
                container,
                is_file_facade: matches!(meta.kind, 2 | 4 | 5),
                metadata_undecoded,
                ..KotlinClassInfo::default()
            };
            (info, Vec::new(), Vec::new(), Vec::new(), false)
        }
    };
    info.metadata_version = meta.version;
    info.extra_int = meta.extra_int as u32;
    info.package_name = meta
        .package_name
        .filter(|p| !p.is_empty())
        .map(|p| SmolStr::new(p.replace('/', ".")));
    info.multifile_facade = meta
        .extra_string
        .filter(|_| meta.kind == 5)
        .map(|f| SmolStr::new(f.replace('/', ".")));
    stub.kotlin_info = Some(info);
    let mut relocations = descriptors::RelocationMap::default();
    if !functions.is_empty() || !properties.is_empty() {
        reconcile::enrich_members_with_relocations(
            stub,
            functions,
            properties,
            is_package,
            discarded,
            &mut relocations,
        );
    }
    if !constructors.is_empty() {
        reconcile::enrich_constructors_with_relocations(stub, constructors, &mut relocations);
    }
    if let Some(info) = &stub.kotlin_info
        && info.kind == KotlinClassKind::EnumClass
    {
        append_enum_entries(&mut stub.members, &stub.fqn, info);
    }
}

pub mod descriptors;
mod fragment;
pub mod reconcile;
pub(crate) use fragment::fragment_members;
pub use reconcile::DiscardedJvmMethod;
pub use reconcile::jvm_accessor_names;
pub(crate) use reconcile::{
    append_enum_entries, is_hidden_deprecated, stub_modality, type_nullability,
};
