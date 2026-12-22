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

use smol_str::{SmolStr, format_smolstr};

use crate::class_stub::{
    ClassStub, KotlinClassInfo, KotlinClassKind, MemberKind, MemberNullability, MemberSignature,
    MemberStub, Modality,
};
use crate::kotlin_model::{
    KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinModality, KotlinModifiers,
    KotlinProperty, KotlinPropertyRole, KotlinType, KotlinValueParameter,
};
use crate::kotlin_proto::{Ctx, DecodedClass, Flavor, NameTable, ProtoError, Reader};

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

/// Resolves a `@Metadata` message's string and class indices against its
/// `StringTableTypes` and `d2` (`JvmNameResolver`).
pub(crate) struct JvmNames<'d> {
    strings: &'d [String],
    records: Vec<Record>,
    /// Per string index, its record in `records`.
    by_index: Vec<u32>,
}

impl<'d> JvmNames<'d> {
    pub(crate) fn parse(types: &[u8], strings: &'d [String]) -> Result<Self, ProtoError> {
        let mut records = Vec::new();
        let mut by_index = Vec::new();
        let mut r = Reader::new(types);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let msg = r.message(field, wire)?;
                    let (range, record) = parse_record(msg)?;
                    let at = u32::try_from(records.len()).map_err(|_| ProtoError::TooDeep)?;
                    let range = usize::try_from(range).unwrap_or(usize::MAX);
                    if by_index.len().saturating_add(range) > MAX_STRING_RECORDS {
                        return Err(ProtoError::TooDeep);
                    }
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
        })
    }

    fn get(&self, index: u32) -> Option<String> {
        let i = usize::try_from(index).ok()?;
        let record = self
            .by_index
            .get(i)
            .and_then(|r| self.records.get(*r as usize));
        let Some(record) = record else {
            return self.strings.get(i).cloned();
        };
        let mut string = match (&record.string, record.predefined) {
            (Some(s), _) => s.to_string(),
            (None, Some(p)) if (p as usize) < PREDEFINED_STRINGS.len() => {
                PREDEFINED_STRINGS[p as usize].to_string()
            }
            _ => self.strings.get(i)?.clone(),
        };
        if let Some((begin, end)) = record.substring {
            let chars: Vec<char> = string.chars().collect();
            if begin <= end && (end as usize) <= chars.len() {
                string = chars[begin as usize..end as usize].iter().collect();
            }
        }
        if let Some((from, to)) = record.replace
            && let (Some(from), Some(to)) = (char::from_u32(from), char::from_u32(to))
        {
            string = string.replace(from, &to.to_string());
        }
        match record.operation {
            1 => string = string.replace('$', "."),
            2 => {
                if string.chars().count() >= 2 {
                    let mut chars = string.chars();
                    chars.next();
                    chars.next_back();
                    string = chars.as_str().to_string();
                }
                string = string.replace('$', ".");
            }
            _ => {}
        }
        Some(string)
    }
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
pub(crate) fn class_id_to_stub(class_id: &str) -> SmolStr {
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
        self.get(index).map(SmolStr::from)
    }

    fn class_name(&self, index: u32) -> Option<SmolStr> {
        let name = self.get(index)?;
        Some(class_id_to_stub(&name))
    }
}

// ── Payload decoding ─────────────────────────────────────────────────────────

/// The payload of one `@Metadata` annotation.
enum Payload {
    Class(Box<DecodedClass>),
    Package(crate::kotlin_proto::DecodedPackage),
    MultifileFacade(Vec<SmolStr>),
    Nothing,
}

fn decode_payload(meta: &MetadataAnnotation) -> Result<Payload, ProtoError> {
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
            if meta.kind == 1 {
                Ok(Payload::Class(Box::new(ctx.decode_class(rest)?)))
            } else {
                Ok(Payload::Package(ctx.decode_package(rest)?))
            }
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

/// The class-level facts of a decoded `ProtoBuf.Class`, shared by the
/// class-file, built-ins and klib readers.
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
        value_class: decoded
            .value_class_property
            .take()
            .zip(decoded.value_class_type.take()),
        annotations: std::mem::take(&mut decoded.annotations),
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

/// Read `@Metadata` into `stub`: the class-level Kotlin facts, and each
/// Kotlin declaration attached to the JVM members it compiles to. Metadata
/// that fails to decode leaves the members as the class file gave them.
pub fn enrich_class_stub_with_kotlin_metadata(stub: &mut ClassStub, meta: MetadataAnnotation) {
    let decoded = decode_payload(&meta);
    let container = u8::try_from(meta.kind).unwrap_or(0);
    // A class (`k = 1`) whose payload is missing or does not decode has lost
    // its class-level facts; they are unknown, not empty.
    let metadata_undecoded = match &decoded {
        Err(_) => true,
        Ok(payload) => meta.kind == 1 && !matches!(payload, Payload::Class(_)),
    };
    let payload = decoded.unwrap_or(Payload::Nothing);
    let mut info = KotlinClassInfo {
        container,
        is_file_facade: matches!(meta.kind, 2 | 4 | 5),
        metadata_undecoded,
        ..KotlinClassInfo::default()
    };
    match payload {
        Payload::Class(mut decoded) => {
            info = KotlinClassInfo {
                container,
                metadata_undecoded: false,
                ..class_info_from_decoded(&mut decoded)
            };
            enrich_members(stub, &decoded.functions, &decoded.properties, false);
            enrich_constructors(stub, decoded.constructors);
        }
        Payload::Package(package) => {
            info.module_name = package.module_name;
            info.type_aliases = package.type_aliases;
            enrich_members(stub, &package.functions, &package.properties, true);
        }
        Payload::MultifileFacade(parts) => info.multifile_parts = parts,
        Payload::Nothing => {}
    }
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
}

// ── Member matching ──────────────────────────────────────────────────────────

/// The stub modality a Kotlin modality maps to.
pub(crate) fn stub_modality(modality: KotlinModality) -> Modality {
    match modality {
        KotlinModality::Final => Modality::Final,
        KotlinModality::Open => Modality::Open,
        KotlinModality::Abstract => Modality::Abstract,
        KotlinModality::Sealed => Modality::Sealed,
    }
}

/// The member nullability a Kotlin type gives its declaration: a flexible
/// type is a platform type.
pub(crate) fn type_nullability(ty: &KotlinType) -> MemberNullability {
    if ty.flexible_upper_bound.is_some() {
        MemberNullability::Unknown
    } else if ty.nullable {
        MemberNullability::Nullable
    } else {
        MemberNullability::NonNull
    }
}

/// The JVM getter and setter names Kotlin gives a property named `name`:
/// `isOpen` keeps `isOpen` and sets through `setOpen`, while `size` becomes
/// `getSize` and `setSize`.
pub(crate) fn jvm_accessor_names(name: &str) -> (SmolStr, SmolStr) {
    let is_prefixed = name
        .strip_prefix("is")
        .is_some_and(|rest| rest.chars().next().is_some_and(|c| !c.is_ascii_lowercase()));
    if is_prefixed {
        (
            SmolStr::from(name),
            SmolStr::from(format!("set{}", &name[2..])),
        )
    } else {
        (
            SmolStr::from(format!("get{}", capitalize(name))),
            SmolStr::from(format!("set{}", capitalize(name))),
        )
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
    }
}

/// How many parameters a JVM descriptor declares.
fn descriptor_arity(desc: &str) -> Option<usize> {
    let inner = desc.strip_prefix('(')?.split(')').next()?;
    let mut count = 0;
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => continue,
            'L' => {
                chars.by_ref().find(|c| *c == ';')?;
            }
            'Z' | 'B' | 'C' | 'S' | 'I' | 'J' | 'F' | 'D' => {}
            _ => return None,
        }
        count += 1;
    }
    Some(count)
}

/// Whether `member` is the static `<name>-impl` a value class compiles the
/// instance function `func` to.
fn is_value_class_impl(member: &MemberStub, func: &KotlinFunction) -> bool {
    matches!(
        member.kind,
        MemberKind::Method {
            is_static: true,
            ..
        }
    ) && func.receiver.is_none()
        && member
            .name
            .strip_suffix("-impl")
            .is_some_and(|name| name == func.name)
}

fn is_method(m: &MemberStub) -> bool {
    matches!(m.kind, MemberKind::Method { .. })
}

struct AmbiguousArity;

/// The index of the unclaimed member `matches` picks: the one whose name
/// and descriptor equal `signature`'s, else the only one of `name` with the
/// JVM arity `arity`, else none.
fn find_member(
    members: &[MemberStub],
    claimed: &[bool],
    signature: Option<&crate::kotlin_model::JvmMemberSignature>,
    name: &str,
    arity: usize,
    kind: impl Fn(&MemberStub) -> bool,
) -> Result<Option<usize>, AmbiguousArity> {
    let open = |i: &usize| !claimed[*i] && kind(&members[*i]);
    if let Some(sig) = signature {
        let exact = (0..members.len())
            .filter(open)
            .find(|&i| members[i].name == sig.name && members[i].jvm_descriptor == sig.desc);
        if exact.is_some() {
            return Ok(exact);
        }
    }
    let wanted = signature.map_or(name, |s| s.name.as_str());
    let mut by_arity = (0..members.len()).filter(open).filter(|&i| {
        members[i].name == wanted
            && descriptor_arity(&members[i].jvm_descriptor)
                .unwrap_or(members[i].signature.param_types.len())
                == arity
    });
    let first = by_arity.next();
    // Two members of one name and arity can't be told apart without a
    // descriptor; neither is guessed.
    if by_arity.next().is_some() {
        Err(AmbiguousArity)
    } else {
        Ok(first)
    }
}

/// The JVM parameter count a function compiles to: its context receivers
/// and parameters, its receiver, its value parameters and a `suspend`
/// function's continuation.
fn function_arity(f: &KotlinFunction) -> usize {
    f.context_receivers.len()
        + f.context_parameters.len()
        + usize::from(f.receiver.is_some())
        + f.value_parameters.len()
        + usize::from(f.modifiers.contains(KotlinModifiers::SUSPEND))
}

/// The nullability of each JVM parameter of `func`: its context receivers
/// and context parameters, its extension receiver, its value parameters,
/// and, for a `suspend` function, the trailing `Continuation`.
fn jvm_param_nullability(func: &KotlinFunction) -> Vec<MemberNullability> {
    func.context_receivers
        .iter()
        .chain(func.context_parameters.iter().map(|p| &p.ty))
        .chain(func.receiver.iter())
        .chain(func.value_parameters.iter().map(|p| &p.ty))
        .map(type_nullability)
        .chain(
            func.modifiers
                .contains(KotlinModifiers::SUSPEND)
                .then_some(MemberNullability::NonNull),
        )
        .collect()
}

fn enrich_members(
    stub: &mut ClassStub,
    functions: &[KotlinFunction],
    props: &[KotlinProperty],
    package: bool,
) {
    let mut claimed = vec![false; stub.members.len()];

    // ── Functions ─────────────────────────────────────────────────────────
    // Metadata is authoritative for Kotlin-level visibility and modality:
    // an `inline` function is emitted `private` on the JVM even when it is
    // public in Kotlin (`kotlin.Result.Companion.success`).
    for func in functions {
        let index = find_member(
            &stub.members,
            &claimed,
            func.jvm_signature.as_ref(),
            &func.name,
            function_arity(func),
            is_method,
        )
        // A value class compiles its member `f` to a static `f-impl` taking
        // the receiver first. That method is no member Kotlin names `f`, so
        // the function is kept as a member typed from its metadata, which a
        // Kotlin call `result.getOrNull()` finds.
        .map(|found| found.filter(|&i| !is_value_class_impl(&stub.members[i], func)));
        match index {
            Err(AmbiguousArity) => continue,
            Ok(Some(i)) => {
                let info = KotlinMemberInfo::Function(Box::new(func.clone()));
                claimed[i] = true;
                let member = &mut stub.members[i];
                member.visibility = crate::class_stub::Visibility::from_kotlin(func.visibility);
                member.modality = stub_modality(func.modality);
                member.nullability = type_nullability(&func.return_type);
                let params = jvm_param_nullability(func);
                if params.len() == member.signature.param_types.len() {
                    member.param_nullability = params;
                    let prefix = func.context_receivers.len()
                        + func.context_parameters.len()
                        + usize::from(func.receiver.is_some());
                    fill_parameter_names(&mut member.signature, prefix, &func.value_parameters);
                }
                member.kotlin_info = Some(info);
            }
            // A function with no class-file method of its own, such as an
            // `@InlineOnly` one some compilers leave out: kept, typed from
            // its metadata, so Kotlin callers still find it.
            Ok(None) => {
                stub.members
                    .push(metadata_function_member(func.clone(), package));
                claimed.push(true);
            }
        }
    }

    // ── `$default` bridges ────────────────────────────────────────────────
    for (i, member) in stub.members.iter_mut().enumerate() {
        if claimed[i] || member.kotlin_info.is_some() {
            continue;
        }
        if let Some(of) = member.name.strip_suffix("$default")
            && functions
                .iter()
                .any(|f| f.name == of && f.value_parameters.iter().any(|p| p.declares_default))
        {
            member.kotlin_info = Some(KotlinMemberInfo::DefaultBridge {
                of: SmolStr::new(of),
            });
            claimed[i] = true;
        }
    }

    // ── Properties ────────────────────────────────────────────────────────
    for prop in props {
        add_property(stub, &mut claimed, prop, package);
    }
}

/// Add the property member `prop` declares, linked to the class file's own
/// getter, setter and backing field (REQ-9890), each of which names the
/// property back.
fn add_property(
    stub: &mut ClassStub,
    claimed: &mut Vec<bool>,
    prop: &KotlinProperty,
    package: bool,
) {
    let (default_getter, default_setter) = jvm_accessor_names(&prop.name);
    let receiver = usize::from(prop.receiver.is_some())
        + prop.context_receivers.len()
        + prop.context_parameters.len();
    let getter = prop.getter.as_ref().and_then(|_| {
        find_member(
            &stub.members,
            claimed,
            prop.jvm.getter.as_ref(),
            &default_getter,
            receiver,
            is_method,
        )
        .ok()
        .flatten()
    });
    let setter = prop.setter.as_ref().and_then(|_| {
        find_member(
            &stub.members,
            claimed,
            prop.jvm.setter.as_ref(),
            &default_setter,
            receiver + 1,
            is_method,
        )
        .ok()
        .flatten()
    });
    let field_name = prop
        .jvm
        .field
        .as_ref()
        .map_or(prop.name.as_str(), |f| f.name.as_str());
    let backing_field = (0..stub.members.len()).find(|&i| {
        let m = &stub.members[i];
        !claimed[i]
            && matches!(m.kind, MemberKind::Field { .. })
            && m.name == field_name
            && prop
                .jvm
                .field
                .as_ref()
                .is_none_or(|f| m.jvm_descriptor.is_empty() || m.jvm_descriptor == f.desc)
    });

    // The property's JVM type is the getter's return type, or the backing
    // field's type when there is no getter, such as for `const val`.
    let typed_by = getter.or(backing_field);
    let (return_type, deprecation) =
        typed_by.map_or((None, crate::class_stub::Deprecation::None), |i| {
            let m = &stub.members[i];
            (m.signature.return_type.clone(), m.deprecation)
        });
    for (slot, role) in [
        (getter, KotlinPropertyRole::Getter),
        (setter, KotlinPropertyRole::Setter),
        (backing_field, KotlinPropertyRole::BackingField),
    ] {
        if let Some(i) = slot {
            claimed[i] = true;
            let ty = type_nullability(&prop.return_type);
            let member = &mut stub.members[i];
            match role {
                KotlinPropertyRole::Setter => {
                    if let Some(last) = member.signature.param_types.len().checked_sub(1) {
                        let mut params = vec![MemberNullability::Unknown; last];
                        params.push(ty);
                        member.param_nullability = params;
                    }
                }
                _ => member.nullability = ty,
            }
            member.kotlin_info = Some(KotlinMemberInfo::PropertyPart {
                property: prop.name.clone(),
                role,
            });
        }
    }
    let name_of = |slot: Option<usize>| slot.map(|i| stub.members[i].name.clone());
    let is_static = package
        || backing_field.is_some_and(|i| {
            matches!(
                stub.members[i].kind,
                MemberKind::Field {
                    is_static: true,
                    ..
                }
            )
        });
    let member = MemberStub {
        name: prop.name.clone(),
        kind: MemberKind::Property {
            is_static,
            is_var: prop.is_var(),
            is_const: prop.modifiers.contains(KotlinModifiers::CONST),
            is_lateinit: prop.modifiers.contains(KotlinModifiers::LATEINIT),
            getter: name_of(getter),
            setter: name_of(setter),
            backing_field: name_of(backing_field),
        },
        visibility: crate::class_stub::Visibility::from_kotlin(prop.visibility),
        modality: stub_modality(prop.modality),
        signature: MemberSignature {
            return_type,
            ..MemberSignature::default()
        },
        nullability: type_nullability(&prop.return_type),
        // A property is deprecated when the accessor it reads through is.
        deprecation,
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop.clone()))),
        ..MemberStub::default()
    };
    stub.members.push(member);
    claimed.push(true);
}

fn fill_parameter_names(
    signature: &mut MemberSignature,
    prefix: usize,
    parameters: &[KotlinValueParameter],
) {
    let mut names = std::mem::take(&mut signature.param_names).into_vec();
    names.resize(signature.param_types.len(), None);
    for (slot, parameter) in names.iter_mut().skip(prefix).zip(parameters) {
        slot.get_or_insert_with(|| parameter.name.clone());
    }
    signature.param_names = names.into_boxed_slice();
}

/// Attach each metadata constructor to the class file's `<init>` its JVM
/// signature names. A constructor metadata describes that the class file
/// lacks, as a `.kotlin_builtins` one, is added; a class file's `<init>`
/// metadata doesn't describe, as a synthetic `$default` one, is left as it
/// is.
fn enrich_constructors(stub: &mut ClassStub, constructors: Vec<KotlinConstructor>) {
    let is_ctor = |m: &MemberStub| matches!(m.kind, MemberKind::Constructor { .. });
    let has_class_file_ctor = stub.members.iter().any(is_ctor);
    let mut claimed = vec![false; stub.members.len()];
    let inner = usize::from(stub.is_inner);
    for ctor in constructors {
        let arity = ctor.value_parameters.len() + inner;
        let index = find_member(
            &stub.members,
            &claimed,
            ctor.jvm_signature.as_ref(),
            "<init>",
            arity,
            is_ctor,
        )
        .ok()
        .flatten();
        let visibility = crate::class_stub::Visibility::from_kotlin(ctor.visibility);
        let params = &ctor.value_parameters;
        match index {
            Some(i) => {
                claimed[i] = true;
                let member = &mut stub.members[i];
                member.visibility = visibility;
                if member.signature.param_types.len() == arity {
                    fill_parameter_names(&mut member.signature, inner, params);
                }
                member.kotlin_info = Some(KotlinMemberInfo::Constructor(Box::new(ctor)));
            }
            None if !has_class_file_ctor => {
                stub.members.push(MemberStub {
                    name: SmolStr::new("<init>"),
                    kind: MemberKind::Constructor { is_vararg: false },
                    visibility,
                    modality: Modality::Final,
                    kotlin_info: Some(KotlinMemberInfo::Constructor(Box::new(ctor))),
                    ..MemberStub::default()
                });
                claimed.push(true);
            }
            None => {}
        }
    }
}

/// A member typed from a Kotlin function's metadata alone: its parameters
/// are its extension receiver, then its value parameters, each with the
/// nullability its Kotlin type states.
fn metadata_function_member(func: KotlinFunction, is_static: bool) -> MemberStub {
    let params: Vec<&KotlinType> = func
        .receiver
        .iter()
        .chain(func.value_parameters.iter().map(|p| &p.ty))
        .collect();
    MemberStub {
        name: func.name.clone(),
        kind: MemberKind::Method {
            is_static,
            is_default: false,
            is_vararg: func
                .value_parameters
                .last()
                .is_some_and(|p| p.vararg_element_type.is_some()),
        },
        visibility: crate::class_stub::Visibility::from_kotlin(func.visibility),
        modality: stub_modality(func.modality),
        signature: MemberSignature {
            type_params: crate::kotlin_builtins::erased_type_params(&func.type_parameters),
            param_types: params
                .iter()
                .map(|t| crate::kotlin_builtins::erased_type_ref(t))
                .collect(),
            param_names: func
                .receiver
                .iter()
                .map(|_| None)
                .chain(func.value_parameters.iter().map(|p| Some(p.name.clone())))
                .collect(),
            return_type: Some(crate::kotlin_builtins::erased_type_ref(&func.return_type)),
            throws: Vec::new(),
        },
        nullability: type_nullability(&func.return_type),
        param_nullability: params.iter().map(|t| type_nullability(t)).collect(),
        kotlin_info: Some(KotlinMemberInfo::Function(Box::new(func))),
        ..MemberStub::default()
    }
}

/// The members a fragment declaration with no class file — a
/// `.kotlin_builtins` or klib class or package — has: one per function,
/// constructor and property, typed from Kotlin metadata alone.
pub(crate) fn fragment_members(
    functions: Vec<KotlinFunction>,
    properties: Vec<KotlinProperty>,
    constructors: Vec<KotlinConstructor>,
    is_static: bool,
) -> Vec<MemberStub> {
    let mut members = Vec::new();
    for ctor in constructors {
        members.push(MemberStub {
            name: SmolStr::new("<init>"),
            kind: MemberKind::Constructor {
                is_vararg: ctor
                    .value_parameters
                    .last()
                    .is_some_and(|p| p.vararg_element_type.is_some()),
            },
            visibility: crate::class_stub::Visibility::from_kotlin(ctor.visibility),
            modality: Modality::Final,
            signature: MemberSignature {
                param_types: ctor
                    .value_parameters
                    .iter()
                    .map(|p| crate::kotlin_builtins::erased_type_ref(&p.ty))
                    .collect(),
                ..MemberSignature::default()
            },
            kotlin_info: Some(KotlinMemberInfo::Constructor(Box::new(ctor))),
            ..MemberStub::default()
        });
    }
    for func in functions {
        members.push(metadata_function_member(func, is_static));
    }
    for prop in properties {
        members.push(MemberStub {
            name: prop.name.clone(),
            kind: MemberKind::Property {
                is_static,
                is_var: prop.is_var(),
                is_const: prop.modifiers.contains(KotlinModifiers::CONST),
                is_lateinit: prop.modifiers.contains(KotlinModifiers::LATEINIT),
                getter: None,
                setter: None,
                backing_field: None,
            },
            visibility: crate::class_stub::Visibility::from_kotlin(prop.visibility),
            modality: stub_modality(prop.modality),
            signature: MemberSignature {
                return_type: Some(crate::kotlin_builtins::erased_type_ref(&prop.return_type)),
                ..MemberSignature::default()
            },
            nullability: type_nullability(&prop.return_type),
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop))),
            ..MemberStub::default()
        });
    }
    members
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class_stub::{TypeRef, Visibility};
    use crate::kotlin_model::KotlinVisibility;
    use crate::kotlin_model::{
        JvmMemberSignature, JvmPropertySignature, KotlinAccessor, KotlinMemberKind,
    };

    #[test]
    fn utf8_mode_marker_is_stripped() {
        let s = "\u{0000}\u{0008}\u{0066}".to_string();
        let bytes = decode_proto_bytes(&[s]);
        assert_eq!(bytes, vec![0x08, 0x66]);
    }

    #[test]
    fn decode_proto_bytes_empty() {
        assert!(decode_proto_bytes(&[]).is_empty());
    }

    #[test]
    fn a_truncated_eight_to_seven_payload_does_not_panic() {
        for len in 0..20 {
            let s: String = std::iter::repeat_n('\u{7f}', len).collect();
            let _ = decode_proto_bytes(&[s]);
        }
    }

    #[test]
    fn class_ids_convert_to_the_stub_convention() {
        assert_eq!(
            class_id_to_stub("kotlin/collections/Map.Entry"),
            "kotlin.collections.Map$Entry"
        );
        assert_eq!(class_id_to_stub("Foo"), "Foo");
        assert_eq!(class_id_to_stub("a/B.C.D"), "a.B$C$D");
    }

    fn record(msg: &mut Vec<u8>, fields: &[(u32, u64)]) {
        let mut body = Vec::new();
        for (f, v) in fields {
            body.push((f << 3) as u8);
            body.push(*v as u8);
        }
        msg.push(0x0a);
        msg.push(body.len() as u8);
        msg.extend(body);
    }

    /// A predefined index names a core class without a pool entry, and
    /// `INTERNAL_TO_CLASS_ID` turns `$` into `.`; a range repeats one record.
    #[test]
    fn the_jvm_name_resolver_applies_records() {
        let mut types = Vec::new();
        record(&mut types, &[(2, 8)]); // predefined kotlin/Int
        record(&mut types, &[(1, 2), (3, 1)]); // range 2, INTERNAL_TO_CLASS_ID
        let pool = vec![
            String::new(),
            "a/Outer$Inner".to_string(),
            "b/X$Y".to_string(),
        ];
        let names = JvmNames::parse(&types, &pool).unwrap();
        assert_eq!(names.class_name(0).as_deref(), Some("kotlin.Int"));
        assert_eq!(names.class_name(1).as_deref(), Some("a.Outer$Inner"));
        assert_eq!(names.class_name(2).as_deref(), Some("b.X$Y"));
        let mut transforms = Vec::new();
        record(&mut transforms, &[(4, 1), (4, 8), (5, 58), (5, 47), (3, 2)]);
        let pool2 = vec!["!La:B$C;!".to_owned()];
        let transformed = JvmNames::parse(&transforms, &pool2).unwrap();
        assert_eq!(transformed.class_name(0).as_deref(), Some("a.B$C"));
        let plain = JvmNames::parse(&[], &pool).unwrap();
        assert_eq!(plain.string(2).as_deref(), Some("b/X$Y"));
    }

    #[test]
    fn a_hostile_range_is_rejected() {
        let mut types = vec![0x0a, 0x06, 0x08, 0xff, 0xff, 0xff, 0xff, 0x0f];
        types.truncate(8);
        let pool: Vec<String> = Vec::new();
        assert!(JvmNames::parse(&types, &pool).is_err());
    }

    #[test]
    fn jvm_accessor_names_follow_kotlin_naming() {
        assert_eq!(jvm_accessor_names("ßeta").0, "getßeta");
        assert_eq!(jvm_accessor_names("isüber").0, "isüber");
        assert_eq!(
            jvm_accessor_names("size"),
            ("getSize".into(), "setSize".into())
        );
        assert_eq!(
            jvm_accessor_names("isOpen"),
            ("isOpen".into(), "setOpen".into())
        );
        assert_eq!(
            jvm_accessor_names("island"),
            ("getIsland".into(), "setIsland".into())
        );
    }

    fn method(name: &str, desc: &str, params: Vec<TypeRef>) -> MemberStub {
        MemberStub {
            name: name.into(),
            visibility: Visibility::Public,
            jvm_descriptor: desc.into(),
            signature: MemberSignature {
                param_types: params,
                ..MemberSignature::default()
            },
            ..MemberStub::default()
        }
    }

    fn function(
        name: &str,
        vis: KotlinVisibility,
        desc: Option<&str>,
        params: usize,
    ) -> KotlinFunction {
        KotlinFunction {
            name: name.into(),
            visibility: vis,
            modality: KotlinModality::Final,
            member_kind: KotlinMemberKind::Declaration,
            modifiers: KotlinModifiers::default(),
            type_parameters: Vec::new(),
            receiver: None,
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            value_parameters: (0..params)
                .map(|i| KotlinValueParameter {
                    name: format_smolstr!("p{i}"),
                    ty: KotlinType::class("kotlin.Int"),
                    vararg_element_type: None,
                    declares_default: false,
                    crossinline: false,
                    noinline: false,
                    annotations: Vec::new(),
                })
                .collect(),
            return_type: KotlinType::class("kotlin.Unit"),
            contract: None,
            jvm_signature: desc.map(|d| JvmMemberSignature {
                name: name.into(),
                desc: d.into(),
            }),
            annotations: Vec::new(),
        }
    }

    #[test]
    fn a_default_argument_links_its_bridge() {
        let mut stub = ClassStub::new("p.K".into());
        stub.members
            .push(method("call$default", "(IILjava/lang/Object;)V", vec![]));
        let mut f = function("call", KotlinVisibility::Public, Some("(I)V"), 1);
        f.value_parameters[0].declares_default = true;
        enrich_members(&mut stub, &[f], &[], true);
        assert!(
            matches!(&stub.members[0].kotlin_info, Some(KotlinMemberInfo::DefaultBridge { of }) if of=="call")
        );
    }

    /// Each metadata function sets the visibility of its own overload, read
    /// by its JVM descriptor: okhttp's public `start(int)` stays public beside
    /// the private `start(InetSocketAddress)`.
    #[test]
    fn a_function_marks_its_own_overload_by_descriptor() {
        let mut stub = ClassStub::new(SmolStr::from("test.Server"));
        stub.members
            .push(method("start", "(I)V", vec![TypeRef::simple("int")]));
        stub.members.push(method(
            "start",
            "(Ljava/net/InetSocketAddress;)V",
            vec![TypeRef::simple("java.net.InetSocketAddress")],
        ));
        let functions = vec![
            function("start", KotlinVisibility::Public, Some("(I)V"), 1),
            function(
                "start",
                KotlinVisibility::Private,
                Some("(Ljava/net/InetSocketAddress;)V"),
                1,
            ),
        ];
        enrich_members(&mut stub, &functions, &[], false);
        assert_eq!(stub.members[0].visibility, Visibility::Public);
        assert_eq!(stub.members[1].visibility, Visibility::Private);
        assert_eq!(stub.members.len(), 2, "no member is added");
    }

    /// An `internal` function keeps Kotlin's `internal`, which the JVM
    /// writes `public` under a mangled name.
    #[test]
    fn an_internal_function_is_internal_under_its_mangled_name() {
        let mut stub = ClassStub::new(SmolStr::from("test.Box"));
        stub.members.push(method("open$lib", "()V", Vec::new()));
        let mut f = function("open", KotlinVisibility::Internal, Some("()V"), 0);
        f.jvm_signature = Some(JvmMemberSignature {
            name: "open$lib".into(),
            desc: "()V".into(),
        });
        enrich_members(&mut stub, &[f], &[], false);
        assert_eq!(stub.members[0].visibility, Visibility::Internal);
        assert!(matches!(
            &stub.members[0].kotlin_info,
            Some(KotlinMemberInfo::Function(f)) if f.name == "open"
        ));
    }

    /// Two overloads of one arity with no descriptor are not guessed.
    #[test]
    fn ambiguous_arity_claims_nothing() {
        let mut stub = ClassStub::new(SmolStr::from("test.S"));
        stub.members
            .push(method("f", "(I)V", vec![TypeRef::simple("int")]));
        stub.members
            .push(method("f", "(J)V", vec![TypeRef::simple("long")]));
        enrich_members(
            &mut stub,
            &[function("f", KotlinVisibility::Internal, None, 1)],
            &[],
            true,
        );
        assert_eq!(stub.members.len(), 2);
        assert!(stub.members[0].kotlin_info.is_none());
        assert!(stub.members[1].kotlin_info.is_none());
    }

    fn property(name: &str, var: bool, getter: Option<(&str, &str)>) -> KotlinProperty {
        let accessor = KotlinAccessor {
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            is_not_default: false,
            is_external: false,
            is_inline: false,
        };
        KotlinProperty {
            name: name.into(),
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            member_kind: KotlinMemberKind::Declaration,
            modifiers: KotlinModifiers::default().with(KotlinModifiers::VAR, var),
            type_parameters: Vec::new(),
            receiver: None,
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            return_type: KotlinType::class("kotlin.Int"),
            getter: Some(accessor.clone()),
            setter: var.then_some(accessor),
            setter_parameter: None,
            jvm: JvmPropertySignature {
                getter: getter.map(|(n, d)| JvmMemberSignature {
                    name: n.into(),
                    desc: d.into(),
                }),
                ..JvmPropertySignature::default()
            },
            annotations: Vec::new(),
        }
    }

    /// A decoded property becomes one property member linked to the class
    /// file's own getter and backing field, with the getter's type, and adds
    /// no synthetic duplicates (REQ-9890).
    #[test]
    fn decoded_property_links_to_the_class_file_members() {
        let mut stub = ClassStub::new(SmolStr::from("test.Box"));
        let int = TypeRef::simple("int");
        stub.members.push(MemberStub {
            name: "size".into(),
            kind: MemberKind::Field {
                is_static: false,
                is_volatile: false,
            },
            jvm_descriptor: "I".into(),
            signature: MemberSignature {
                return_type: Some(int.clone()),
                ..MemberSignature::default()
            },
            ..MemberStub::default()
        });
        stub.members.push(MemberStub {
            name: "getSize".into(),
            jvm_descriptor: "()I".into(),
            signature: MemberSignature {
                return_type: Some(int.clone()),
                ..MemberSignature::default()
            },
            ..MemberStub::default()
        });
        enrich_members(
            &mut stub,
            &[],
            &[property("size", false, Some(("getSize", "()I")))],
            false,
        );
        let properties: Vec<_> = stub
            .members
            .iter()
            .filter(|m| matches!(m.kind, MemberKind::Property { .. }))
            .collect();
        assert_eq!(properties.len(), 1);
        assert!(matches!(
            &properties[0].kind,
            MemberKind::Property { getter: Some(g), setter: None, backing_field: Some(f), is_var: false, .. }
                if g == "getSize" && f == "size"
        ));
        assert_eq!(properties[0].signature.return_type, Some(int));
        assert_eq!(properties[0].nullability, MemberNullability::NonNull);
        assert_eq!(
            stub.members.len(),
            3,
            "no synthetic field or accessor is added"
        );
        assert!(matches!(
            &stub.members[1].kotlin_info,
            Some(KotlinMemberInfo::PropertyPart {
                role: KotlinPropertyRole::Getter,
                ..
            })
        ));
    }

    /// `var x = 1` reads as a `var` with a setter.
    #[test]
    fn a_var_property_keeps_its_setter() {
        let mut stub = ClassStub::new(SmolStr::from("test.Box"));
        stub.members.push(method("getX", "()I", Vec::new()));
        stub.members
            .push(method("setX", "(I)V", vec![TypeRef::simple("int")]));
        enrich_members(&mut stub, &[], &[property("x", true, None)], false);
        assert!(matches!(
            &stub.members[2].kind,
            MemberKind::Property { is_var: true, getter: Some(g), setter: Some(s), .. }
                if g == "getX" && s == "setX"
        ));
    }

    fn ctor(vis: KotlinVisibility, desc: Option<&str>, params: usize) -> KotlinConstructor {
        KotlinConstructor {
            visibility: vis,
            is_secondary: false,
            value_parameters: function("<init>", vis, None, params).value_parameters,
            jvm_signature: desc.map(|d| JvmMemberSignature {
                name: "<init>".into(),
                desc: d.into(),
            }),
            annotations: Vec::new(),
        }
    }

    fn init(desc: &str, params: Vec<TypeRef>) -> MemberStub {
        MemberStub {
            kind: MemberKind::Constructor { is_vararg: false },
            ..method("<init>", desc, params)
        }
    }

    #[test]
    fn kotlin_metadata_constructors_do_not_duplicate_bytecode_init() {
        let mut stub = ClassStub::new(SmolStr::from("test.Box"));
        stub.members
            .push(init("(I)V", vec![TypeRef::simple("int")]));
        enrich_constructors(&mut stub, vec![ctor(KotlinVisibility::Public, None, 0)]);
        let ctors = stub
            .members
            .iter()
            .filter(|m| matches!(m.kind, MemberKind::Constructor { .. }))
            .count();
        assert_eq!(ctors, 1);
    }

    /// Overloaded constructors of one arity are told apart by descriptor,
    /// whatever order the class file lists them in.
    #[test]
    fn overloaded_constructors_match_by_descriptor() {
        let mut stub = ClassStub::new(SmolStr::from("test.Client"));
        stub.members.push(init(
            "(Ljava/lang/String;)V",
            vec![TypeRef::simple("java.lang.String")],
        ));
        stub.members
            .push(init("(I)V", vec![TypeRef::simple("int")]));
        enrich_constructors(
            &mut stub,
            vec![
                ctor(KotlinVisibility::Internal, Some("(I)V"), 1),
                ctor(KotlinVisibility::Public, Some("(Ljava/lang/String;)V"), 1),
            ],
        );
        assert_eq!(stub.members[0].visibility, Visibility::Public);
        assert_eq!(stub.members[1].visibility, Visibility::Internal);
    }

    /// An `inner class` constructor's descriptor keeps the enclosing
    /// instance, as the class file's own does.
    #[test]
    fn an_inner_class_constructor_matches_its_descriptor() {
        let mut stub = ClassStub::new(SmolStr::from("test.Outer$Inner"));
        stub.is_inner = true;
        stub.members
            .push(init("(Ltest/Outer;I)V", vec![TypeRef::simple("int")]));
        enrich_constructors(
            &mut stub,
            vec![ctor(
                KotlinVisibility::Internal,
                Some("(Ltest/Outer;I)V"),
                1,
            )],
        );
        assert_eq!(stub.members[0].visibility, Visibility::Internal);
        assert!(stub.members[0].kotlin_info.is_some());
    }

    #[test]
    fn package_members_without_jvm_artifacts_are_static() {
        let mut stub = ClassStub::new("pkg.Part".into());
        enrich_members(
            &mut stub,
            &[function("f", KotlinVisibility::Public, None, 0)],
            &[property("p", false, None)],
            true,
        );
        assert!(matches!(
            stub.members[0].kind,
            MemberKind::Method {
                is_static: true,
                ..
            }
        ));
        assert!(matches!(
            stub.members[1].kind,
            MemberKind::Property {
                is_static: true,
                ..
            }
        ));
    }

    #[test]
    fn enrich_class_stub_basic() {
        let mut stub = ClassStub::new(SmolStr::from("test.Test"));
        enrich_class_stub_with_kotlin_metadata(
            &mut stub,
            MetadataAnnotation {
                kind: 1,
                version: [2, 4, 0],
                ..MetadataAnnotation::default()
            },
        );
        let info = stub.kotlin_info.unwrap();
        assert_eq!(info.kind, KotlinClassKind::Class);
        assert_eq!(info.metadata_version, [2, 4, 0]);
        assert!(!info.is_data);
    }

    /// A class whose `@Metadata` carries no payload or does not decode has
    /// lost its class-level facts, so they are recorded as unknown; a file
    /// facade has none to lose.
    #[test]
    fn undecodable_class_metadata_is_recorded() {
        let enriched = |meta: MetadataAnnotation| {
            let mut stub = ClassStub::new(SmolStr::from("test.Test"));
            enrich_class_stub_with_kotlin_metadata(&mut stub, meta);
            stub.kotlin_info.unwrap()
        };
        let empty = enriched(MetadataAnnotation {
            kind: 1,
            ..MetadataAnnotation::default()
        });
        assert!(empty.metadata_undecoded, "empty class payload");
        let garbage = enriched(MetadataAnnotation {
            kind: 1,
            data1: vec!["garbage".into()],
            data2: vec!["Companion".into()],
            ..MetadataAnnotation::default()
        });
        assert!(garbage.metadata_undecoded, "garbage class payload");
        assert_eq!(garbage.companion_object_name, None);
        let facade = enriched(MetadataAnnotation {
            kind: 2,
            ..MetadataAnnotation::default()
        });
        assert!(!facade.metadata_undecoded, "file facade");
    }

    /// A multi-file facade lists its parts in `d1`, and a part names its
    /// facade in `xs`.
    #[test]
    fn multifile_facades_and_parts_link() {
        let mut facade = ClassStub::new(SmolStr::from("kotlin.collections.CollectionsKt"));
        enrich_class_stub_with_kotlin_metadata(
            &mut facade,
            MetadataAnnotation {
                kind: 4,
                data1: vec!["kotlin/collections/CollectionsKt___CollectionsKt".into()],
                ..MetadataAnnotation::default()
            },
        );
        let info = facade.kotlin_info.unwrap();
        assert!(info.is_file_facade);
        assert_eq!(
            info.multifile_parts,
            vec![SmolStr::new(
                "kotlin.collections.CollectionsKt___CollectionsKt"
            )]
        );
        let mut part = ClassStub::new(SmolStr::from(
            "kotlin.collections.CollectionsKt___CollectionsKt",
        ));
        enrich_class_stub_with_kotlin_metadata(
            &mut part,
            MetadataAnnotation {
                kind: 5,
                extra_string: Some("kotlin/collections/CollectionsKt".into()),
                ..MetadataAnnotation::default()
            },
        );
        assert_eq!(
            part.kotlin_info.unwrap().multifile_facade.as_deref(),
            Some("kotlin.collections.CollectionsKt")
        );
    }

    /// Garbage `d1` leaves the structural stub as the class file gave it.
    #[test]
    fn invalid_metadata_leaves_the_structural_stub() {
        let mut stub = ClassStub::new(SmolStr::from("test.Box"));
        stub.members.push(method("f", "()V", Vec::new()));
        let before = stub.members.clone();
        enrich_class_stub_with_kotlin_metadata(
            &mut stub,
            MetadataAnnotation {
                kind: 1,
                data1: vec!["\u{0}\u{ff}\u{ff}\u{ff}".into()],
                ..MetadataAnnotation::default()
            },
        );
        assert_eq!(stub.members, before);
        assert!(stub.kotlin_info.is_some());
    }

    #[test]
    fn descriptor_arity_counts_parameters() {
        assert_eq!(descriptor_arity("()V"), Some(0));
        assert_eq!(descriptor_arity("(I[JLjava/lang/String;[[La/B;)V"), Some(4));
        assert_eq!(descriptor_arity("(Lbroken"), None);
    }
}
