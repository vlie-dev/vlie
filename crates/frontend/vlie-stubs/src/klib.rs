// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin library (`.klib`) metadata reading.
//!
//! A `commonMain` compilation of a multiplatform project compiles against
//! metadata klibs rather than JARs: a klib component holds a `manifest`
//! properties file and, per package, `linkdata/package_<fq name>/*.knm`
//! fragments, each a `ProtoBuf.PackageFragment` with the klib extensions
//! ([`crate::kotlin_builtins::parse_fragment`]). A `.klib` archive puts its
//! one component under a top-level directory, `default/` by convention. A
//! multiplatform library's composite metadata archive, a `.jar`, holds one
//! component per source set under `<sourceSet>/default/`, which
//! [`read_composite`] reads each as its own klib.
//!
//! A klib's classes become metadata stubs like `.kotlin_builtins` ones, and
//! each fragment's package declarations a file facade stub named
//! `<package>.__<fragment>`, which no source spells.

use std::collections::BTreeSet;
use std::io::{Read, Seek};
use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::class_stub::ClassStub;
use crate::jar::{JarReadError, MetadataBudget};
use crate::kotlin_project_structure::ProjectStructure;
use crate::kotlin_proto::Flavor;

/// What a `.klib` declares.
#[derive(Debug, Default)]
pub struct KlibContents {
    /// The manifest's `unique_name`, the library's module name.
    pub unique_name: Option<SmolStr>,
    /// The library's classes and package facades.
    pub classes: Vec<ClassStub>,
}

/// What a composite metadata archive declares: each source set whose klib
/// it holds, most specific first, with that klib's contents.
#[derive(Debug, Default)]
pub(crate) struct CompositeContents {
    pub(crate) source_sets: Vec<(SmolStr, KlibContents)>,
}

/// A composite metadata archive's structure metadata and the source sets
/// whose klib it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositeArchive {
    /// What its `META-INF/kotlin-project-structure-metadata.json` declares.
    pub structure: ProjectStructure,
    /// The source sets the archive holds a klib component of, most
    /// specific first.
    pub source_sets: Vec<SmolStr>,
}

impl CompositeArchive {
    /// The composite metadata archive at `path`, or `None` when the path
    /// names no readable archive with structure metadata.
    pub fn open(path: &Path) -> Option<Self> {
        Self::from_file(path, vlie_runtime::filesystem::open_read(path).ok()?)
    }

    /// The composite metadata in an already opened archive file.
    pub fn from_file(path: &Path, file: std::fs::File) -> Option<Self> {
        if is_klib_path(path) {
            return None;
        }
        let mut archive = crate::jar::open_archive_file(file).ok()?;
        let structure = ProjectStructure::read(&mut archive).ok()??;
        let held: BTreeSet<SmolStr> = archive
            .file_names()
            .filter_map(Result::ok)
            .filter_map(|name| component_source_set(&name).map(SmolStr::new))
            .collect();
        let source_sets = structure.most_specific_first(&held);
        Some(Self {
            structure,
            source_sets,
        })
    }
}

/// The source set whose klib component a composite archive's entry `name`
/// is the manifest of, as in `commonMain/default/manifest`.
fn component_source_set(name: &str) -> Option<&str> {
    let mut parts = name.split('/');
    let (source_set, _component, file) = (parts.next()?, parts.next()?, parts.next()?);
    (parts.next().is_none() && file == "manifest" && source_set != "META-INF").then_some(source_set)
}

/// Whether `path` names a Kotlin library archive.
pub fn is_klib_path(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "klib")
}

/// Read the metadata of the klib `archive`: its manifest, which must be
/// present, and every root or named package fragment. A fragment that
/// fails to decode is skipped.
pub fn read_klib<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<KlibContents, JarReadError> {
    let mut budget = MetadataBudget::default();
    read_components(archive, 1, &mut budget)?
        .into_iter()
        .next()
        .map(|(_, contents)| contents)
        .ok_or_else(|| JarReadError::ParseFailed("klib has no manifest".into()))
}

/// Read the composite metadata archive `archive`, or `None` when it has no
/// structure metadata and so is none: each `<sourceSet>/<component>/` klib
/// component, read as [`read_klib`] reads a `.klib`, under its source set.
/// A source set holding several components declares what all of them do.
pub(crate) fn read_composite<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<Option<CompositeContents>, JarReadError> {
    let Some(structure) = ProjectStructure::read(archive)? else {
        return Ok(None);
    };
    let mut budget = MetadataBudget::default();
    let mut by_source_set: FxHashMap<SmolStr, KlibContents> = FxHashMap::default();
    for (prefix, contents) in read_components(archive, 2, &mut budget)? {
        let Some((source_set, _)) = prefix.split_once('/') else {
            continue;
        };
        if source_set == "META-INF" {
            continue;
        }
        let held = by_source_set.entry(SmolStr::new(source_set)).or_default();
        held.unique_name = held.unique_name.take().or(contents.unique_name);
        held.classes.extend(contents.classes);
    }
    let held: BTreeSet<SmolStr> = by_source_set.keys().cloned().collect();
    let source_sets = structure
        .most_specific_first(&held)
        .into_iter()
        .filter_map(|name| {
            let contents = by_source_set.remove(&name)?;
            Some((name, contents))
        })
        .collect();
    Ok(Some(CompositeContents { source_sets }))
}

/// Every klib component of `archive` whose manifest sits `depth`
/// directories deep, as (directory prefix, contents) in the order the
/// archive lists the manifests: `default/` for a `.klib`, and
/// `commonMain/default/` for a source set of a composite archive. A
/// fragment that fails to decode is skipped; the first declaration of a
/// name in a component wins.
fn read_components<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    depth: usize,
    budget: &mut MetadataBudget,
) -> Result<Vec<(String, KlibContents)>, JarReadError> {
    let mut components: Vec<(String, KlibContents)> = Vec::new();
    let mut by_prefix = FxHashMap::default();
    for i in 0..archive.len() {
        let Some(name) = archive.name_for_index(i).transpose()? else {
            continue;
        };
        if name.split('/').count() != depth + 1 || !name.ends_with("/manifest") {
            continue;
        }
        let prefix = name.trim_end_matches("manifest").to_owned();
        if by_prefix.contains_key(&prefix) {
            continue;
        }
        let manifest = budget.read(archive.by_index(i)?)?;
        let unique_name = String::from_utf8_lossy(&manifest)
            .lines()
            .find_map(|line| line.strip_prefix("unique_name="))
            .map(|n| SmolStr::new(n.trim()));
        by_prefix.insert(prefix.clone(), components.len());
        components.push((
            prefix,
            KlibContents {
                unique_name,
                classes: Vec::new(),
            },
        ));
    }
    let mut seen: Vec<FxHashSet<SmolStr>> = vec![FxHashSet::default(); components.len()];
    for i in 0..archive.len() {
        let Some(name) = archive.name_for_index(i).transpose()? else {
            continue;
        };
        // The component directory is the entry's first `depth` segments.
        let Some((cut, _)) = name.match_indices('/').nth(depth - 1) else {
            continue;
        };
        let Some(&component) = name.get(..=cut).and_then(|prefix| by_prefix.get(prefix)) else {
            continue;
        };
        let Some((package, stem)) = name.get(cut + 1..).and_then(fragment_path) else {
            continue;
        };
        let (prefix, contents) = &components[component];
        let facade = facade_name(package, &component_identity(prefix, contents), stem);
        let bytes = budget.read(archive.by_index(i)?)?;
        let Ok(fragment) =
            crate::kotlin_builtins::parse_fragment(&bytes, Flavor::Klib, Some(&facade))
        else {
            continue;
        };
        let (_, contents) = &mut components[component];
        for mut stub in fragment.classes.into_iter().chain(fragment.facade) {
            if let Some(info) = stub.kotlin_info.as_mut() {
                info.module_name = contents.unique_name.clone();
            }
            if seen[component].insert(stub.fqn.clone()) {
                contents.classes.push(stub);
            }
        }
    }
    Ok(components)
}

/// What tells the klib component at directory `prefix` apart from the
/// other components on a classpath: its module name, then, for a component
/// of a composite metadata archive, its source set, and its directory when
/// that isn't the usual `default`. The source sets of one composite
/// archive can share a module name, as the standard library's all name
/// theirs `kotlin-stdlib-common`.
fn component_identity<'a>(prefix: &'a str, contents: &'a KlibContents) -> Vec<&'a str> {
    let mut dirs: Vec<&str> = prefix.split('/').filter(|d| !d.is_empty()).collect();
    if dirs.last() == Some(&"default") {
        dirs.pop();
    }
    contents
        .unique_name
        .as_deref()
        .into_iter()
        .chain(dirs)
        .collect()
}

/// The name of the file facade that holds the package declarations of
/// fragment `stem` of `package` in the klib component that `identity`
/// tells apart ([`component_identity`]): `<package>.__<part>__…__<stem>`,
/// with each character of a part that can't stand in a class name
/// replaced by `_`, so that two components with fragments of the same
/// package and file name keep apart facades.
fn facade_name(package: &str, identity: &[&str], stem: &str) -> String {
    let mut name = String::with_capacity(package.len() + stem.len() + 48);
    if !package.is_empty() {
        name.push_str(package);
        name.push('.');
    }
    name.push_str("__");
    for part in identity {
        name.extend(
            part.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }),
        );
        name.push_str("__");
    }
    name.push_str(stem);
    name
}

fn fragment_path(name: &str) -> Option<(&str, &str)> {
    let (dir, file) = name.strip_prefix("linkdata/")?.split_once('/')?;
    let package = if dir == "root_package" {
        ""
    } else {
        dir.strip_prefix("package_").filter(|p| !p.is_empty())?
    };
    let stem = file.strip_suffix(".knm")?;
    (!stem.is_empty() && !stem.contains('/')).then_some((package, stem))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facades_of_one_package_stay_apart_across_components() {
        assert_eq!(
            facade_name("fixture.lib", &["kmplib_commonMain"], "0_lib"),
            "fixture.lib.__kmplib_commonMain__0_lib"
        );
        assert_eq!(
            facade_name(
                "a",
                &["org.jetbrains.kotlinx:kotlinx-coroutines-core_nativeMain"],
                "0_a"
            ),
            "a.__org_jetbrains_kotlinx_kotlinx_coroutines_core_nativeMain__0_a"
        );
        assert_eq!(facade_name("", &[], "0_root"), "__0_root");
    }

    /// The source sets of one composite archive that share a module name,
    /// as the standard library's do, keep apart facades.
    #[test]
    fn composite_components_with_one_module_name_stay_apart() {
        let contents = KlibContents {
            unique_name: Some("kotlin-stdlib-common".into()),
            classes: Vec::new(),
        };
        let facade = |prefix: &str| {
            facade_name("kotlin", &component_identity(prefix, &contents), "0_kotlin")
        };
        assert_eq!(
            facade("commonMain/default/"),
            "kotlin.__kotlin_stdlib_common__commonMain__0_kotlin"
        );
        assert_eq!(
            facade("webMain/default/"),
            "kotlin.__kotlin_stdlib_common__webMain__0_kotlin"
        );
        assert_eq!(
            facade("webMain/extra/"),
            "kotlin.__kotlin_stdlib_common__webMain__extra__0_kotlin"
        );
        assert_eq!(
            facade("default/"),
            "kotlin.__kotlin_stdlib_common__0_kotlin"
        );
    }

    #[test]
    fn root_and_named_fragments_have_distinct_facades() {
        assert_eq!(
            fragment_path("linkdata/root_package/0_root.knm"),
            Some(("", "0_root"))
        );
        assert_eq!(
            fragment_path("linkdata/package_a.b/0_b.knm"),
            Some(("a.b", "0_b"))
        );
    }

    fn kotlinc_lib(name: &str) -> Option<std::path::PathBuf> {
        let stdlib = crate::detect_kotlin_stdlib()?;
        let path = stdlib.parent()?.join(name);
        path.is_file().then_some(path)
    }

    /// The JS standard library klib a kotlinc distribution ships carries
    /// the same fragments a metadata klib does.
    #[test]
    fn a_stdlib_klib_declares_its_core_types_and_top_level_functions() {
        let Some(path) = kotlinc_lib("kotlin-stdlib-js.klib") else {
            vlie_fixtures::testing::lacks("a kotlinc distribution's kotlin-stdlib-js.klib", true);
            return;
        };
        let file = std::fs::File::open(&path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let contents = read_klib(&mut archive).unwrap();
        assert_eq!(contents.unique_name.as_deref(), Some("kotlin"));
        let fqns: Vec<&str> = contents.classes.iter().map(|c| c.fqn.as_str()).collect();
        for core in [
            "kotlin.collections.ArrayList",
            "kotlin.Pair",
            "kotlin.text.StringBuilder",
        ] {
            assert!(fqns.contains(&core), "{core} missing");
        }
        let list_of = contents
            .classes
            .iter()
            .filter(|c| c.kotlin_info.as_ref().is_some_and(|k| k.is_file_facade))
            .flat_map(|c| c.members.iter())
            .any(|m| m.name == "listOf");
        assert!(list_of, "a package facade declares listOf");
    }

    #[test]
    fn metadata_components_ignore_unrelated_local_headers() {
        use std::io::{Cursor, Write as _};

        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("default/ir/unneeded", "ir"),
            ("default/manifest", "unique_name=lib"),
        ] {
            w.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(data.as_bytes()).unwrap();
        }
        let mut bytes = w.finish().unwrap().into_inner();
        bytes[0] = 0;
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(
            read_klib(&mut archive).unwrap().unique_name.as_deref(),
            Some("lib")
        );
    }

    #[test]
    fn metadata_fragments_require_direct_children() {
        for name in [
            "linkdata/root_package/sub/0_lib.knm",
            "linkdata/package_p/.knm",
            "linkdata/package_/0_lib.knm",
        ] {
            assert!(fragment_path(name).is_none(), "{name}");
        }
    }

    #[test]
    fn an_archive_without_a_manifest_is_rejected() {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            w.start_file(
                "default/linkdata/package_a/0_a.knm",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.finish().unwrap();
        }
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
        assert!(read_klib(&mut archive).is_err());
    }
}
