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

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::kotlin_proto::{ProtoError, Reader};

/// The most version words a header may declare.
const MAX_VERSION_WORDS: usize = 16;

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
        let mut out: Vec<&str> = Vec::new();
        for part in parts {
            for class in std::iter::once(&part.class).chain(part.facade.iter()) {
                if !out.contains(&class.as_str()) {
                    out.push(class);
                }
            }
        }
        out
    }

    /// Merge another module file of the same archive into this one.
    pub(crate) fn merge(&mut self, other: KotlinModuleMapping) {
        for (package, parts) in other.packages {
            let entry = self.packages.entry(package).or_default();
            for part in parts {
                if !entry.contains(&part) {
                    entry.push(part);
                }
            }
        }
        if self.version.is_empty() {
            self.version = other.version;
        }
    }
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Decode one `.kotlin_module` file.
pub fn parse_kotlin_module(bytes: &[u8]) -> Result<KotlinModuleMapping, ProtoError> {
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
            3 => jvm_packages.push(string(r.message(field, wire)?)),
            _ => r.skip(wire)?,
        }
    }
    let mut mapping = KotlinModuleMapping {
        version,
        packages: FxHashMap::default(),
    };
    for msg in parts_msgs {
        parse_package_parts(msg, &jvm_packages, &mut mapping)?;
    }
    Ok(mapping)
}

fn string(bytes: &[u8]) -> SmolStr {
    SmolStr::new(String::from_utf8_lossy(bytes))
}

fn qualified(package: &str, short: &str) -> SmolStr {
    if package.is_empty() {
        SmolStr::new(short)
    } else {
        smol_str::format_smolstr!("{package}.{short}")
    }
}

fn parse_package_parts(
    msg: &[u8],
    jvm_packages: &[SmolStr],
    mapping: &mut KotlinModuleMapping,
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
            1 => package = string(r.message(field, wire)?),
            2 => short_names.push(string(r.message(field, wire)?)),
            3 => r.repeated_index(wire, &mut facade_ids)?,
            4 => facade_names.push(string(r.message(field, wire)?)),
            5 => jvm_short_names.push(string(r.message(field, wire)?)),
            6 => r.repeated_index(wire, &mut jvm_package_ids)?,
            7 => r.repeated_index(wire, &mut jvm_facade_ids)?,
            _ => r.skip(wire)?,
        }
    }
    let facade = |ids: &[u32], i: usize, in_package: &str| {
        let id = ids.get(i)?.checked_sub(1)?;
        facade_names
            .get(id as usize)
            .map(|f| qualified(in_package, f))
    };
    let dotted = SmolStr::new(package.replace('/', "."));
    let mut parts: Vec<KotlinPackagePart> = short_names
        .iter()
        .enumerate()
        .map(|(i, short)| KotlinPackagePart {
            class: qualified(&dotted, short),
            facade: facade(&facade_ids, i, &dotted),
        })
        .collect();
    for (i, short) in jvm_short_names.iter().enumerate() {
        let Some(package_id) = jvm_package_ids.get(i).or(jvm_package_ids.last()) else {
            continue;
        };
        let Some(jvm_package) = jvm_packages.get(*package_id as usize) else {
            continue;
        };
        let jvm_package = jvm_package.replace('/', ".");
        parts.push(KotlinPackagePart {
            class: qualified(&jvm_package, short),
            facade: facade(&jvm_facade_ids, i, &jvm_package),
        });
    }
    mapping.packages.entry(dotted).or_default().extend(parts);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn string_field(field: u32, s: &str, out: &mut Vec<u8>) {
        varint(u64::from(field) << 3 | 2, out);
        varint(s.len() as u64, out);
        out.extend_from_slice(s.as_bytes());
    }

    fn module(parts: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for word in [3u32, 2, 4, 0, 0] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        varint(1 << 3 | 2, &mut bytes);
        varint(parts.len() as u64, &mut bytes);
        bytes.extend_from_slice(parts);
        bytes
    }

    #[test]
    fn parts_link_to_their_facade() {
        let mut parts = Vec::new();
        string_field(1, "kotlin/collections", &mut parts);
        string_field(2, "CollectionsKt___CollectionsKt", &mut parts);
        string_field(2, "MapsKt", &mut parts);
        // packed facade ids: part 0 → facade 1 (one-based), part 1 → none.
        varint(3 << 3 | 2, &mut parts);
        varint(2, &mut parts);
        parts.extend([1, 0]);
        string_field(4, "CollectionsKt", &mut parts);
        let mapping = parse_kotlin_module(&module(&parts)).unwrap();
        assert_eq!(mapping.version, vec![2, 4, 0]);
        assert_eq!(
            mapping.facade_classes("kotlin.collections"),
            vec![
                "kotlin.collections.CollectionsKt___CollectionsKt",
                "kotlin.collections.CollectionsKt",
                "kotlin.collections.MapsKt",
            ]
        );
    }

    #[test]
    fn truncated_and_hostile_headers_fail() {
        assert!(parse_kotlin_module(&[]).is_err());
        assert!(parse_kotlin_module(&[0, 0, 0, 2, 0, 0]).is_err());
        assert!(parse_kotlin_module(&[0xff, 0xff, 0xff, 0xff]).is_err());
    }

    /// A pre-1.4 module file has no flags word.
    #[test]
    fn an_old_module_file_has_no_flags() {
        let mut bytes = Vec::new();
        for word in [3u32, 1, 1, 16] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        let mut parts = Vec::new();
        string_field(1, "a", &mut parts);
        string_field(2, "BKt", &mut parts);
        varint(1 << 3 | 2, &mut bytes);
        varint(parts.len() as u64, &mut bytes);
        bytes.extend_from_slice(&parts);
        let mapping = parse_kotlin_module(&bytes).unwrap();
        assert_eq!(mapping.facade_classes("a"), vec!["a.BKt"]);
    }
}
