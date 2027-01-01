// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A bounds-checked decoder for Kotlin's metadata protobuf messages
//! (`core/metadata/src/metadata.proto` and its JVM, built-ins and klib
//! extensions), shared by `@kotlin.Metadata`, `.kotlin_builtins` and metadata
//! `.klib` fragments.
//!
//! Every read is checked: a varint longer than ten bytes, a length past the
//! buffer, a table index out of range, a type nested deeper than
//! [`MAX_DEPTH`] or a type-table cycle is an error, never a panic or an
//! unbounded allocation. An unknown field is skipped by its wire type. A
//! member whose message fails to decode is left out, and the caller keeps
//! the structural class-file stub for it.
//!
//! The decoder resolves every string, qualified-name and type-table
//! reference while it reads, so its output ([`vlie_binary_declarations::kotlin_model`]) holds
//! owned names and types only.

use std::cell::Cell;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use thiserror::Error;

use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinAccessor, KotlinAnnotation,
    KotlinAnnotationValue, KotlinClassifier, KotlinConstructor, KotlinContract,
    KotlinContractConstant, KotlinContractExpr, KotlinEffect, KotlinEffectKind, KotlinFunction,
    KotlinInvocationKind, KotlinMemberKind, KotlinModality, KotlinModifiers, KotlinProperty,
    KotlinType, KotlinTypeAlias, KotlinTypeParameter, KotlinTypeProjection, KotlinValueParameter,
    KotlinVariance, KotlinVisibility,
};

/// How deep a type, annotation or contract expression may nest before the
/// decoder gives up, which also stops a type table that refers to itself.
pub(crate) const MAX_DEPTH: u32 = 64;

// A shallow type table can still expand exponentially when entries share
// children. Bound expansion across the entire class, package or fragment.
const MAX_TYPES: usize = 65_536;

// A small wire representation can expand into millions of Vec slots.
const MAX_FIELDS: usize = 1 << 20;

/// Why a metadata message could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProtoError {
    /// The message ends inside a field.
    #[error("unexpected end of data")]
    Truncated,
    /// A varint requires more than 64 payload bits.
    #[error("varint overflow")]
    VarintOverflow,
    /// The field number is outside protobuf's 29-bit, nonzero range.
    #[error("invalid protobuf field number {0}")]
    InvalidField(u64),
    /// A field's wire type is one the schema can't hold.
    #[error("field {field}: unexpected wire type {wire}")]
    WireType {
        /// The field number.
        field: u32,
        /// The wire type found.
        wire: u8,
    },
    /// A wire type protobuf doesn't define, or a deprecated group.
    #[error("unsupported wire type {0}")]
    UnknownWireType(u8),
    /// Nesting past [`MAX_DEPTH`].
    #[error("nesting too deep")]
    TooDeep,
    /// The expanded type graph exceeds the class, package or fragment limit.
    #[error("too many expanded Kotlin types")]
    TooManyTypes,
    /// Repeated references expand too many type-table bytes.
    #[error("expanded Kotlin type table too large")]
    TypeTableTooLarge,
    /// A message or repeated index list has too many entries.
    #[error("too many Kotlin metadata fields")]
    TooManyFields,
    /// The resolved names of a JVM metadata payload exceed their budget.
    #[error("expanded Kotlin JVM names too large")]
    NamesTooLarge,
    /// Expanded Kotlin module package parts exceed the archive limit.
    #[error("Kotlin module mapping too large")]
    ModuleMappingTooLarge,
    /// A required field is missing.
    #[error("missing required field {0}")]
    Missing(&'static str),
}

pub(crate) const WIRE_VARINT: u8 = 0;
pub(crate) const WIRE_FIXED64: u8 = 1;
pub(crate) const WIRE_LEN: u8 = 2;
pub(crate) const WIRE_FIXED32: u8 = 5;

/// A cursor over one protobuf message.
#[derive(Clone)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    fields: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Reader {
            data,
            pos: 0,
            fields: 0,
        }
    }

    pub(crate) fn at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    /// The bytes not read yet.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or_default()
    }

    pub(crate) fn varint(&mut self) -> Result<u64, ProtoError> {
        let mut result: u64 = 0;
        for shift in (0..70).step_by(7) {
            let byte = *self.data.get(self.pos).ok_or(ProtoError::Truncated)?;
            self.pos += 1;
            if shift == 63 && byte > 1 {
                return Err(ProtoError::VarintOverflow);
            }
            result |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
        }
        Err(ProtoError::VarintOverflow)
    }

    /// A varint field read as protobuf's `int32`, whose negative values
    /// are written sign-extended to 64 bits.
    pub(crate) fn int32_field(&mut self, field: u32, wire: u8) -> Result<i32, ProtoError> {
        Ok(self.varint_field(field, wire)? as i64 as i32)
    }

    /// A varint field read as an `int32` index: a negative or oversized
    /// value reads as `u32::MAX`, which no table holds.
    pub(crate) fn index(&mut self) -> Result<u32, ProtoError> {
        Ok(u32::try_from(self.varint()?).unwrap_or(u32::MAX))
    }

    pub(crate) fn tag(&mut self) -> Result<(u32, u8), ProtoError> {
        if self.fields == MAX_FIELDS {
            return Err(ProtoError::TooManyFields);
        }
        self.fields += 1;
        let tag = self.varint()?;
        let field = tag >> 3;
        if !(1..(1 << 29)).contains(&field) {
            return Err(ProtoError::InvalidField(field));
        }
        let field = u32::try_from(field).map_err(|_| ProtoError::InvalidField(field))?;
        Ok((field, (tag & 0x7) as u8))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], ProtoError> {
        let end = self.pos.checked_add(len).ok_or(ProtoError::Truncated)?;
        let slice = self.data.get(self.pos..end).ok_or(ProtoError::Truncated)?;
        self.pos = end;
        Ok(slice)
    }

    pub(crate) fn bytes(&mut self) -> Result<&'a [u8], ProtoError> {
        let len = usize::try_from(self.varint()?).map_err(|_| ProtoError::Truncated)?;
        self.take(len)
    }

    pub(crate) fn fixed32(&mut self) -> Result<u32, ProtoError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn fixed64(&mut self) -> Result<u64, ProtoError> {
        let b = self.take(8)?;
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(b);
        Ok(u64::from_le_bytes(bytes))
    }

    pub(crate) fn skip(&mut self, wire: u8) -> Result<(), ProtoError> {
        match wire {
            WIRE_VARINT => self.varint().map(|_| ()),
            WIRE_FIXED64 => self.take(8).map(|_| ()),
            WIRE_LEN => self.bytes().map(|_| ()),
            WIRE_FIXED32 => self.take(4).map(|_| ()),
            other => Err(ProtoError::UnknownWireType(other)),
        }
    }

    /// A length-delimited sub-message, checking the field's wire type.
    pub(crate) fn message(&mut self, field: u32, wire: u8) -> Result<&'a [u8], ProtoError> {
        expect(field, wire, WIRE_LEN)?;
        self.bytes()
    }

    /// A varint field, checking its wire type.
    pub(crate) fn varint_field(&mut self, field: u32, wire: u8) -> Result<u64, ProtoError> {
        expect(field, wire, WIRE_VARINT)?;
        self.varint()
    }

    /// An `int32` index field, checking its wire type.
    pub(crate) fn index_field(&mut self, field: u32, wire: u8) -> Result<u32, ProtoError> {
        expect(field, wire, WIRE_VARINT)?;
        self.index()
    }

    /// A repeated varint field, packed or not, appended to `out`.
    pub(crate) fn repeated_index(
        &mut self,
        wire: u8,
        out: &mut Vec<u32>,
    ) -> Result<(), ProtoError> {
        match wire {
            WIRE_VARINT => {
                if out.len() >= MAX_FIELDS {
                    return Err(ProtoError::TooManyFields);
                }
                out.push(self.index()?);
            }
            WIRE_LEN => {
                let mut packed = Reader::new(self.bytes()?);
                while !packed.at_end() {
                    if out.len() >= MAX_FIELDS {
                        return Err(ProtoError::TooManyFields);
                    }
                    out.push(packed.index()?);
                }
            }
            other => return Err(ProtoError::UnknownWireType(other)),
        }
        Ok(())
    }
}

fn expect(field: u32, actual: u8, expected: u8) -> Result<(), ProtoError> {
    if actual == expected {
        Ok(())
    } else {
        Err(ProtoError::WireType {
            field,
            wire: actual,
        })
    }
}

/// Which metadata container a message comes from, which decides the
/// numbers its extension fields carry.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Flavor {
    /// A class file's `@kotlin.Metadata` (`JvmProtoBuf` extensions).
    Jvm,
    /// A `.kotlin_builtins` resource (`BuiltInsProtoBuf` extensions).
    Builtins,
    /// A metadata `.klib` fragment (`KlibMetadataProtoBuf` extensions).
    Klib,
}

impl Flavor {
    /// The extension field a declaration's annotations use in this flavor,
    /// beside the core annotation field newer compilers write.
    fn annotation_extension(self) -> Option<u32> {
        match self {
            Flavor::Jvm => None,
            Flavor::Builtins => Some(150),
            Flavor::Klib => Some(170),
        }
    }

    /// Whether `field` holds a type's or type parameter's annotations: the
    /// core field `100`, which the JVM's `typeAnnotation` extension shares,
    /// or this flavor's extension field.
    fn is_type_annotation_field(self, field: u32) -> bool {
        field == 100 || self.annotation_extension() == Some(field)
    }
}

/// The names a message's indices resolve against.
pub(crate) trait NameTable {
    /// The simple name or string at `index` (`name_id_in_table`,
    /// `string_id_in_table`).
    fn string(&self, index: u32) -> Option<SmolStr>;
    /// The class at `index` (`fq_name_id_in_table`), in the stub convention:
    /// the package dotted and nested classes joined by `$`.
    fn class_name(&self, index: u32) -> Option<SmolStr>;
    /// The raw Kotlin `ClassId` (`pkg/Outer$1.Inner$2`) when any class segment
    /// contains a literal `$`, or `None` for ordinary names.
    fn raw_class_name(&self, _index: u32) -> Option<SmolStr> {
        None
    }
}

/// A message's `TypeTable`: the types its `*_id` fields index.
#[derive(Clone, Default)]
struct TypeTable<'a> {
    types: Rc<[&'a [u8]]>,
    first_nullable: Option<usize>,
}

impl<'a> TypeTable<'a> {
    fn parse(msg: &'a [u8]) -> Result<Self, ProtoError> {
        let mut types = Vec::new();
        let mut first_nullable = None;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => types.push(r.message(field, wire)?),
                2 => first_nullable = usize::try_from(r.int32_field(field, wire)?).ok(),
                _ => r.skip(wire)?,
            }
        }
        Ok(Self {
            types: types.into(),
            first_nullable,
        })
    }
}

/// A declaration shares its enclosing parameter bindings. A member can
/// shadow an outer id or name without copying the class's parameters.
#[derive(Clone, Default)]
struct Scope(Option<Rc<Bindings>>);

struct Bindings {
    parent: Scope,
    by_id: FxHashMap<u32, SmolStr>,
    by_name: FxHashMap<SmolStr, u32>,
}

impl Scope {
    fn layers(&self) -> impl Iterator<Item = &Bindings> {
        std::iter::successors(self.0.as_deref(), |layer| layer.parent.0.as_deref())
    }

    fn name(&self, id: u32) -> Option<&SmolStr> {
        self.layers().find_map(|layer| layer.by_id.get(&id))
    }

    fn id(&self, name: &str) -> Option<u32> {
        self.layers()
            .find_map(|layer| layer.by_name.get(name).copied())
    }

    fn extended(&self, inner: Vec<(u32, SmolStr)>) -> Self {
        if inner.is_empty() {
            return self.clone();
        }
        let mut by_id = FxHashMap::default();
        let mut by_name = FxHashMap::default();
        for (id, name) in inner {
            by_id.insert(id, name.clone());
            by_name.insert(name, id);
        }
        Self(Some(Rc::new(Bindings {
            parent: self.clone(),
            by_id,
            by_name,
        })))
    }
}

/// A message's `VersionRequirementTable`: for each entry, the `(major, minor)`
/// API version required when the entry has `version_kind == API_VERSION` and
/// `level == HIDDEN`, or `None` otherwise.
#[derive(Clone, Default)]
struct VersionRequirementTable {
    hidden_api_versions: Rc<[Option<(u8, u8, u16)>]>,
}

impl VersionRequirementTable {
    fn parse(msg: &[u8]) -> Result<Self, ProtoError> {
        let mut hidden_api_versions = Vec::new();
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => hidden_api_versions.push(parse_version_requirement(r.message(field, wire)?)?),
                _ => r.skip(wire)?,
            }
        }
        Ok(Self {
            hidden_api_versions: hidden_api_versions.into(),
        })
    }

    fn hidden_api_since(&self, ids: &[u32]) -> Option<(u8, u8, u16)> {
        ids.iter()
            .filter_map(|&id| {
                usize::try_from(id)
                    .ok()
                    .and_then(|i| self.hidden_api_versions.get(i).copied().flatten())
            })
            .max()
    }
}

/// Decode one `ProtoBuf.VersionRequirement`, returning
/// `Some((major, minor, patch))` when `version_kind == API_VERSION` (2) and
/// `level == HIDDEN` (2).
fn parse_version_requirement(msg: &[u8]) -> Result<Option<(u8, u8, u16)>, ProtoError> {
    let mut version: Option<u32> = None;
    let mut version_full: Option<u32> = None;
    // Default level in metadata.proto is ERROR (1); default kind is LANGUAGE_VERSION (0).
    let mut level: u64 = 1;
    let mut kind: u64 = 0;
    let mut r = Reader::new(msg);
    while !r.at_end() {
        let (field, wire) = r.tag()?;
        match field {
            1 => version = Some(r.int32_field(field, wire)? as u32),
            2 => version_full = Some(r.int32_field(field, wire)? as u32),
            3 => level = r.varint_field(field, wire)?,
            6 => kind = r.varint_field(field, wire)?,
            _ => r.skip(wire)?,
        }
    }
    if level != 2 || kind != 2 {
        return Ok(None);
    }
    let decoded = if let Some(full) = version_full {
        Some((
            (full & 0xff) as u8,
            ((full >> 8) & 0xff) as u8,
            ((full >> 16) & 0xff) as u16,
        ))
    } else {
        version.map(|v| {
            (
                (v & 0x7) as u8,
                ((v >> 3) & 0xf) as u8,
                ((v >> 7) & 0x7f) as u16,
            )
        })
    };
    Ok(decoded)
}

/// Shared by the contexts of one class, package or fragment. A single
/// decode runs on one thread and owns the cells until its last context
/// drops. The count alone cannot bound repeated large table entries.
struct ExpansionBudget {
    types: Cell<usize>,
    table_bytes: Cell<usize>,
}

/// What decoding one message needs: its names, type table, version
/// requirements, and type parameter scope.
#[derive(Clone)]
pub(crate) struct Ctx<'n, 'a> {
    names: &'n dyn NameTable,
    flavor: Flavor,
    types: TypeTable<'a>,
    version_reqs: VersionRequirementTable,
    scope: Scope,
    remaining: Rc<ExpansionBudget>,
}

impl<'n, 'a> Ctx<'n, 'a> {
    pub(crate) fn new(names: &'n dyn NameTable, flavor: Flavor) -> Self {
        Ctx {
            names,
            flavor,
            types: TypeTable::default(),
            version_reqs: VersionRequirementTable::default(),
            scope: Scope::default(),
            remaining: Rc::new(ExpansionBudget {
                types: Cell::new(MAX_TYPES),
                table_bytes: Cell::new(64 << 20),
            }),
        }
    }

    fn string(&self, index: u32) -> SmolStr {
        self.names
            .string(index)
            .unwrap_or_else(|| SmolStr::new("<unresolved>"))
    }

    fn class_name(&self, index: u32) -> Option<SmolStr> {
        self.names.class_name(index)
    }

    fn raw_class_name(&self, index: u32) -> Option<SmolStr> {
        self.names.raw_class_name(index)
    }

    /// This context with the type table `table` in place of its own when
    /// the message carries one.
    fn with_table<'m>(&self, table: Option<&'m [u8]>) -> Result<Ctx<'n, 'm>, ProtoError>
    where
        'a: 'm,
    {
        self.with_tables(table, None)
    }

    /// This context with optional type and version-requirement tables replaced.
    fn with_tables<'m>(
        &self,
        table: Option<&'m [u8]>,
        version_reqs: Option<&'m [u8]>,
    ) -> Result<Ctx<'n, 'm>, ProtoError>
    where
        'a: 'm,
    {
        let types: TypeTable<'m> = match table {
            Some(table) => TypeTable::parse(table)?,
            None => self.types.clone(),
        };
        let version_reqs = match version_reqs {
            Some(reqs) => VersionRequirementTable::parse(reqs)?,
            None => self.version_reqs.clone(),
        };
        Ok(Ctx {
            names: self.names,
            flavor: self.flavor,
            types,
            version_reqs,
            scope: self.scope.clone(),
            remaining: Rc::clone(&self.remaining),
        })
    }

    /// Decode the type at `index` in the type table.
    fn type_at(&self, index: u32, depth: u32) -> Result<KotlinType, ProtoError> {
        let i = usize::try_from(index).map_err(|_| ProtoError::Missing("type"))?;
        let msg = self.types.types.get(i).ok_or(ProtoError::Missing("type"))?;
        let remaining = self
            .remaining
            .table_bytes
            .get()
            .checked_sub(msg.len())
            .ok_or(ProtoError::TypeTableTooLarge)?;
        self.remaining.table_bytes.set(remaining);
        let mut ty = self.decode_type(msg, depth + 1)?;
        if self.types.first_nullable.is_some_and(|first| i >= first) {
            ty.nullable = true;
        }
        Ok(ty)
    }

    /// The type an inline `type` field or a `type_id` field gives, the
    /// inline one first.
    fn either_type(
        &self,
        inline: Option<&[u8]>,
        id: Option<u32>,
        depth: u32,
    ) -> Result<Option<KotlinType>, ProtoError> {
        match (inline, id) {
            (Some(msg), _) => self.decode_type(msg, depth + 1).map(Some),
            (None, Some(id)) => self.type_at(id, depth).map(Some),
            (None, None) => Ok(None),
        }
    }

    pub(crate) fn decode_type(&self, msg: &[u8], depth: u32) -> Result<KotlinType, ProtoError> {
        if depth > MAX_DEPTH {
            return Err(ProtoError::TooDeep);
        }
        let remaining = self.remaining.types.get();
        if remaining == 0 {
            return Err(ProtoError::TooManyTypes);
        }
        self.remaining.types.set(remaining - 1);
        let mut ty = KotlinType {
            classifier: KotlinClassifier::Unresolved,
            arguments: Vec::new(),
            nullable: false,
            definitely_non_null: false,
            suspend: false,
            flexible_upper_bound: None,
            outer: None,
            abbreviation: None,
            annotations: Vec::new(),
            is_raw: false,
            raw_class_id: None,
        };
        let mut args: Vec<&[u8]> = Vec::new();
        let (mut flex, mut flex_id) = (None, None);
        let (mut outer, mut outer_id) = (None, None);
        let (mut abbrev, mut abbrev_id) = (None, None);
        let mut param_id: Option<u32> = None;
        let mut param_name: Option<u32> = None;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let flags = r.varint_field(field, wire)?;
                    ty.suspend = flags & 1 != 0;
                    ty.definitely_non_null = flags & 2 != 0;
                }
                2 => args.push(r.message(field, wire)?),
                3 => ty.nullable = r.varint_field(field, wire)? != 0,
                5 => flex = Some(r.message(field, wire)?),
                8 => flex_id = Some(r.index_field(field, wire)?),
                6 => {
                    let i = r.index_field(field, wire)?;
                    ty.classifier = self
                        .class_name(i)
                        .map_or(KotlinClassifier::Unresolved, KotlinClassifier::Class);
                    ty.raw_class_id = self.raw_class_name(i).map(Box::new);
                }
                7 => param_id = Some(r.index_field(field, wire)?),
                9 => param_name = Some(r.index_field(field, wire)?),
                12 => {
                    let i = r.index_field(field, wire)?;
                    ty.classifier = self
                        .class_name(i)
                        .map_or(KotlinClassifier::Unresolved, KotlinClassifier::TypeAlias);
                    ty.raw_class_id = self.raw_class_name(i).map(Box::new);
                }
                10 => outer = Some(r.message(field, wire)?),
                11 => outer_id = Some(r.index_field(field, wire)?),
                13 => abbrev = Some(r.message(field, wire)?),
                14 => abbrev_id = Some(r.index_field(field, wire)?),
                101 if self.flavor == Flavor::Jvm => ty.is_raw = r.varint_field(field, wire)? != 0,
                f if self.flavor.is_type_annotation_field(f) => {
                    let a = r.message(field, wire)?;
                    ty.annotations.push(self.decode_annotation(a, depth + 1)?);
                }
                _ => r.skip(wire)?,
            }
        }
        if let Some(id) = param_id {
            let name = self
                .scope
                .name(id)
                .cloned()
                .or_else(|| param_name.map(|n| self.string(n)))
                .unwrap_or_else(|| smol_str::format_smolstr!("T{id}"));
            ty.classifier = KotlinClassifier::TypeParameter { id, name };
            ty.raw_class_id = None;
        } else if let Some(n) = param_name {
            let name = self.string(n);
            let id = self.scope.id(&name).unwrap_or(u32::MAX);
            ty.classifier = KotlinClassifier::TypeParameter { id, name };
            ty.raw_class_id = None;
        }
        for arg in args {
            ty.arguments.push(self.decode_type_argument(arg, depth)?);
        }
        ty.flexible_upper_bound = self.either_type(flex, flex_id, depth)?.map(Box::new);
        ty.outer = self.either_type(outer, outer_id, depth)?.map(Box::new);
        ty.abbreviation = self.either_type(abbrev, abbrev_id, depth)?.map(Box::new);
        Ok(ty)
    }

    fn decode_type_argument(
        &self,
        msg: &[u8],
        depth: u32,
    ) -> Result<KotlinTypeProjection, ProtoError> {
        let mut projection = 2u64; // INV
        let (mut inline, mut id) = (None, None);
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => projection = r.varint_field(field, wire)?,
                2 => inline = Some(r.message(field, wire)?),
                3 => id = Some(r.index_field(field, wire)?),
                _ => r.skip(wire)?,
            }
        }
        let variance = match projection {
            0 => KotlinVariance::In,
            1 => KotlinVariance::Out,
            3 => return Ok(KotlinTypeProjection::Star),
            _ => KotlinVariance::Invariant,
        };
        let ty = self
            .either_type(inline, id, depth)?
            .ok_or(ProtoError::Missing("argument type"))?;
        Ok(KotlinTypeProjection::Type { variance, ty })
    }

    /// The ids and names of the type parameters `msgs` declare, which the
    /// scope of their own bounds already holds: `T : Comparable<T>`.
    fn type_param_names(&self, msgs: &[&[u8]]) -> Result<Vec<(u32, SmolStr)>, ProtoError> {
        let mut out = Vec::with_capacity(msgs.len());
        for msg in msgs {
            let mut id = None;
            let mut name = None;
            let mut r = Reader::new(msg);
            while !r.at_end() {
                let (field, wire) = r.tag()?;
                match field {
                    1 => id = Some(r.index_field(field, wire)?),
                    2 => name = Some(r.index_field(field, wire)?),
                    _ => r.skip(wire)?,
                }
            }
            let id = id.ok_or(ProtoError::Missing("type parameter id"))?;
            let name = name.ok_or(ProtoError::Missing("type parameter name"))?;
            out.push((id, self.string(name)));
        }
        Ok(out)
    }

    /// This context with the type parameters `msgs` declare in scope, and
    /// those parameters decoded in it.
    pub(crate) fn enter_type_params(
        &self,
        msgs: &[&[u8]],
    ) -> Result<(Ctx<'n, 'a>, Vec<KotlinTypeParameter>), ProtoError> {
        let names = self.type_param_names(msgs)?;
        let mut inner = self.clone();
        inner.scope = self.scope.extended(names);
        let mut params = Vec::with_capacity(msgs.len());
        for msg in msgs {
            params.push(inner.decode_type_param(msg)?);
        }
        Ok((inner, params))
    }

    fn decode_type_param(&self, msg: &[u8]) -> Result<KotlinTypeParameter, ProtoError> {
        let mut id = 0;
        let mut name = 0;
        let mut reified = false;
        let mut variance = 2u64;
        let mut bounds: Vec<&[u8]> = Vec::new();
        let mut bound_ids: Vec<u32> = Vec::new();
        let mut annotations = Vec::new();
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => id = r.index_field(field, wire)?,
                2 => name = r.index_field(field, wire)?,
                3 => reified = r.varint_field(field, wire)? != 0,
                4 => variance = r.varint_field(field, wire)?,
                5 => bounds.push(r.message(field, wire)?),
                6 => r.repeated_index(wire, &mut bound_ids)?,
                f if self.flavor.is_type_annotation_field(f) => {
                    let a = r.message(field, wire)?;
                    annotations.push(self.decode_annotation(a, 0)?);
                }
                _ => r.skip(wire)?,
            }
        }
        let mut upper_bounds = Vec::with_capacity(bounds.len() + bound_ids.len());
        for b in bounds {
            upper_bounds.push(self.decode_type(b, 0)?);
        }
        for b in bound_ids {
            upper_bounds.push(self.type_at(b, 0)?);
        }
        Ok(KotlinTypeParameter {
            id,
            name: self.string(name),
            variance: match variance {
                0 => KotlinVariance::In,
                1 => KotlinVariance::Out,
                _ => KotlinVariance::Invariant,
            },
            reified,
            upper_bounds,
            annotations,
        })
    }

    pub(crate) fn decode_value_param(
        &self,
        msg: &[u8],
    ) -> Result<KotlinValueParameter, ProtoError> {
        let mut flags = 0u64;
        let mut name = None;
        let (mut ty, mut ty_id) = (None, None);
        let (mut vararg, mut vararg_id) = (None, None);
        let mut annotations = Vec::new();
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => flags = r.varint_field(field, wire)?,
                2 => name = Some(r.index_field(field, wire)?),
                3 => ty = Some(r.message(field, wire)?),
                5 => ty_id = Some(r.index_field(field, wire)?),
                4 => vararg = Some(r.message(field, wire)?),
                6 => vararg_id = Some(r.index_field(field, wire)?),
                f if f == 7 || self.flavor.annotation_extension() == Some(f) => {
                    let a = r.message(field, wire)?;
                    annotations.push(self.decode_annotation(a, 0)?);
                }
                _ => r.skip(wire)?,
            }
        }
        Ok(KotlinValueParameter {
            name: self.string(name.ok_or(ProtoError::Missing("parameter name"))?),
            ty: self
                .either_type(ty, ty_id, 0)?
                .ok_or(ProtoError::Missing("parameter type"))?,
            vararg_element_type: self.either_type(vararg, vararg_id, 0)?,
            declares_default: flags & (1 << 1) != 0,
            crossinline: flags & (1 << 2) != 0,
            noinline: flags & (1 << 3) != 0,
            annotations,
        })
    }

    pub(crate) fn decode_annotation(
        &self,
        msg: &[u8],
        depth: u32,
    ) -> Result<KotlinAnnotation, ProtoError> {
        if depth > MAX_DEPTH {
            return Err(ProtoError::TooDeep);
        }
        let mut class = None;
        let mut arguments = Vec::new();
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => class = Some(r.index_field(field, wire)?),
                2 => {
                    let arg = r.message(field, wire)?;
                    let mut ar = Reader::new(arg);
                    let mut name = None;
                    let mut value = None;
                    while !ar.at_end() {
                        let (f, w) = ar.tag()?;
                        match f {
                            1 => name = Some(ar.index_field(f, w)?),
                            2 => value = Some(ar.message(f, w)?),
                            _ => ar.skip(w)?,
                        }
                    }
                    if let (Some(name), Some(value)) = (name, value) {
                        arguments.push((
                            self.string(name),
                            self.decode_annotation_value(value, depth + 1)?,
                        ));
                    }
                }
                _ => r.skip(wire)?,
            }
        }
        let class = class.ok_or(ProtoError::Missing("annotation class"))?;
        Ok(KotlinAnnotation {
            class: self
                .class_name(class)
                .unwrap_or_else(|| SmolStr::new("<unresolved>")),
            arguments,
        })
    }

    fn decode_annotation_value(
        &self,
        msg: &[u8],
        depth: u32,
    ) -> Result<KotlinAnnotationValue, ProtoError> {
        if depth > MAX_DEPTH {
            return Err(ProtoError::TooDeep);
        }
        let mut kind = None;
        let mut int_value = 0i64;
        let mut float_bits = 0u32;
        let mut double_bits = 0u64;
        let mut string = None;
        let mut class_id = None;
        let mut enum_id = None;
        let mut annotation = None;
        let mut elements = Vec::new();
        let mut dims = 0u32;
        let mut flags = 0u64;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => kind = Some(r.varint_field(field, wire)?),
                2 => {
                    // `sint64`, zigzag encoded.
                    let raw = r.varint_field(field, wire)?;
                    int_value = ((raw >> 1) as i64) ^ -((raw & 1) as i64);
                }
                3 => {
                    expect(field, wire, WIRE_FIXED32)?;
                    float_bits = r.fixed32()?;
                }
                4 => {
                    expect(field, wire, WIRE_FIXED64)?;
                    double_bits = r.fixed64()?;
                }
                5 => string = Some(r.index_field(field, wire)?),
                6 => class_id = Some(r.index_field(field, wire)?),
                7 => enum_id = Some(r.index_field(field, wire)?),
                8 => annotation = Some(r.message(field, wire)?),
                9 => elements.push(r.message(field, wire)?),
                10 => flags = r.varint_field(field, wire)?,
                11 => dims = r.index_field(field, wire)?,
                _ => r.skip(wire)?,
            }
        }
        let class = |id: Option<u32>| {
            id.and_then(|i| self.class_name(i))
                .unwrap_or_else(|| SmolStr::new("<unresolved>"))
        };
        Ok(match kind {
            _ if flags & 1 != 0 => KotlinAnnotationValue::Unsigned(int_value),
            None | Some(0) => KotlinAnnotationValue::Byte(int_value as i8),
            Some(1) => KotlinAnnotationValue::Char(int_value as u16),
            Some(2) => KotlinAnnotationValue::Short(int_value as i16),
            Some(3) => KotlinAnnotationValue::Int(int_value as i32),
            Some(4) => KotlinAnnotationValue::Long(int_value),
            Some(5) => KotlinAnnotationValue::Float(float_bits),
            Some(6) => KotlinAnnotationValue::Double(double_bits),
            Some(7) => KotlinAnnotationValue::Boolean(int_value != 0),
            Some(8) => {
                KotlinAnnotationValue::String(string.map(|s| self.string(s)).unwrap_or_default())
            }
            Some(9) => KotlinAnnotationValue::Class {
                class: class(class_id),
                array_dimensions: dims,
            },
            Some(10) => KotlinAnnotationValue::Enum {
                class: class(class_id),
                entry: enum_id.map(|e| self.string(e)).unwrap_or_default(),
            },
            Some(11) => {
                let a = annotation.ok_or(ProtoError::Missing("nested annotation"))?;
                KotlinAnnotationValue::Annotation(Box::new(self.decode_annotation(a, depth + 1)?))
            }
            Some(12) => {
                let mut values = Vec::with_capacity(elements.len());
                for e in elements {
                    values.push(self.decode_annotation_value(e, depth + 1)?);
                }
                KotlinAnnotationValue::Array(values)
            }
            _ => return Err(ProtoError::Missing("annotation value type")),
        })
    }

    fn decode_contract(&self, msg: &[u8]) -> Result<KotlinContract, ProtoError> {
        let mut contract = KotlinContract::default();
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let e = r.message(field, wire)?;
                    contract.effects.push(self.decode_effect(e)?);
                }
                _ => r.skip(wire)?,
            }
        }
        Ok(contract)
    }

    fn decode_effect(&self, msg: &[u8]) -> Result<KotlinEffect, ProtoError> {
        let mut kind = KotlinEffectKind::ReturnsConstant;
        let mut arguments = Vec::new();
        let mut conclusion = None;
        let mut invocation_kind = None;
        let mut condition_kind = 0u64;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    kind = match r.varint_field(field, wire)? {
                        0 => KotlinEffectKind::ReturnsConstant,
                        1 => KotlinEffectKind::CallsInPlace,
                        2 => KotlinEffectKind::ReturnsNotNull,
                        other => KotlinEffectKind::Other(u32::try_from(other).unwrap_or(u32::MAX)),
                    }
                }
                2 => {
                    let e = r.message(field, wire)?;
                    arguments.push(self.decode_expr(e, 0)?);
                }
                3 => {
                    let e = r.message(field, wire)?;
                    conclusion = Some(self.decode_expr(e, 0)?);
                }
                4 => {
                    invocation_kind = match r.varint_field(field, wire)? {
                        0 => Some(KotlinInvocationKind::AtMostOnce),
                        1 => Some(KotlinInvocationKind::ExactlyOnce),
                        2 => Some(KotlinInvocationKind::AtLeastOnce),
                        _ => None,
                    }
                }
                5 => condition_kind = r.varint_field(field, wire)?,
                _ => r.skip(wire)?,
            }
        }
        // `ProtoBuf.Effect.EffectConditionKind`: 0 / absent is the standard
        // `Effect -> Expression` (`returns(...) implies cond`); non-zero values
        // (`RETURNS_CONDITION = 1`, `HOLDSIN_CONDITION = 2`) have inverted
        // direction and must not be read as `returns(...) implies`.
        if condition_kind != 0 {
            kind = KotlinEffectKind::Other(u32::try_from(condition_kind).unwrap_or(u32::MAX));
        }
        Ok(KotlinEffect {
            kind,
            arguments,
            conclusion,
            invocation_kind,
        })
    }

    fn decode_expr(&self, msg: &[u8], depth: u32) -> Result<KotlinContractExpr, ProtoError> {
        if depth > MAX_DEPTH {
            return Err(ProtoError::TooDeep);
        }
        let mut expr = KotlinContractExpr::default();
        let (mut ty, mut ty_id) = (None, None);
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let flags = r.varint_field(field, wire)?;
                    expr.negated = flags & 1 != 0;
                    expr.is_null_predicate = flags & 2 != 0;
                }
                2 => expr.value_parameter = Some(r.index_field(field, wire)?),
                3 => {
                    expr.constant = match r.varint_field(field, wire)? {
                        0 => Some(KotlinContractConstant::True),
                        1 => Some(KotlinContractConstant::False),
                        2 => Some(KotlinContractConstant::Null),
                        _ => None,
                    }
                }
                4 => ty = Some(r.message(field, wire)?),
                5 => ty_id = Some(r.index_field(field, wire)?),
                6 => {
                    let e = r.message(field, wire)?;
                    expr.and.push(self.decode_expr(e, depth + 1)?);
                }
                7 => {
                    let e = r.message(field, wire)?;
                    expr.or.push(self.decode_expr(e, depth + 1)?);
                }
                _ => r.skip(wire)?,
            }
        }
        expr.is_instance_type = self.either_type(ty, ty_id, depth)?;
        Ok(expr)
    }
}

// ── Flags ────────────────────────────────────────────────────────────────────

/// `Flags.VISIBILITY`, bits 1-3 of every declaration's flags.
pub(crate) fn visibility(flags: u32) -> KotlinVisibility {
    match (flags >> 1) & 0x7 {
        0 => KotlinVisibility::Internal,
        1 => KotlinVisibility::Private,
        2 => KotlinVisibility::Protected,
        4 => KotlinVisibility::PrivateToThis,
        5 => KotlinVisibility::Local,
        _ => KotlinVisibility::Public,
    }
}

/// `Flags.MODALITY`, bits 4-5.
pub(crate) fn modality(flags: u32) -> KotlinModality {
    match (flags >> 4) & 0x3 {
        1 => KotlinModality::Open,
        2 => KotlinModality::Abstract,
        3 => KotlinModality::Sealed,
        _ => KotlinModality::Final,
    }
}

/// kotlinc writes a named context parameter's type a second time as a legacy
/// context receiver, so the receivers count only where no parameter does.
fn drop_legacy_receivers(receivers: &mut Vec<KotlinType>, parameters: &[KotlinValueParameter]) {
    if !parameters.is_empty() {
        receivers.clear();
    }
}

/// `Flags.MEMBER_KIND`, bits 6-7 of a callable's flags.
fn member_kind(flags: u32) -> KotlinMemberKind {
    match (flags >> 6) & 0x3 {
        1 => KotlinMemberKind::FakeOverride,
        2 => KotlinMemberKind::Delegation,
        3 => KotlinMemberKind::Synthesized,
        _ => KotlinMemberKind::Declaration,
    }
}

fn bit(flags: u32, n: u32) -> bool {
    (flags >> n) & 1 != 0
}

/// A function's or property's flags from its pre-1.1 `old_flags`, which
/// kept the member kind two bits further up (`MemberDeserializer.loadOldFlags`).
fn old_flags(old: u32) -> u32 {
    (old & 0x3f) + ((old >> 8) << 6)
}

// ── Messages ─────────────────────────────────────────────────────────────────

fn int_flags(value: u64) -> u32 {
    value as u32
}

/// A JVM `JvmMethodSignature` or `JvmFieldSignature`: its name and
/// descriptor indices, each optional.
fn jvm_signature_indices(msg: &[u8]) -> Result<(Option<u32>, Option<u32>), ProtoError> {
    let (mut name, mut desc) = (None, None);
    let mut r = Reader::new(msg);
    while !r.at_end() {
        let (field, wire) = r.tag()?;
        match field {
            1 => name = Some(r.index_field(field, wire)?),
            2 => desc = Some(r.index_field(field, wire)?),
            _ => r.skip(wire)?,
        }
    }
    Ok((name, desc))
}

impl<'n, 'a> Ctx<'n, 'a> {
    fn jvm_signature(
        &self,
        msg: Option<&[u8]>,
        default_name: &str,
        default_desc: impl FnOnce() -> Option<String>,
    ) -> Result<Option<JvmMemberSignature>, ProtoError> {
        let (name, desc) = match msg {
            Some(m) => jvm_signature_indices(m)?,
            None => (None, None),
        };
        let desc = match desc {
            Some(d) => Some(self.string(d)),
            None => default_desc().map(SmolStr::from),
        };
        Ok(desc.map(|desc| JvmMemberSignature {
            name: name.map_or_else(|| SmolStr::new(default_name), |n| self.string(n)),
            desc,
        }))
    }

    pub(crate) fn decode_function(&self, msg: &[u8]) -> Result<KotlinFunction, ProtoError> {
        let mut flags = None;
        let mut old = 6u32;
        let mut name = None;
        let (mut ret, mut ret_id) = (None, None);
        let mut type_params: Vec<&[u8]> = Vec::new();
        let (mut recv, mut recv_id) = (None, None);
        let mut ctx_recv: Vec<&[u8]> = Vec::new();
        let mut ctx_recv_ids: Vec<u32> = Vec::new();
        let mut ctx_params: Vec<&[u8]> = Vec::new();
        let mut params: Vec<&[u8]> = Vec::new();
        let mut table = None;
        let mut version_reqs: Vec<u32> = Vec::new();
        let mut contract = None;
        let mut annotations: Vec<&[u8]> = Vec::new();
        let mut signature = None;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                9 => flags = Some(int_flags(r.varint_field(field, wire)?)),
                1 => old = int_flags(r.varint_field(field, wire)?),
                2 => name = Some(r.index_field(field, wire)?),
                3 => ret = Some(r.message(field, wire)?),
                7 => ret_id = Some(r.index_field(field, wire)?),
                4 => type_params.push(r.message(field, wire)?),
                5 => recv = Some(r.message(field, wire)?),
                8 => recv_id = Some(r.index_field(field, wire)?),
                10 => ctx_recv.push(r.message(field, wire)?),
                11 => r.repeated_index(wire, &mut ctx_recv_ids)?,
                13 => ctx_params.push(r.message(field, wire)?),
                6 => params.push(r.message(field, wire)?),
                30 => table = Some(r.message(field, wire)?),
                31 => r.repeated_index(wire, &mut version_reqs)?,
                32 => contract = Some(r.message(field, wire)?),
                12 => annotations.push(r.message(field, wire)?),
                100 if self.flavor == Flavor::Jvm => signature = Some(r.message(field, wire)?),
                f if self.flavor.annotation_extension() == Some(f) => {
                    annotations.push(r.message(field, wire)?);
                }
                _ => r.skip(wire)?,
            }
        }
        let flags = flags.unwrap_or_else(|| old_flags(old));
        let (ctx, type_parameters) = self.with_table(table)?.enter_type_params(&type_params)?;
        let receiver = ctx.either_type(recv, recv_id, 0)?;
        let mut context_receivers = Vec::new();
        for t in ctx_recv {
            context_receivers.push(ctx.decode_type(t, 0)?);
        }
        for id in ctx_recv_ids {
            context_receivers.push(ctx.type_at(id, 0)?);
        }
        let mut context_parameters = Vec::new();
        for p in ctx_params {
            context_parameters.push(ctx.decode_value_param(p)?);
        }
        let mut value_parameters = Vec::new();
        for p in params {
            value_parameters.push(ctx.decode_value_param(p)?);
        }
        drop_legacy_receivers(&mut context_receivers, &context_parameters);
        let return_type = ctx
            .either_type(ret, ret_id, 0)?
            .ok_or(ProtoError::Missing("return type"))?;
        let name = ctx.string(name.ok_or(ProtoError::Missing("function name"))?);
        let modifiers = KotlinModifiers::default()
            .with(KotlinModifiers::OPERATOR, bit(flags, 8))
            .with(KotlinModifiers::INFIX, bit(flags, 9))
            .with(KotlinModifiers::INLINE, bit(flags, 10))
            .with(KotlinModifiers::TAILREC, bit(flags, 11))
            .with(KotlinModifiers::EXTERNAL, bit(flags, 12))
            .with(KotlinModifiers::SUSPEND, bit(flags, 13))
            .with(KotlinModifiers::EXPECT, bit(flags, 14))
            .with(KotlinModifiers::NON_STABLE_PARAMETER_NAMES, bit(flags, 15));
        let jvm_signature = if self.flavor == Flavor::Jvm {
            let default = || {
                default_method_desc(
                    context_receivers
                        .iter()
                        .chain(context_parameters.iter().map(|p| &p.ty))
                        .chain(receiver.iter())
                        .chain(value_parameters.iter().map(|p| &p.ty)),
                    Some(&return_type),
                    modifiers.contains(KotlinModifiers::SUSPEND),
                )
            };
            ctx.jvm_signature(signature, &name, default)?
        } else {
            None
        };
        let mut decoded_annotations = Vec::new();
        for a in annotations {
            decoded_annotations.push(ctx.decode_annotation(a, 0)?);
        }
        Ok(KotlinFunction {
            name,
            visibility: visibility(flags),
            modality: modality(flags),
            member_kind: member_kind(flags),
            modifiers,
            type_parameters,
            receiver,
            context_receivers,
            context_parameters,
            value_parameters,
            return_type,
            contract: contract.map(|c| ctx.decode_contract(c)).transpose()?,
            jvm_signature,
            annotations: decoded_annotations,
            hidden_api_since: ctx.version_reqs.hidden_api_since(&version_reqs),
        })
    }

    pub(crate) fn decode_property(&self, msg: &[u8]) -> Result<KotlinProperty, ProtoError> {
        let mut flags = None;
        let mut old = 2054u32;
        let mut name = None;
        let (mut ret, mut ret_id) = (None, None);
        let mut type_params: Vec<&[u8]> = Vec::new();
        let (mut recv, mut recv_id) = (None, None);
        let mut ctx_recv: Vec<&[u8]> = Vec::new();
        let mut ctx_recv_ids: Vec<u32> = Vec::new();
        let mut ctx_params: Vec<&[u8]> = Vec::new();
        let mut setter_param = None;
        let (mut getter_flags, mut setter_flags) = (None, None);
        let mut annotations: Vec<&[u8]> = Vec::new();
        let mut getter_annotations: Vec<&[u8]> = Vec::new();
        let mut setter_annotations: Vec<&[u8]> = Vec::new();
        let mut version_reqs: Vec<u32> = Vec::new();
        let mut signature = None;
        let mut getter_contract = None;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                11 => flags = Some(int_flags(r.varint_field(field, wire)?)),
                1 => old = int_flags(r.varint_field(field, wire)?),
                2 => name = Some(r.index_field(field, wire)?),
                3 => ret = Some(r.message(field, wire)?),
                9 => ret_id = Some(r.index_field(field, wire)?),
                4 => type_params.push(r.message(field, wire)?),
                5 => recv = Some(r.message(field, wire)?),
                10 => recv_id = Some(r.index_field(field, wire)?),
                12 => ctx_recv.push(r.message(field, wire)?),
                13 => r.repeated_index(wire, &mut ctx_recv_ids)?,
                17 => ctx_params.push(r.message(field, wire)?),
                6 => setter_param = Some(r.message(field, wire)?),
                7 => getter_flags = Some(int_flags(r.varint_field(field, wire)?)),
                8 => setter_flags = Some(int_flags(r.varint_field(field, wire)?)),
                14 => annotations.push(r.message(field, wire)?),
                15 => getter_annotations.push(r.message(field, wire)?),
                16 => setter_annotations.push(r.message(field, wire)?),
                31 => r.repeated_index(wire, &mut version_reqs)?,
                40 => getter_contract = Some(r.message(field, wire)?),
                100 if self.flavor == Flavor::Jvm => signature = Some(r.message(field, wire)?),
                152 if self.flavor == Flavor::Builtins => {
                    getter_annotations.push(r.message(field, wire)?);
                }
                153 if self.flavor == Flavor::Builtins => {
                    setter_annotations.push(r.message(field, wire)?);
                }
                177 if self.flavor == Flavor::Klib => {
                    getter_annotations.push(r.message(field, wire)?);
                }
                178 if self.flavor == Flavor::Klib => {
                    setter_annotations.push(r.message(field, wire)?);
                }
                f if self.flavor.annotation_extension() == Some(f) => {
                    annotations.push(r.message(field, wire)?);
                }
                _ => r.skip(wire)?,
            }
        }
        let flags = flags.unwrap_or_else(|| old_flags(old));
        let (ctx, type_parameters) = self.enter_type_params(&type_params)?;
        let receiver = ctx.either_type(recv, recv_id, 0)?;
        let mut context_receivers = Vec::new();
        for t in ctx_recv {
            context_receivers.push(ctx.decode_type(t, 0)?);
        }
        for id in ctx_recv_ids {
            context_receivers.push(ctx.type_at(id, 0)?);
        }
        let mut context_parameters = Vec::new();
        for p in ctx_params {
            context_parameters.push(ctx.decode_value_param(p)?);
        }
        drop_legacy_receivers(&mut context_receivers, &context_parameters);
        let return_type = ctx
            .either_type(ret, ret_id, 0)?
            .ok_or(ProtoError::Missing("property type"))?;
        let name = ctx.string(name.ok_or(ProtoError::Missing("property name"))?);
        let mut decoded_getter_annotations = Vec::new();
        for a in getter_annotations {
            decoded_getter_annotations.push(ctx.decode_annotation(a, 0)?);
        }
        let mut decoded_setter_annotations = Vec::new();
        for a in setter_annotations {
            decoded_setter_annotations.push(ctx.decode_annotation(a, 0)?);
        }
        // An accessor with no flags of its own takes the property's
        // annotations bit, visibility and modality (`Flags.getAccessorFlags`).
        let accessor = |own: Option<u32>, accessor_annotations: Vec<KotlinAnnotation>| {
            let f = own.unwrap_or(flags & 0x3f);
            KotlinAccessor {
                visibility: visibility(f),
                modality: modality(f),
                is_not_default: bit(f, 6),
                is_external: bit(f, 7),
                is_inline: bit(f, 8),
                annotations: accessor_annotations,
            }
        };
        let has_getter = bit(flags, 9);
        let has_setter = bit(flags, 10);
        let jvm = if self.flavor == Flavor::Jvm {
            ctx.jvm_property_signature(signature, &name, &return_type)?
        } else {
            JvmPropertySignature::default()
        };
        let mut decoded_annotations = Vec::new();
        for a in annotations {
            decoded_annotations.push(ctx.decode_annotation(a, 0)?);
        }
        let modifiers = KotlinModifiers::default()
            .with(KotlinModifiers::VAR, bit(flags, 8))
            .with(KotlinModifiers::CONST, bit(flags, 11))
            .with(KotlinModifiers::LATEINIT, bit(flags, 12))
            .with(KotlinModifiers::HAS_CONSTANT, bit(flags, 13))
            .with(KotlinModifiers::EXTERNAL, bit(flags, 14))
            .with(KotlinModifiers::DELEGATED, bit(flags, 15))
            .with(KotlinModifiers::EXPECT, bit(flags, 16));
        Ok(KotlinProperty {
            name,
            visibility: visibility(flags),
            modality: modality(flags),
            member_kind: member_kind(flags),
            modifiers,
            type_parameters,
            receiver,
            context_receivers,
            context_parameters,
            return_type,
            getter: has_getter.then(|| accessor(getter_flags, decoded_getter_annotations)),
            getter_contract: getter_contract
                .map(|c| ctx.decode_contract(c))
                .transpose()?,
            setter: has_setter.then(|| accessor(setter_flags, decoded_setter_annotations)),
            setter_parameter: setter_param
                .map(|p| ctx.decode_value_param(p))
                .transpose()?,
            jvm,
            annotations: decoded_annotations,
            hidden_api_since: ctx.version_reqs.hidden_api_since(&version_reqs),
        })
    }

    fn jvm_property_signature(
        &self,
        msg: Option<&[u8]>,
        name: &str,
        ty: &KotlinType,
    ) -> Result<JvmPropertySignature, ProtoError> {
        let mut out = JvmPropertySignature::default();
        let Some(msg) = msg else {
            return Ok(out);
        };
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let m = r.message(field, wire)?;
                    out.field = self.jvm_signature(Some(m), name, || {
                        type_descriptor_for(ty, DescriptorPosition::Value)
                    })?;
                }
                2 => {
                    let m = r.message(field, wire)?;
                    out.synthetic_method = self.jvm_signature(Some(m), name, || None)?;
                }
                3 => {
                    let m = r.message(field, wire)?;
                    out.getter = self.jvm_signature(Some(m), name, || None)?;
                }
                4 => {
                    let m = r.message(field, wire)?;
                    out.setter = self.jvm_signature(Some(m), name, || None)?;
                }
                5 => {
                    let m = r.message(field, wire)?;
                    out.delegate_method = self.jvm_signature(Some(m), name, || None)?;
                }
                _ => r.skip(wire)?,
            }
        }
        Ok(out)
    }

    pub(crate) fn decode_constructor(&self, msg: &[u8]) -> Result<KotlinConstructor, ProtoError> {
        let mut flags = 6u32;
        let mut params: Vec<&[u8]> = Vec::new();
        let mut annotations: Vec<&[u8]> = Vec::new();
        let mut version_reqs: Vec<u32> = Vec::new();
        let mut signature = None;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => flags = int_flags(r.varint_field(field, wire)?),
                2 => params.push(r.message(field, wire)?),
                3 => annotations.push(r.message(field, wire)?),
                31 => r.repeated_index(wire, &mut version_reqs)?,
                100 if self.flavor == Flavor::Jvm => signature = Some(r.message(field, wire)?),
                f if self.flavor.annotation_extension() == Some(f) => {
                    annotations.push(r.message(field, wire)?);
                }
                _ => r.skip(wire)?,
            }
        }
        let mut value_parameters = Vec::new();
        for p in params {
            value_parameters.push(self.decode_value_param(p)?);
        }
        let jvm_signature = if self.flavor == Flavor::Jvm {
            let default =
                || default_method_desc(value_parameters.iter().map(|p| &p.ty), None, false);
            self.jvm_signature(signature, "<init>", default)?
        } else {
            None
        };
        let mut decoded_annotations = Vec::new();
        for a in annotations {
            decoded_annotations.push(self.decode_annotation(a, 0)?);
        }
        Ok(KotlinConstructor {
            visibility: visibility(flags),
            // `Flags.IS_SECONDARY` follows the three visibility bits.
            is_secondary: bit(flags, 4),
            value_parameters,
            jvm_signature,
            annotations: decoded_annotations,
            hidden_api_since: self.version_reqs.hidden_api_since(&version_reqs),
        })
    }

    pub(crate) fn decode_type_alias(&self, msg: &[u8]) -> Result<KotlinTypeAlias, ProtoError> {
        let mut flags = 6u32;
        let mut name = None;
        let mut type_params: Vec<&[u8]> = Vec::new();
        let (mut under, mut under_id) = (None, None);
        let (mut expanded, mut expanded_id) = (None, None);
        let mut annotations: Vec<&[u8]> = Vec::new();
        let mut version_reqs: Vec<u32> = Vec::new();
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => flags = int_flags(r.varint_field(field, wire)?),
                2 => name = Some(r.index_field(field, wire)?),
                3 => type_params.push(r.message(field, wire)?),
                4 => under = Some(r.message(field, wire)?),
                5 => under_id = Some(r.index_field(field, wire)?),
                6 => expanded = Some(r.message(field, wire)?),
                7 => expanded_id = Some(r.index_field(field, wire)?),
                8 => annotations.push(r.message(field, wire)?),
                31 => r.repeated_index(wire, &mut version_reqs)?,
                _ => r.skip(wire)?,
            }
        }
        let (ctx, type_parameters) = self.enter_type_params(&type_params)?;
        let mut decoded_annotations = Vec::new();
        for a in annotations {
            decoded_annotations.push(ctx.decode_annotation(a, 0)?);
        }
        Ok(KotlinTypeAlias {
            name: ctx.string(name.ok_or(ProtoError::Missing("type alias name"))?),
            visibility: visibility(flags),
            type_parameters,
            underlying_type: ctx.either_type(under, under_id, 0)?,
            expanded_type: ctx.either_type(expanded, expanded_id, 0)?,
            annotations: decoded_annotations,
            hidden_api_since: ctx.version_reqs.hidden_api_since(&version_reqs),
        })
    }
}

/// The declarations a `ProtoBuf.Class` message carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedClass {
    pub(crate) flags: u32,
    pub(crate) fq_name: Option<SmolStr>,
    pub(crate) companion_object_name: Option<SmolStr>,
    pub(crate) type_parameters: Vec<KotlinTypeParameter>,
    pub(crate) supertypes: Vec<KotlinType>,
    pub(crate) nested_classes: Vec<SmolStr>,
    pub(crate) context_receivers: Vec<KotlinType>,
    pub(crate) constructors: Vec<KotlinConstructor>,
    pub(crate) functions: Vec<KotlinFunction>,
    pub(crate) properties: Vec<KotlinProperty>,
    pub(crate) type_aliases: Vec<KotlinTypeAlias>,
    pub(crate) enum_entries: Vec<SmolStr>,
    pub(crate) sealed_subclasses: Vec<SmolStr>,
    pub(crate) value_class_property: Option<SmolStr>,
    pub(crate) value_class_type: Option<KotlinType>,
    pub(crate) annotations: Vec<KotlinAnnotation>,
    pub(crate) hidden_api_since: Option<(u8, u8, u16)>,
    pub(crate) module_name: Option<SmolStr>,
}

/// The declarations a `ProtoBuf.Package` message carries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct DecodedPackage {
    pub(crate) functions: Vec<KotlinFunction>,
    pub(crate) properties: Vec<KotlinProperty>,
    pub(crate) type_aliases: Vec<KotlinTypeAlias>,
    pub(crate) module_name: Option<SmolStr>,
    pub(crate) fq_name: Option<SmolStr>,
}

impl<'n, 'a> Ctx<'n, 'a> {
    /// Malformed members are recoverable. Exhausting a decoding limit
    /// invalidates the container, including previously decoded siblings.
    pub(crate) fn declarations<T>(
        &self,
        messages: Vec<&[u8]>,
        decode: impl Fn(&Self, &[u8]) -> Result<T, ProtoError>,
    ) -> Result<Vec<T>, ProtoError> {
        let mut members = Vec::new();
        for message in messages {
            match decode(self, message) {
                Ok(member) => members.push(member),
                Err(
                    error @ (ProtoError::TooManyTypes
                    | ProtoError::TypeTableTooLarge
                    | ProtoError::TooManyFields
                    | ProtoError::TooDeep),
                ) => return Err(error),
                Err(_) => {}
            }
        }
        Ok(members)
    }

    /// Decode a `ProtoBuf.Class` with its independently encoded members.
    pub(crate) fn decode_class(&self, msg: &[u8]) -> Result<DecodedClass, ProtoError> {
        let mut flags = 6u32;
        let mut fq_name = None;
        let mut companion = None;
        let mut type_params: Vec<&[u8]> = Vec::new();
        let mut supertypes: Vec<&[u8]> = Vec::new();
        let mut supertype_ids: Vec<u32> = Vec::new();
        let mut nested: Vec<u32> = Vec::new();
        let mut ctx_recv: Vec<&[u8]> = Vec::new();
        let mut ctx_recv_ids: Vec<u32> = Vec::new();
        let mut constructors: Vec<&[u8]> = Vec::new();
        let mut functions: Vec<&[u8]> = Vec::new();
        let mut properties: Vec<&[u8]> = Vec::new();
        let mut aliases: Vec<&[u8]> = Vec::new();
        let mut enum_entries: Vec<&[u8]> = Vec::new();
        let mut sealed: Vec<u32> = Vec::new();
        let mut value_prop = None;
        let (mut value_ty, mut value_ty_id) = (None, None);
        let mut annotations: Vec<&[u8]> = Vec::new();
        let mut table = None;
        let mut version_reqs: Vec<u32> = Vec::new();
        let mut version_req_table = None;
        let mut module_name = None;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => flags = int_flags(r.varint_field(field, wire)?),
                3 => fq_name = Some(r.index_field(field, wire)?),
                4 => companion = Some(r.index_field(field, wire)?),
                5 => type_params.push(r.message(field, wire)?),
                6 => supertypes.push(r.message(field, wire)?),
                2 => r.repeated_index(wire, &mut supertype_ids)?,
                7 => r.repeated_index(wire, &mut nested)?,
                20 => ctx_recv.push(r.message(field, wire)?),
                21 => r.repeated_index(wire, &mut ctx_recv_ids)?,
                8 => constructors.push(r.message(field, wire)?),
                9 => functions.push(r.message(field, wire)?),
                10 => properties.push(r.message(field, wire)?),
                11 => aliases.push(r.message(field, wire)?),
                13 => enum_entries.push(r.message(field, wire)?),
                16 => r.repeated_index(wire, &mut sealed)?,
                17 => value_prop = Some(r.index_field(field, wire)?),
                18 => value_ty = Some(r.message(field, wire)?),
                19 => value_ty_id = Some(r.index_field(field, wire)?),
                25 => annotations.push(r.message(field, wire)?),
                30 => table = Some(r.message(field, wire)?),
                31 => r.repeated_index(wire, &mut version_reqs)?,
                32 => version_req_table = Some(r.message(field, wire)?),
                101 if self.flavor == Flavor::Jvm => {
                    module_name = Some(r.index_field(field, wire)?);
                }
                f if self.flavor.annotation_extension() == Some(f) => {
                    annotations.push(r.message(field, wire)?);
                }
                _ => r.skip(wire)?,
            }
        }
        let (ctx, type_parameters) = self
            .with_tables(table, version_req_table)?
            .enter_type_params(&type_params)?;
        let mut decoded_supertypes = Vec::new();
        for s in supertypes {
            decoded_supertypes.push(ctx.decode_type(s, 0)?);
        }
        for id in supertype_ids {
            decoded_supertypes.push(ctx.type_at(id, 0)?);
        }
        let mut context_receivers = Vec::new();
        for t in ctx_recv {
            context_receivers.push(ctx.decode_type(t, 0)?);
        }
        for id in ctx_recv_ids {
            context_receivers.push(ctx.type_at(id, 0)?);
        }
        let mut decoded_annotations = Vec::new();
        for a in annotations {
            decoded_annotations.push(ctx.decode_annotation(a, 0)?);
        }
        let mut entries = Vec::new();
        for e in enum_entries {
            let mut er = Reader::new(e);
            while !er.at_end() {
                let (f, w) = er.tag()?;
                match f {
                    1 => entries.push(ctx.string(er.index_field(f, w)?)),
                    _ => er.skip(w)?,
                }
            }
        }
        Ok(DecodedClass {
            flags,
            fq_name: fq_name.and_then(|i| ctx.class_name(i)),
            companion_object_name: companion.map(|i| ctx.string(i)),
            type_parameters,
            supertypes: decoded_supertypes,
            nested_classes: nested.into_iter().map(|i| ctx.string(i)).collect(),
            context_receivers,
            constructors: ctx.declarations(constructors, Ctx::decode_constructor)?,
            functions: ctx.declarations(functions, Ctx::decode_function)?,
            properties: ctx.declarations(properties, Ctx::decode_property)?,
            type_aliases: ctx.declarations(aliases, Ctx::decode_type_alias)?,
            enum_entries: entries,
            sealed_subclasses: sealed
                .into_iter()
                .filter_map(|i| ctx.class_name(i))
                .collect(),
            value_class_property: value_prop.map(|i| ctx.string(i)),
            value_class_type: ctx.either_type(value_ty, value_ty_id, 0)?,
            annotations: decoded_annotations,
            hidden_api_since: ctx.version_reqs.hidden_api_since(&version_reqs),
            module_name: module_name.map(|i| ctx.string(i)),
        })
    }

    /// Decode a `ProtoBuf.Package`.
    pub(crate) fn decode_package(&self, msg: &[u8]) -> Result<DecodedPackage, ProtoError> {
        let mut functions: Vec<&[u8]> = Vec::new();
        let mut properties: Vec<&[u8]> = Vec::new();
        let mut aliases: Vec<&[u8]> = Vec::new();
        let mut table = None;
        let mut version_req_table = None;
        let mut module_name = None;
        let mut fq_name = None;
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                3 => functions.push(r.message(field, wire)?),
                4 => properties.push(r.message(field, wire)?),
                5 => aliases.push(r.message(field, wire)?),
                30 => table = Some(r.message(field, wire)?),
                32 => version_req_table = Some(r.message(field, wire)?),
                101 if self.flavor == Flavor::Jvm => {
                    module_name = Some(r.index_field(field, wire)?);
                }
                151 if self.flavor == Flavor::Builtins => {
                    fq_name = Some(r.index_field(field, wire)?);
                }
                171 if self.flavor == Flavor::Klib => fq_name = Some(r.index_field(field, wire)?),
                _ => r.skip(wire)?,
            }
        }
        let ctx = self.with_tables(table, version_req_table)?;
        Ok(DecodedPackage {
            functions: ctx.declarations(functions, Ctx::decode_function)?,
            properties: ctx.declarations(properties, Ctx::decode_property)?,
            type_aliases: ctx.declarations(aliases, Ctx::decode_type_alias)?,
            module_name: module_name.map(|i| ctx.string(i)),
            fq_name: fq_name.and_then(|i| ctx.package_name(i)),
        })
    }

    /// The package a `QualifiedNameTable` index names, dotted.
    fn package_name(&self, index: u32) -> Option<SmolStr> {
        self.class_name(index)
            .map(|n| SmolStr::new(n.replace('$', ".")))
    }
}

// ── JVM descriptors ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum DescriptorPosition {
    Return,
    Value,
    ArrayElement,
}

/// Synthesize only omitted descriptors. Generic arrays hold references,
/// and only a method result can use the void descriptor for Unit.
fn type_descriptor_for(ty: &KotlinType, position: DescriptorPosition) -> Option<String> {
    let KotlinClassifier::Class(name) = &ty.classifier else {
        return None;
    };
    if let Some(simple) = name.strip_prefix("kotlin.") {
        if simple == "Unit" {
            return Some(if position == DescriptorPosition::Return && !ty.nullable {
                "V".to_string()
            } else {
                "Lkotlin/Unit;".to_string()
            });
        }
        if ty.nullable || position == DescriptorPosition::ArrayElement {
            let boxed = match simple {
                "Boolean" => Some("java/lang/Boolean"),
                "Char" => Some("java/lang/Character"),
                "Byte" => Some("java/lang/Byte"),
                "Short" => Some("java/lang/Short"),
                "Int" => Some("java/lang/Integer"),
                "Float" => Some("java/lang/Float"),
                "Long" => Some("java/lang/Long"),
                "Double" => Some("java/lang/Double"),
                _ => None,
            };
            if let Some(boxed) = boxed {
                return Some(format!("L{boxed};"));
            }
        }
        if simple == "Array" {
            return match ty.arguments.as_slice() {
                [
                    KotlinTypeProjection::Star
                    | KotlinTypeProjection::Type {
                        variance: KotlinVariance::In,
                        ..
                    },
                ] => Some("[Ljava/lang/Object;".to_string()),
                [KotlinTypeProjection::Type { ty: elem, .. }] => {
                    let elem_desc = type_descriptor_for(elem, DescriptorPosition::ArrayElement)?;
                    Some(format!("[{elem_desc}"))
                }
                _ => None,
            };
        }
        if let Some(n) = simple.strip_prefix("coroutines.SuspendFunction")
            && let Ok(n) = n.parse::<u8>()
            && n < 22
        {
            return Some(format!("Lkotlin/jvm/functions/Function{};", n + 1));
        }
    }
    Some(map_class(name))
}

fn map_class(name: &str) -> String {
    const PRIMITIVES: [(&str, &str); 8] = [
        ("Boolean", "Z"),
        ("Char", "C"),
        ("Byte", "B"),
        ("Short", "S"),
        ("Int", "I"),
        ("Float", "F"),
        ("Long", "J"),
        ("Double", "D"),
    ];
    if let Some(simple) = name.strip_prefix("kotlin.") {
        for (k, j) in PRIMITIVES {
            if simple == k {
                return j.to_string();
            }
            if simple.strip_suffix("Array") == Some(k) {
                return format!("[{j}");
            }
        }
        let java = match simple {
            "Unit" => return "V".to_string(),
            "Any" => Some("java/lang/Object"),
            "Nothing" => Some("java/lang/Void"),
            "Annotation" => Some("java/lang/annotation/Annotation"),
            "String" | "CharSequence" | "Throwable" | "Cloneable" | "Number" | "Comparable"
            | "Enum" => None,
            "collections.Iterable" | "collections.MutableIterable" => Some("java/lang/Iterable"),
            "collections.Map$Entry" | "collections.MutableMap$MutableEntry" => {
                Some("java/util/Map$Entry")
            }
            _ => None,
        };
        if let Some(java) = java {
            return format!("L{java};");
        }
        if matches!(
            simple,
            "String"
                | "CharSequence"
                | "Throwable"
                | "Cloneable"
                | "Number"
                | "Comparable"
                | "Enum"
        ) {
            return format!("Ljava/lang/{simple};");
        }
        if let Some(coll) = simple.strip_prefix("collections.") {
            let base = coll.strip_prefix("Mutable").unwrap_or(coll);
            if matches!(
                base,
                "Iterator" | "Collection" | "List" | "Set" | "Map" | "ListIterator"
            ) {
                return format!("Ljava/util/{base};");
            }
        }
        if let Some(n) = simple.strip_prefix("Function")
            && n.parse::<u8>().is_ok_and(|n| n <= 22)
        {
            return format!("Lkotlin/jvm/functions/Function{n};");
        }
        if let Some(n) = simple.strip_prefix("reflect.KFunction")
            && n.parse::<u8>().is_ok_and(|n| n <= 22)
        {
            return "Lkotlin/reflect/KFunction;".to_string();
        }
        if let Some(prim) = simple.strip_suffix("$Companion")
            && matches!(
                prim,
                "Char" | "Byte" | "Short" | "Int" | "Float" | "Long" | "Double" | "String" | "Enum"
            )
        {
            return format!("Lkotlin/jvm/internal/{prim}CompanionObject;");
        }
    }
    format!("L{};", name.replace('.', "/"))
}

/// The descriptor of a method whose parameters are `params` and whose
/// return type is `ret` (`void` for a constructor's `None`), when every one
/// is a class type. For a `suspend` function, appends the trailing
/// `Continuation` parameter and uses `Ljava/lang/Object;` as return descriptor.
fn default_method_desc<'t>(
    params: impl Iterator<Item = &'t KotlinType>,
    ret: Option<&KotlinType>,
    is_suspend: bool,
) -> Option<String> {
    let mut desc = String::from("(");
    for p in params {
        desc.push_str(&type_descriptor_for(p, DescriptorPosition::Value)?);
    }
    if is_suspend {
        desc.push_str("Lkotlin/coroutines/Continuation;");
    }
    desc.push(')');
    if is_suspend {
        desc.push_str("Ljava/lang/Object;");
    } else {
        match ret {
            Some(r) => desc.push_str(&type_descriptor_for(r, DescriptorPosition::Return)?),
            None => desc.push('V'),
        }
    }
    Some(desc)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Names(Vec<&'static str>);

    impl NameTable for Names {
        fn string(&self, index: u32) -> Option<SmolStr> {
            self.0.get(index as usize).map(|s| SmolStr::new(*s))
        }
        fn class_name(&self, index: u32) -> Option<SmolStr> {
            self.string(index)
        }
    }

    fn varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }

    fn field_varint(field: u32, v: u64, out: &mut Vec<u8>) {
        varint(u64::from(field) << 3, out);
        varint(v, out);
    }

    fn field_msg(field: u32, msg: &[u8], out: &mut Vec<u8>) {
        varint((u64::from(field) << 3) | 2, out);
        varint(msg.len() as u64, out);
        out.extend_from_slice(msg);
    }

    #[test]
    fn metadata_field_counts_are_bounded() {
        let names = Names(vec![]);
        let ctx = Ctx::new(&names, Flavor::Klib);
        let mut msg = [16, 0].repeat(1 << 20);
        assert!(ctx.decode_package(&msg).is_ok());
        msg.extend_from_slice(&[16, 0]);
        assert!(ctx.decode_package(&msg).is_err());
        let mut indices = vec![0; 1 << 20];
        assert!(
            Reader::new(&[1, 0])
                .repeated_index(WIRE_LEN, &mut indices)
                .is_err()
        );
    }

    #[test]
    fn metadata_rejects_out_of_range_field_numbers() {
        let names = Names(vec![]);
        let ctx = Ctx::new(&names, Flavor::Klib);
        for field in [0, 1 << 29] {
            let mut msg = Vec::new();
            field_varint(field, 3, &mut msg);
            assert!(ctx.decode_package(&msg).is_err(), "field {field}");
        }
        let mut msg = Vec::new();
        field_varint((1 << 29) - 1, 3, &mut msg);
        assert_eq!(ctx.decode_package(&msg).unwrap(), DecodedPackage::default());
    }

    #[test]
    fn metadata_uses_reference_array_elements_and_nonvoid_fields() {
        let int = KotlinType::class("kotlin.Int");
        let array = |argument| KotlinType {
            arguments: vec![argument],
            ..KotlinType::class("kotlin.Array")
        };
        let ints = array(KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty: int.clone(),
        });
        let projected = array(KotlinTypeProjection::Type {
            variance: KotlinVariance::In,
            ty: int,
        });
        let primitive = KotlinType::class("kotlin.IntArray");
        let stars = array(KotlinTypeProjection::Star);
        assert_eq!(
            default_method_desc(
                [&ints, &primitive, &projected, &stars].into_iter(),
                Some(&ints),
                false
            )
            .as_deref(),
            Some(
                "([Ljava/lang/Integer;[I[Ljava/lang/Object;[Ljava/lang/Object;)[Ljava/lang/Integer;"
            )
        );
        let names = Names(vec![]);
        let ctx = Ctx::new(&names, Flavor::Jvm);
        let signature = ctx
            .jvm_property_signature(Some(&[10, 0]), "unit", &KotlinType::class("kotlin.Unit"))
            .unwrap();
        assert_eq!(signature.field.unwrap().desc, "Lkotlin/Unit;");
    }

    #[test]
    fn metadata_member_budget_exhaustion_fails_the_container() {
        let names = Names(vec!["p.C"]);
        let ctx = Ctx::new(&names, Flavor::Jvm);
        let mut class = Vec::new();
        field_msg(9, &[16, 0, 26, 2, 48, 0], &mut class);
        ctx.remaining.types.set(0);
        assert!(matches!(
            ctx.decode_class(&class),
            Err(ProtoError::TooManyTypes)
        ));

        let mut package = Vec::new();
        field_msg(30, &[10, 2, 48, 0], &mut package);
        field_msg(3, &[16, 0, 56, 0], &mut package);
        let ctx = Ctx::new(&names, Flavor::Klib);
        ctx.remaining.table_bytes.set(0);
        assert!(matches!(
            ctx.decode_package(&package),
            Err(ProtoError::TypeTableTooLarge)
        ));

        // A fragment's class uses its own type table, whose first type
        // names itself as its outer type. A class limit must also reach
        // both built-ins and klib fragment readers.
        let mut class = Vec::new();
        field_msg(30, &[10, 2, 88, 0], &mut class);
        field_msg(9, &[16, 0, 56, 0], &mut class);
        let mut fragment = Vec::new();
        field_msg(4, &class, &mut fragment);
        for flavor in [Flavor::Klib, Flavor::Builtins] {
            assert!(matches!(
                crate::kotlin_builtins::parse_fragment(&fragment, flavor, None),
                Err(ProtoError::TooDeep)
            ));
        }
    }

    #[test]
    fn metadata_repeated_type_messages_have_a_byte_limit() {
        let names = Names(vec!["p.C"]);
        let mut ty = vec![48, 0];
        // Even a length-delimited unknown extension can be referenced
        // repeatedly through a single compact type-table index.
        field_msg(1000, &[0; 4096], &mut ty);
        let mut table = Vec::new();
        field_msg(1, &ty, &mut table);
        let ctx = Ctx::new(&names, Flavor::Klib)
            .with_table(Some(&table))
            .unwrap();
        assert!(ctx.type_at(0, 0).is_ok());
        assert!(
            (0..16_384).any(|_| matches!(ctx.type_at(0, 0), Err(ProtoError::TypeTableTooLarge)))
        );
    }

    #[test]
    fn metadata_nested_scopes_share_inherited_tables() {
        let names = Names(vec!["T", "U"]);
        let outer = Ctx::new(&names, Flavor::Jvm)
            .with_tables(Some(&[10, 2, 56, 0]), Some(&[10, 0]))
            .unwrap();
        let (outer, _) = outer.enter_type_params(&[&[8, 0, 16, 0]]).unwrap();
        let (inner, _) = outer.enter_type_params(&[&[8, 0, 16, 1]]).unwrap();
        assert_eq!(outer.scope.name(0).unwrap(), "T");
        assert_eq!(inner.scope.name(0).unwrap(), "U");
        assert_eq!(inner.types.types.as_ptr(), outer.types.types.as_ptr());
        assert_eq!(
            inner.version_reqs.hidden_api_versions.as_ptr(),
            outer.version_reqs.hidden_api_versions.as_ptr()
        );
    }

    #[test]
    fn a_truncated_length_is_an_error() {
        let mut r = Reader::new(&[0x0a, 0x05, 0x01]);
        let (f, w) = r.tag().unwrap();
        assert_eq!(r.message(f, w), Err(ProtoError::Truncated));
    }

    /// A class whose `function` field (9) arrives as a varint, as a package
    /// payload read as a class would, fails rather than misreading offsets.
    #[test]
    fn a_wire_type_mismatch_is_an_error() {
        struct NoNames;
        impl NameTable for NoNames {
            fn string(&self, _: u32) -> Option<SmolStr> {
                None
            }
            fn class_name(&self, _: u32) -> Option<SmolStr> {
                None
            }
        }
        let mut class = Vec::new();
        field_varint(9, 3, &mut class);
        let ctx = Ctx::new(&NoNames, Flavor::Jvm);
        assert!(matches!(
            ctx.decode_class(&class),
            Err(ProtoError::WireType { .. })
        ));
    }

    #[test]
    fn an_overlong_varint_is_an_error() {
        let mut r = Reader::new(&[0xff; 12]);
        assert_eq!(r.varint(), Err(ProtoError::VarintOverflow));
    }

    #[test]
    fn a_ten_byte_varint_cannot_exceed_u64() {
        let mut bytes = [0xff; 10];
        bytes[9] = 1;
        assert_eq!(Reader::new(&bytes).varint(), Ok(u64::MAX));
        bytes[9] = 2;
        assert_eq!(
            Reader::new(&bytes).varint(),
            Err(ProtoError::VarintOverflow)
        );
        // Even a zero payload in the first nine bytes cannot make room for
        // the additional high bit in the last byte.
        bytes[..9].fill(0x80);
        assert_eq!(Reader::new(&bytes).bytes(), Err(ProtoError::VarintOverflow));
    }

    #[test]
    fn a_huge_length_does_not_overflow() {
        let mut data = Vec::new();
        varint(u64::MAX, &mut data);
        let mut r = Reader::new(&data);
        assert_eq!(r.bytes(), Err(ProtoError::Truncated));
    }

    /// `Map<K, V>.get(key: K): V?`: the nullable type-parameter return and
    /// the type parameters a class scope names resolve.
    #[test]
    fn a_nullable_type_parameter_type_decodes() {
        let names = Names(vec!["K", "V", "get", "key"]);
        let mut ctx = Ctx::new(&names, Flavor::Builtins);
        ctx.scope = ctx.scope.extended(vec![(0, "K".into()), (1, "V".into())]);
        let mut ret = Vec::new();
        field_varint(3, 1, &mut ret); // nullable
        field_varint(7, 1, &mut ret); // type_parameter = V
        let mut key_ty = Vec::new();
        field_varint(7, 0, &mut key_ty);
        let mut param = Vec::new();
        field_varint(2, 3, &mut param);
        field_msg(3, &key_ty, &mut param);
        let mut f = Vec::new();
        field_varint(2, 2, &mut f);
        field_msg(3, &ret, &mut f);
        field_msg(6, &param, &mut f);
        let func = ctx.decode_function(&f).unwrap();
        assert_eq!(func.name, "get");
        assert!(func.return_type.nullable);
        assert_eq!(
            func.return_type.classifier,
            KotlinClassifier::TypeParameter {
                id: 1,
                name: "V".into()
            }
        );
        assert_eq!(func.value_parameters[0].name, "key");
        assert!(!func.value_parameters[0].ty.nullable);
    }

    /// `List<out E>`: an argument's projection is its use-site variance.
    #[test]
    fn a_projection_keeps_its_variance() {
        let names = Names(vec!["kotlin.collections.List", "kotlin.String"]);
        let ctx = Ctx::new(&names, Flavor::Builtins);
        let mut inner = Vec::new();
        field_varint(6, 1, &mut inner);
        let mut arg = Vec::new();
        field_varint(1, 1, &mut arg); // OUT
        field_msg(2, &inner, &mut arg);
        let mut star = Vec::new();
        field_varint(1, 3, &mut star);
        let mut ty = Vec::new();
        field_varint(6, 0, &mut ty);
        field_msg(2, &arg, &mut ty);
        field_msg(2, &star, &mut ty);
        let t = ctx.decode_type(&ty, 0).unwrap();
        assert_eq!(t.class_name(), Some("kotlin.collections.List"));
        assert!(matches!(
            &t.arguments[0],
            KotlinTypeProjection::Type { variance: KotlinVariance::Out, ty } if ty.class_name() == Some("kotlin.String")
        ));
        assert_eq!(t.arguments[1], KotlinTypeProjection::Star);
    }

    /// A type table whose type refers to itself is an error, not a stack
    /// overflow.
    #[test]
    fn a_cyclic_type_table_is_bounded() {
        let names = Names(vec!["a.B"]);
        let mut ty = Vec::new();
        field_varint(11, 0, &mut ty); // outer_type_id = 0, itself
        let mut table = Vec::new();
        field_msg(1, &ty, &mut table);
        let mut ctx = Ctx::new(&names, Flavor::Jvm);
        ctx.types = TypeTable::parse(&table).unwrap();
        assert_eq!(ctx.type_at(0, 0), Err(ProtoError::TooDeep));
    }

    #[test]
    fn first_nullable_rejects_a_length_delimited_field() {
        assert!(matches!(
            TypeTable::parse(&[0x12, 0]),
            Err(ProtoError::WireType { field: 2, wire: 2 })
        ));
    }

    #[test]
    fn shared_type_references_have_a_total_expansion_limit() {
        let names = Names(vec!["a.B"]);
        let mut table = Vec::new();
        field_msg(1, &[0x30, 0], &mut table);
        // Each entry refers to its predecessor twice, well below MAX_DEPTH.
        for i in 0..16 {
            let mut ty = Vec::new();
            field_varint(11, i, &mut ty);
            field_varint(14, i, &mut ty);
            field_msg(1, &ty, &mut table);
        }
        let mut ctx = Ctx::new(&names, Flavor::Jvm);
        ctx.types = TypeTable::parse(&table).unwrap();
        assert!(matches!(ctx.type_at(16, 0), Err(ProtoError::TooManyTypes)));
        let mut next = Vec::new();
        field_varint(2, 0, &mut next);
        field_msg(3, &[0x30, 0], &mut next);
        assert!(matches!(
            ctx.decode_function(&next),
            Err(ProtoError::TooManyTypes)
        ));
        assert!(Ctx::new(&names, Flavor::Jvm).decode_function(&next).is_ok());
    }

    #[test]
    fn declaration_types_parameters_and_flags_survive_decoding() {
        let names = Names(vec!["p.T", "p.Child", "f"]);
        let ctx = Ctx::new(&names, Flavor::Jvm);
        assert_eq!(
            ctx.decode_annotation_value(&[16, 10], 0).unwrap(),
            KotlinAnnotationValue::Byte(5)
        );
        let ty = [48, 0];
        let mut ret = vec![8, 2, 48, 0];
        field_msg(5, &ty, &mut ret);
        field_msg(13, &[96, 1], &mut ret);
        let mut param = vec![8, 6, 16, 1];
        field_msg(3, &ty, &mut param);
        let mut f = vec![16, 2];
        field_varint(9, 6 | (1 << 9) | (1 << 11) | (1 << 12) | (1 << 14), &mut f);
        field_msg(3, &ret, &mut f);
        field_msg(4, &[8, 0, 16, 0, 24, 1], &mut f);
        field_msg(10, &ty, &mut f);
        field_msg(13, &param, &mut f);
        field_msg(6, &param, &mut f);
        param[1] = 8;
        field_msg(4, &ty, &mut param);
        field_msg(6, &param, &mut f);
        let fun = ctx.decode_function(&f).unwrap();
        for flag in [
            KotlinModifiers::INFIX,
            KotlinModifiers::TAILREC,
            KotlinModifiers::EXTERNAL,
            KotlinModifiers::EXPECT,
        ] {
            assert!(fun.modifiers.contains(flag));
        }
        assert!(fun.type_parameters[0].reified);
        assert!(fun.context_receivers.is_empty());
        assert!(fun.value_parameters[0].crossinline && fun.value_parameters[0].declares_default);
        assert!(
            fun.value_parameters[1].noinline
                && fun.value_parameters[1].vararg_element_type.is_some()
        );
        assert!(fun.return_type.definitely_non_null);
        assert!(fun.return_type.flexible_upper_bound.is_some());
        assert!(matches!(
            fun.return_type.abbreviation.unwrap().classifier,
            KotlinClassifier::TypeAlias(_)
        ));
        let alias = ctx.decode_type_alias(&[16, 1, 50, 2, 48, 0]).unwrap();
        assert_eq!(alias.expanded_type.unwrap(), fun.context_parameters[0].ty);
        let mut class = vec![24, 0];
        field_varint(16, 1, &mut class);
        assert_eq!(
            ctx.decode_class(&class).unwrap().sealed_subclasses,
            ["p.Child"]
        );
    }

    /// The type table's `first_nullable` makes every type from it on
    /// nullable.
    #[test]
    fn first_nullable_marks_the_tail_of_the_table() {
        let names = Names(vec!["a.B"]);
        let mut ty = Vec::new();
        field_varint(6, 0, &mut ty);
        let mut table = Vec::new();
        field_msg(1, &ty, &mut table);
        field_msg(1, &ty, &mut table);
        field_varint(2, 1, &mut table);
        let mut ctx = Ctx::new(&names, Flavor::Jvm);
        ctx.types = TypeTable::parse(&table).unwrap();
        assert!(!ctx.type_at(0, 0).unwrap().nullable);
        assert!(ctx.type_at(1, 0).unwrap().nullable);
    }

    /// The default `ProtoBuf.Property` flags, `old_flags = 2054`, are a
    /// public final `val` with a getter (`518`).
    #[test]
    fn old_property_flags_convert_to_the_new_layout() {
        assert_eq!(old_flags(2054), 518);
        assert_eq!(old_flags(6), 6);
    }

    #[test]
    fn class_mapper_matches_kotlin() {
        assert_eq!(map_class("kotlin.Int"), "I");
        assert_eq!(map_class("kotlin.IntArray"), "[I");
        assert_eq!(map_class("kotlin.Unit"), "V");
        assert_eq!(map_class("kotlin.String"), "Ljava/lang/String;");
        assert_eq!(
            map_class("kotlin.collections.MutableList"),
            "Ljava/util/List;"
        );
        assert_eq!(
            map_class("kotlin.collections.Map$Entry"),
            "Ljava/util/Map$Entry;"
        );
        assert_eq!(
            map_class("kotlin.Function1"),
            "Lkotlin/jvm/functions/Function1;"
        );
        assert_eq!(
            map_class("kotlin.Int$Companion"),
            "Lkotlin/jvm/internal/IntCompanionObject;"
        );
        assert_eq!(map_class("a.b.Outer$Inner"), "La/b/Outer$Inner;");
    }

    /// A constructor's visibility is three bits and `IS_SECONDARY` the next.
    #[test]
    fn constructor_flags_follow_the_shared_visibility_field() {
        let names = Names(vec![]);
        let ctx = Ctx::new(&names, Flavor::Builtins);
        let mut c = Vec::new();
        field_varint(1, (1 << 4) | (3 << 1), &mut c);
        let ctor = ctx.decode_constructor(&c).unwrap();
        assert!(ctor.is_secondary);
        assert_eq!(ctor.visibility, KotlinVisibility::Public);
        let mut internal = Vec::new();
        field_varint(1, 0, &mut internal);
        let ctor = ctx.decode_constructor(&internal).unwrap();
        assert!(!ctor.is_secondary);
        assert_eq!(ctor.visibility, KotlinVisibility::Internal);
    }

    /// A `ProtoBuf.Effect` with non-zero `condition_kind` (`RETURNS_CONDITION`
    /// or `HOLDSIN_CONDITION`) is tagged as `Other`, not `ReturnsNotNull`.
    #[test]
    fn non_conclusion_effect_condition_kind_maps_to_other() {
        let names = Names(vec![]);
        let ctx = Ctx::new(&names, Flavor::Jvm);
        let mut cond = Vec::new();
        field_varint(1, 3, &mut cond); // negated | is_null_predicate
        field_varint(2, 1, &mut cond); // param 0 != null

        let mut standard = Vec::new();
        field_varint(1, 2, &mut standard); // RETURNS_NOT_NULL
        field_msg(3, &cond, &mut standard);
        assert_eq!(
            ctx.decode_effect(&standard).unwrap().kind,
            KotlinEffectKind::ReturnsNotNull
        );

        let mut reversed = standard;
        field_varint(5, 1, &mut reversed); // RETURNS_CONDITION
        assert_eq!(
            ctx.decode_effect(&reversed).unwrap().kind,
            KotlinEffectKind::Other(1)
        );
    }

    /// Hidden `API_VERSION` entries in `VersionRequirementTable` decode on
    /// classes, functions, properties, constructors, and type aliases
    /// (preserving patch versions), while non-hidden or non-`API_VERSION`
    /// entries are ignored.
    #[test]
    fn hidden_api_version_requirements_decode_from_table() {
        let names = Names(vec![
            "kotlin.Unit",
            "newFn",
            "otherFn",
            "newProp",
            "NewAlias",
            "p/MyClass",
        ]);
        // Entry 0: compact version 2.0.20 (2 | (0 << 3) | (20 << 7)), HIDDEN (2), API_VERSION (2).
        let mut req_compact_patch = Vec::new();
        field_varint(1, 2 | (20 << 7), &mut req_compact_patch);
        field_varint(3, 2, &mut req_compact_patch);
        field_varint(6, 2, &mut req_compact_patch);
        // Entry 1: ERROR (1), API_VERSION (2) — not hidden.
        let mut req_error_api = Vec::new();
        field_varint(1, (2 << 3) | 2, &mut req_error_api);
        field_varint(3, 1, &mut req_error_api);
        field_varint(6, 2, &mut req_error_api);
        // Entry 2: full version 2.4.1 (2 | (4 << 8) | (1 << 16)), HIDDEN (2), API_VERSION (2).
        let mut req_full_patch = Vec::new();
        field_varint(2, 2 | (4 << 8) | (1 << 16), &mut req_full_patch);
        field_varint(3, 2, &mut req_full_patch);
        field_varint(6, 2, &mut req_full_patch);

        let mut req_table = Vec::new();
        field_msg(1, &req_compact_patch, &mut req_table);
        field_msg(1, &req_error_api, &mut req_table);
        field_msg(1, &req_full_patch, &mut req_table);

        let mut ret = Vec::new();
        field_varint(6, 0, &mut ret);
        let mut fn_new = Vec::new();
        field_varint(2, 1, &mut fn_new);
        field_msg(3, &ret, &mut fn_new);
        field_varint(31, 0, &mut fn_new);
        field_varint(31, 2, &mut fn_new);
        let mut fn_other = Vec::new();
        field_varint(2, 2, &mut fn_other);
        field_msg(3, &ret, &mut fn_other);
        field_varint(31, 1, &mut fn_other);

        let mut prop_new = Vec::new();
        field_varint(2, 3, &mut prop_new);
        field_msg(3, &ret, &mut prop_new);
        field_varint(31, 0, &mut prop_new);

        let mut alias_new = Vec::new();
        field_varint(2, 4, &mut alias_new);
        field_msg(4, &ret, &mut alias_new);
        field_msg(6, &ret, &mut alias_new);
        field_varint(31, 2, &mut alias_new);

        let mut pkg = Vec::new();
        field_msg(3, &fn_new, &mut pkg);
        field_msg(3, &fn_other, &mut pkg);
        field_msg(4, &prop_new, &mut pkg);
        field_msg(5, &alias_new, &mut pkg);
        field_msg(32, &req_table, &mut pkg);

        let decoded = Ctx::new(&names, Flavor::Jvm).decode_package(&pkg).unwrap();
        assert_eq!(decoded.functions[0].hidden_api_since, Some((2, 4, 1)));
        assert_eq!(decoded.functions[1].hidden_api_since, None);
        assert_eq!(decoded.properties[0].hidden_api_since, Some((2, 0, 20)));
        assert_eq!(decoded.type_aliases[0].hidden_api_since, Some((2, 4, 1)));

        // Class and constructor `version_requirement` fields.
        let mut ctor = Vec::new();
        field_varint(31, 0, &mut ctor);
        let mut cls = Vec::new();
        field_varint(3, 5, &mut cls);
        field_msg(8, &ctor, &mut cls);
        field_varint(31, 2, &mut cls);
        field_msg(32, &req_table, &mut cls);
        let decoded_cls = Ctx::new(&names, Flavor::Jvm).decode_class(&cls).unwrap();
        assert_eq!(decoded_cls.hidden_api_since, Some((2, 4, 1)));
        assert_eq!(
            decoded_cls.constructors[0].hidden_api_since,
            Some((2, 0, 20))
        );
    }

    /// Property getter and setter annotations decode across JVM core fields
    /// (15/16), Builtins extensions (152/153), and Klib extensions (177/178).
    #[test]
    fn property_accessor_annotations_decode_across_flavors() {
        let names = Names(vec![
            "kotlin.Int",
            "prop",
            "kotlin.SinceKotlin",
            "version",
            "2.1",
        ]);
        let mut val_msg = Vec::new();
        field_varint(1, 8, &mut val_msg); // STRING
        field_varint(5, 4, &mut val_msg); // "2.1"
        let mut arg_msg = Vec::new();
        field_varint(1, 3, &mut arg_msg); // "version"
        field_msg(2, &val_msg, &mut arg_msg);
        let mut ann = Vec::new();
        field_varint(1, 2, &mut ann); // "kotlin/SinceKotlin"
        field_msg(2, &arg_msg, &mut ann);

        let mut ret = Vec::new();
        field_varint(6, 0, &mut ret);

        for (flavor, getter_field, setter_field) in [
            (Flavor::Jvm, 15, 16),
            (Flavor::Builtins, 152, 153),
            (Flavor::Klib, 177, 178),
        ] {
            let mut prop = Vec::new();
            // Modern Property flags (field 11): IS_VAR (bit 8) | HAS_GETTER (bit 9) | HAS_SETTER (bit 10).
            field_varint(11, (1 << 8) | (1 << 9) | (1 << 10), &mut prop);
            field_varint(2, 1, &mut prop);
            field_msg(3, &ret, &mut prop);
            field_msg(getter_field, &ann, &mut prop);
            field_msg(setter_field, &ann, &mut prop);

            let mut pkg = Vec::new();
            field_msg(4, &prop, &mut pkg);

            let decoded = Ctx::new(&names, flavor).decode_package(&pkg).unwrap();
            let p = &decoded.properties[0];
            let getter = p.getter.as_ref().unwrap();
            let setter = p.setter.as_ref().unwrap();
            assert_eq!(getter.annotations.len(), 1, "{flavor:?}");
            assert_eq!(getter.annotations[0].class, "kotlin.SinceKotlin");
            assert_eq!(setter.annotations.len(), 1, "{flavor:?}");
            assert_eq!(setter.annotations[0].class, "kotlin.SinceKotlin");
        }
    }

    #[test]
    fn default_method_desc_handles_suspend_nullable_primitives_and_arrays() {
        let mut nullable_int = KotlinType::class("kotlin.Int");
        nullable_int.nullable = true;
        let string = KotlinType::class("kotlin.String");
        let mut string_array = KotlinType::class("kotlin.Array");
        string_array.arguments.push(KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty: string.clone(),
        });
        let unit = KotlinType::class("kotlin.Unit");
        let suspend_fn = KotlinType::class("kotlin.coroutines.SuspendFunction1");
        assert_eq!(
            default_method_desc(
                [&string, &nullable_int, &string_array, &unit, &suspend_fn].into_iter(),
                Some(&string),
                true,
            )
            .as_deref(),
            Some(
                "(Ljava/lang/String;Ljava/lang/Integer;[Ljava/lang/String;Lkotlin/Unit;Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;"
            )
        );
        assert_eq!(
            default_method_desc([&string].into_iter(), Some(&unit), false).as_deref(),
            Some("(Ljava/lang/String;)V")
        );
    }

    #[test]
    fn decode_type_populates_raw_class_id_only_for_dollar_names() {
        struct RawNames(Vec<&'static str>);
        impl NameTable for RawNames {
            fn string(&self, index: u32) -> Option<SmolStr> {
                self.0.get(index as usize).map(|s| SmolStr::new(*s))
            }
            fn class_name(&self, index: u32) -> Option<SmolStr> {
                let raw = self.0.get(index as usize)?;
                Some(crate::kotlin_metadata::class_id_to_stub(raw))
            }
            fn raw_class_name(&self, index: u32) -> Option<SmolStr> {
                let raw = self.0.get(index as usize)?;
                let trimmed = raw.strip_prefix('.').unwrap_or(raw);
                let classes = trimmed.rsplit_once('/').map_or(trimmed, |(_, c)| c);
                classes.contains('$').then(|| SmolStr::new(trimmed))
            }
        }
        let names = RawNames(vec!["p/Outer.Inner", "p/Outer$1.Inner$2", "p/Foo$Bar"]);
        let ctx = Ctx::new(&names, Flavor::Jvm);

        let mut ordinary = Vec::new();
        field_varint(6, 0, &mut ordinary);
        let ty = ctx.decode_type(&ordinary, 0).unwrap();
        assert_eq!(
            ty.classifier,
            KotlinClassifier::Class("p.Outer$Inner".into())
        );
        assert_eq!(ty.raw_class_id(), None);
        assert!(std::mem::size_of::<KotlinTypeProjection>() <= 128);

        let mut nested_dollar = Vec::new();
        field_varint(6, 1, &mut nested_dollar);
        let ty = ctx.decode_type(&nested_dollar, 0).unwrap();
        assert_eq!(
            ty.classifier,
            KotlinClassifier::Class("p.Outer$1$Inner$2".into())
        );
        assert_eq!(ty.raw_class_id(), Some("p/Outer$1.Inner$2"));

        let mut alias_dollar = Vec::new();
        field_varint(12, 2, &mut alias_dollar);
        let ty = ctx.decode_type(&alias_dollar, 0).unwrap();
        assert_eq!(
            ty.classifier,
            KotlinClassifier::TypeAlias("p.Foo$Bar".into())
        );
        assert_eq!(ty.raw_class_id(), Some("p/Foo$Bar"));
    }
}
