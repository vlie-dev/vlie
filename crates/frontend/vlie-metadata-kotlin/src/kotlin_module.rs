// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `META-INF/<module>.kotlin_module` decoding (`JvmModuleProtoBuf.Module`).
//!
//! kotlinc writes one such file per module into its JAR. It names, for each
//! package, the classes that hold the package's top-level declarations: the
//! single-file facades (`StringsKt`) and the multi-file parts
//! (`CollectionsKt___CollectionsKt`) with the facade each belongs to. Read
//! once per archive, it answers "which classes of this package are Kotlin
//! facades" without parsing every class of the package.
//!
//! ## File format
//!
//! ```text
//! [int32 BE: n] [int32 BE * n: metadata version]
//! [int32 BE: flags]                     -- from version 1.4 on
//! [JvmModuleProtoBuf.Module]            -- to the end
//! ```
//!
//! `Module` fields: `1` package parts (repeated `PackageParts`), `3` JVM
//! package names (repeated string). `PackageParts` fields: `1` package FQ
//! name, `2` part short class names, `3` per part a one-based index into
//! `4`, the multi-file facade short names (packed, `0` for none), `5` parts
//! whose JVM package differs, `6` per such part an index into the module's
//! JVM package names, `7` per such part a one-based facade index.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::kotlin_proto::{ProtoError, Reader};

/// The most version words a header may declare.
const MAX_VERSION_WORDS: usize = 16;

/// Expanded name and part storage across all module files of an archive.
pub const MAX_MODULE_MAPPING_BYTES: usize = 256 << 20;

/// One Kotlin module's package parts.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct KotlinModuleMapping {
    /// The metadata version the module file was written with.
    pub version: Vec<u32>,
    /// Per package, its facade and part classes, each a binary class name
    /// with `.` for `/`, in the order the module lists them.
    pub packages: FxHashMap<SmolStr, Vec<KotlinPackagePart>>,
}

/// One class holding a package's top-level declarations.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct KotlinPackagePart {
    /// The part class, `kotlin.collections.CollectionsKt___CollectionsKt`.
    pub class: SmolStr,
    /// The multi-file facade the part belongs to,
    /// `kotlin.collections.CollectionsKt`; `None` for a single-file facade.
    pub facade: Option<SmolStr>,
}

impl KotlinModuleMapping {
    /// The classes of `package` that hold top-level declarations: every
    /// part, and every multi-file facade after its first part, each once.
    pub fn facade_classes(&self, package: &str) -> Vec<&str> {
        let Some(parts) = self.packages.get(package) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = FxHashSet::default();
        for part in parts {
            for class in std::iter::once(&part.class).chain(part.facade.iter()) {
                if seen.insert(class.as_str()) {
                    out.push(class.as_str());
                }
            }
        }
        out
    }
}

/// Merge module files without repeatedly scanning the parts already collected.
#[derive(Default)]
pub struct ModuleMappings {
    mapping: Option<KotlinModuleMapping>,
    seen: FxHashMap<SmolStr, FxHashSet<KotlinPackagePart>>,
}

impl ModuleMappings {
    pub fn add(&mut self, other: KotlinModuleMapping) {
        let mapping = self.mapping.get_or_insert_with(Default::default);
        if mapping.version.is_empty() {
            mapping.version = other.version;
        }
        for (package, parts) in other.packages {
            let seen = self.seen.entry(package.clone()).or_default();
            let entry = mapping.packages.entry(package).or_default();
            for part in parts {
                if seen.insert(part.clone()) {
                    entry.push(part);
                }
            }
        }
    }

    pub fn finish(self) -> Option<KotlinModuleMapping> {
        self.mapping
    }
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Decode one `.kotlin_module` file.
pub fn parse_kotlin_module(bytes: &[u8]) -> Result<KotlinModuleMapping, ProtoError> {
    let mut remaining = MAX_MODULE_MAPPING_BYTES;
    parse_kotlin_module_with_budget(bytes, &mut remaining)
}

pub fn parse_kotlin_module_with_budget(
    bytes: &[u8],
    remaining: &mut usize,
) -> Result<KotlinModuleMapping, ProtoError> {
    let count = be_u32(bytes, 0).ok_or(ProtoError::Truncated)? as usize;
    if count > MAX_VERSION_WORDS {
        return Err(ProtoError::TooDeep);
    }
    let mut version = Vec::with_capacity(count);
    for i in 0..count {
        version.push(be_u32(bytes, 4 + 4 * i).ok_or(ProtoError::Truncated)?);
    }
    let mut at = 4 + 4 * count;
    let at_least_1_4 = matches!(version.as_slice(), [major, minor, ..] if (*major, *minor) >= (1, 4))
        || version.first().is_some_and(|major| *major > 1);
    if at_least_1_4 {
        be_u32(bytes, at).ok_or(ProtoError::Truncated)?;
        at += 4;
    }
    let body = bytes.get(at..).ok_or(ProtoError::Truncated)?;
    let mut parts_msgs = Vec::new();
    let mut jvm_packages: Vec<SmolStr> = Vec::new();
    let mut r = Reader::new(body);
    while !r.at_end() {
        let (field, wire) = r.tag()?;
        match field {
            1 => parts_msgs.push(r.message(field, wire)?),
            3 => jvm_packages.push(dotted_name(r.message(field, wire)?)?),
            _ => r.skip(wire)?,
        }
    }
    let mut mapping = KotlinModuleMapping {
        version,
        packages: FxHashMap::default(),
    };
    for msg in parts_msgs {
        parse_package_parts(msg, &jvm_packages, &mut mapping, remaining)?;
    }
    Ok(mapping)
}

fn valid_segment(name: &str) -> bool {
    !name.is_empty() && !name.contains(['.', '/', ';', '[', '\0'])
}

fn short_name(bytes: &[u8]) -> Result<SmolStr, ProtoError> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|s| valid_segment(s))
        .map(SmolStr::new)
        .ok_or(ProtoError::Missing("valid Kotlin module short class name"))
}

fn dotted_name(bytes: &[u8]) -> Result<SmolStr, ProtoError> {
    let name = std::str::from_utf8(bytes)
        .ok()
        .filter(|s| s.is_empty() || s.split(['/', '.']).all(valid_segment))
        .ok_or(ProtoError::Missing("valid Kotlin module package name"))?;
    Ok(SmolStr::new(name.replace('/', ".")))
}

fn charge(remaining: &mut usize, bytes: usize) -> Result<(), ProtoError> {
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or(ProtoError::ModuleMappingTooLarge)?;
    Ok(())
}

fn qualified(package: &str, short: &str, remaining: &mut usize) -> Result<SmolStr, ProtoError> {
    charge(
        remaining,
        package.len().saturating_add(short.len()).saturating_add(1),
    )?;
    Ok(if package.is_empty() {
        SmolStr::new(short)
    } else {
        smol_str::format_smolstr!("{package}.{short}")
    })
}

fn parse_package_parts(
    msg: &[u8],
    jvm_packages: &[SmolStr],
    mapping: &mut KotlinModuleMapping,
    remaining: &mut usize,
) -> Result<(), ProtoError> {
    let mut package = SmolStr::default();
    let mut short_names: Vec<SmolStr> = Vec::new();
    let mut facade_ids: Vec<u32> = Vec::new();
    let mut facade_names: Vec<SmolStr> = Vec::new();
    let mut jvm_short_names: Vec<SmolStr> = Vec::new();
    let mut jvm_package_ids: Vec<u32> = Vec::new();
    let mut jvm_facade_ids: Vec<u32> = Vec::new();
    let mut r = Reader::new(msg);
    while !r.at_end() {
        let (field, wire) = r.tag()?;
        match field {
            1 => package = dotted_name(r.message(field, wire)?)?,
            2 => short_names.push(short_name(r.message(field, wire)?)?),
            3 => r.repeated_index(wire, &mut facade_ids)?,
            4 => facade_names.push(short_name(r.message(field, wire)?)?),
            5 => jvm_short_names.push(short_name(r.message(field, wire)?)?),
            6 => r.repeated_index(wire, &mut jvm_package_ids)?,
            7 => r.repeated_index(wire, &mut jvm_facade_ids)?,
            _ => r.skip(wire)?,
        }
    }
    let facade = |ids: &[u32], i: usize, in_package: &str, remaining: &mut usize| {
        let Some(id) = ids.get(i).and_then(|id| id.checked_sub(1)) else {
            return Ok(None);
        };
        let name = facade_names
            .get(id as usize)
            .ok_or(ProtoError::Missing("multifile facade name"))?;
        qualified(in_package, name, remaining).map(Some)
    };
    charge(
        remaining,
        package.len().saturating_add(std::mem::size_of::<SmolStr>()),
    )?;
    let count = short_names.len().saturating_add(jvm_short_names.len());
    charge(
        remaining,
        count.saturating_mul(std::mem::size_of::<KotlinPackagePart>()),
    )?;
    let mut parts = Vec::with_capacity(count);
    for (i, short) in short_names.iter().enumerate() {
        parts.push(KotlinPackagePart {
            class: qualified(&package, short, remaining)?,
            facade: facade(&facade_ids, i, &package, remaining)?,
        });
    }
    for (i, short) in jvm_short_names.iter().enumerate() {
        let package_id = jvm_package_ids
            .get(i)
            .or(jvm_package_ids.last())
            .ok_or(ProtoError::Missing("JVM package id"))?;
        let jvm_package = jvm_packages
            .get(*package_id as usize)
            .ok_or(ProtoError::Missing("JVM package name"))?;
        parts.push(KotlinPackagePart {
            class: qualified(jvm_package, short, remaining)?,
            facade: facade(&jvm_facade_ids, i, jvm_package, remaining)?,
        });
    }
    mapping.packages.entry(package).or_default().extend(parts);
    Ok(())
}


