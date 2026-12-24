// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Binary names in declarations read from another compilation's output.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::{CompilationId, Db, DeclOrigin, FileId, FqName, ModulePlacement, TypeId};

use crate::decl_queries::{TypeIndex, binary_name};
use crate::{ClassViewKey, actuals, class_copy_named, workspace_type_index};

/// The compilation `file`'s reads go through: its own, else its module's
/// `main`. A workspace that records no compilations compiles each module's
/// files together, as `main`. A file a recorded workspace leaves out of every
/// compilation, as a source-path file is, reads as its module's `main` when
/// the module has one and else as the pool, because a compilation the table
/// doesn't hold sees nothing of its module.
pub(crate) fn compilation_of_file(db: &dyn Db, file: FileId) -> Option<CompilationId> {
    let compilations = db.file_compilations();
    if let Some(own) = compilations.and_then(|files| files.compilation_of(db, file)) {
        return Some(own);
    }
    let main = CompilationId {
        module: db.module_assignments()?.module_of(db, file)?,
        name: SmolStr::new_static("main"),
    };
    match compilations {
        Some(files) if !files.compilations(db).contains_key(&main) => None,
        _ => Some(main),
    }
}

/// Files declaring a class, top-level or nested, whose binary name a JDK
/// platform or a patch also supplies. Index the pool once, without
/// resolving any source declaration's hierarchy.
#[salsa::tracked(returns(ref))]
fn platform_shadowable_files(db: &dyn Db) -> FxHashSet<FileId> {
    let Some(classpath) = db.classpath() else {
        return FxHashSet::default();
    };
    let patches: FxHashSet<_> = db
        .file_compilations()
        .into_iter()
        .flat_map(|files| files.compilations(db).values())
        .flat_map(|comp| comp.patches.iter().map(|patch| &patch.path))
        .collect();
    let jars = classpath.jars(db);
    if patches.is_empty() && !jars.iter().any(|jar| jar.jdk_platform) {
        return FxHashSet::default();
    }
    let classes = vlie_stubs::classpath_class_index(db, classpath);
    let index = workspace_type_index(db);
    let mut files: FxHashSet<FileId> = index
        .by_ordinal
        .iter()
        .filter_map(|tid| {
            let DeclOrigin::Source(file) = tid.origin(db) else {
                return None;
            };
            classes
                .copies(&binary_name(&tid.fqn(db)))
                .any(|copy| {
                    jars.get(copy.jar_index as usize)
                        .is_some_and(|jar| jar.jdk_platform || patches.contains(&jar.path))
                })
                .then_some(file)
        })
        .collect();
    // A JDK holds the classes enclosing each member class it holds, so only
    // a patch can supply a member class whose top-level class no archive
    // supplies.
    for jar in jars.iter().filter(|jar| patches.contains(&jar.path)) {
        let archive = vlie_stubs::jar_class_index(db, jar.jar_id(db));
        files.extend(
            archive
                .iter()
                .filter_map(|(name, _)| member_class_file(db, &index, name)),
        );
    }
    files
}

/// The workspace file declaring the member class of binary name `name`,
/// `p.Outer$Inner`, or `None` when no source class has it as a member.
fn member_class_file(db: &dyn Db, index: &TypeIndex<'_>, name: &str) -> Option<FileId> {
    let (package, relative) = crate::decl_provider::split_stub_fqn(name);
    let (top, _) = relative.split_once('$')?;
    let fqn = FqName::new(
        SmolStr::new(package),
        relative.split('$').map(SmolStr::new).collect(),
    );
    index.lookup(package, top).iter().find_map(|tid| {
        let DeclOrigin::Source(file) = tid.origin(db) else {
            return None;
        };
        let tree = crate::extensions::source_declarations(db, db.lookup_file(file)?);
        crate::class_item_for_fqn(tree, &fqn).map(|_| file)
    })
}

/// Whether some compilation can read another class than a source signature
/// names: a platform class of the same binary name, or the `actual` of an
/// `expect` class.
pub fn has_reader_dependent_sources(db: &dyn Db) -> bool {
    !platform_shadowable_files(db).is_empty() || actuals::has_expect_classes(db)
}

/// Whether a source hierarchy can vary by reader. Conservatively retain the
/// view for written edges and bounds, including aliases and nested arguments.
/// Resolving these edges here would reenter declaration lookup during pooling.
#[salsa::tracked(returns(copy))]
pub(crate) fn source_refs_depend_on_reader<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if !has_reader_dependent_sources(db) {
        return false;
    }
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return matches!(tid.origin(db), DeclOrigin::MethodTypeParams { .. });
    };
    if platform_shadowable_files(db).contains(&file) {
        return true;
    }
    let Some(source) = db.lookup_file(file) else {
        return false;
    };
    let tree = crate::extensions::source_declarations(db, source);
    crate::class_item_for_fqn(tree, &tid.fqn(db)).is_some_and(|class| {
        matches!(
            class.kind,
            crate::ClassKind::Enum | crate::ClassKind::Record | crate::ClassKind::AnnotationDecl
        ) || class.superclass.is_some()
            || !class.interfaces.is_empty()
            || class
                .type_params
                .iter()
                .any(|param| !param.bounds.is_empty())
    })
}

/// The identity of a source or library class as read by this compilation:
/// the `actual` it sees for an `expect` class, the platform class it reads
/// in place of another compilation's output, else the class itself. Only
/// potential collisions acquire a per-compilation memo.
pub fn canonical_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> TypeId<'db> {
    let tid = actuals::actual_in_view(db, view, tid).unwrap_or(tid);
    if let DeclOrigin::Source(file) = tid.origin(db)
        && view.compilation(db).is_some()
        && platform_shadowable_files(db).contains(&file)
    {
        return platform_class(db, view.declared(), tid).unwrap_or(tid);
    }
    tid
}

#[salsa::tracked]
fn platform_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return None;
    };
    let reader = view.compilation(db)?;
    let owner = compilation_of_file(db, file)?;
    if reader == &owner
        || matches!(
            db.module_placements()
                .and_then(|placements| placements.by_file(db).get(&file)),
            Some(ModulePlacement::Patch { .. })
        )
    {
        return None;
    }
    // A module compiling Object is itself a platform source tree.
    if workspace_type_index(db)
        .lookup("java.lang", "Object")
        .iter()
        .any(|object| {
            matches!(object.origin(db), DeclOrigin::Source(f)
            if compilation_of_file(db, f).is_some_and(|id| id.module == owner.module))
        })
    {
        return None;
    }
    let fqn = tid.fqn(db);
    let name = binary_name(&fqn);
    let copy = class_copy_named(db, view, &name)?;
    let jars = db.classpath()?.jars(db);
    let jar = jars.get(copy.jar_index as usize)?;
    let patch = db
        .file_compilations()
        .and_then(|files| files.compilations(db).get(reader))
        .is_some_and(|comp| comp.patches.iter().any(|patch| patch.path == jar.path));
    if !patch && (!jar.jdk_platform || !available_at_release(db, view, jar, jars, &name)) {
        return None;
    }
    Some(class_file_identity(db, view, &fqn.package, &name))
}

/// The one identity of the class file of binary name `name` in `view`, as a
/// descriptor naming it resolves: the outermost of its `$`-separated
/// prefixes that `view` reads as a class, then each member class below it,
/// as [`crate::declared_nested_type_id_in`] names them. A source class keeps
/// no say in it, so a source `Box$Lid` and a source `Box.Lid` read the same
/// platform class.
fn class_file_identity<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &SmolStr,
    name: &str,
) -> TypeId<'db> {
    let (_, relative) = crate::decl_provider::split_stub_fqn(name);
    let segments: Vec<&str> = relative.split('$').collect();
    let qualified = |simple: &str| {
        if package.is_empty() {
            simple.to_owned()
        } else {
            format!("{package}.{simple}")
        }
    };
    let top = (1..segments.len())
        .find(|&end| class_copy_named(db, view, &qualified(&segments[..end].join("$"))).is_some())
        .unwrap_or(segments.len());
    let class_path = std::iter::once(SmolStr::new(segments[..top].join("$")))
        .chain(segments[top..].iter().map(SmolStr::new))
        .collect();
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::new(package.clone(), class_path),
    )
}

// A synced compilation selects its own ct.sym archive in ClassView. An
// ad-hoc workspace can instead carry a release on the files over a JDK image.
#[salsa::tracked(returns(copy))]
fn release_in<'db>(
    db: &'db dyn Db,
    versions: vlie_salsa::LanguageVersions,
    view: ClassViewKey<'db>,
) -> Option<u16> {
    let reader = view.compilation(db)?;
    let target = versions
        .overrides(db)
        .iter()
        .find(|(file, _)| compilation_of_file(db, **file).as_ref() == Some(reader))
        .map_or_else(|| versions.default(db), |(_, target)| *target);
    target.java_release.then_some(u16::from(target.java.0))
}

fn available_at_release(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    jar: &vlie_salsa::JarEntry,
    jars: &[vlie_salsa::JarEntry],
    name: &str,
) -> bool {
    let Some(release) = db
        .language_versions()
        .and_then(|versions| release_in(db, versions, view))
    else {
        return true;
    };
    let served = jar
        .release
        .unwrap_or(u16::from(vlie_common::JavaVersion::LATEST.0));
    release >= served || vlie_stubs::jdk_has_class_at(jar, jars, release, name) != Some(false)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use vlie_salsa::{ClasspathInput, Compilation, FileCompilations, JarEntry, TestDb};

    use super::*;

    const COMPILATIONS: [&str; 3] = ["main", "test", "other"];

    fn id(name: &str) -> CompilationId {
        CompilationId {
            module: "boxes".into(),
            name: name.into(),
        }
    }

    fn fixture_jar() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar")
    }

    /// An archive holding the fixture jar's `com.example.Box$Lid` alone,
    /// without the `Box` that encloses it.
    fn lid_only_jar(dir: &Path) -> PathBuf {
        let mut fixtures =
            zip::ZipArchive::new(std::fs::File::open(fixture_jar()).unwrap()).unwrap();
        let mut bytes = Vec::new();
        fixtures
            .by_name("com/example/Box$Lid.class")
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        let path = dir.join("lid.jar");
        let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        jar.start_file("com/example/Box$Lid.class", options)
            .unwrap();
        jar.write_all(&bytes).unwrap();
        jar.finish().unwrap();
        path
    }

    /// `sources`, all compiled by `main`, over a pool holding `jar` alone,
    /// which `test` patches when `patched` holds.
    fn boxes(sources: &[&str], jar: &Path, patched: bool) -> TestDb {
        let mut fixture = TestDb::new();
        let files: Vec<FileId> = sources
            .iter()
            .map(|text| fixture.add_java(text).1)
            .collect();
        fixture.seal_workspace();
        let pool = ClasspathInput::new(
            fixture.db(),
            Arc::from([JarEntry::new(jar.into(), [0; 16])]),
        );
        fixture.db_mut().set_classpath(pool);
        set_patched(&mut fixture, &files, jar, patched);
        fixture
    }

    fn set_patched(fixture: &mut TestDb, files: &[FileId], jar: &Path, patched: bool) {
        let compilation = |patches| Compilation {
            archives: None,
            depends_on: Vec::new(),
            platform: None,
            patches,
            ..Compilation::default()
        };
        let patches = if patched {
            Arc::from([vlie_salsa::PatchArchive {
                module: "java.base".into(),
                path: jar.to_path_buf(),
            }])
        } else {
            Arc::default()
        };
        let compilations = FileCompilations::new(
            fixture.db(),
            files.iter().map(|&file| (file, id("main"))).collect(),
            BTreeMap::from([
                (id("main"), compilation(Arc::default())),
                (id("test"), compilation(patches)),
                (id("other"), compilation(Arc::default())),
            ]),
        );
        fixture.db_mut().set_file_compilations(compilations);
    }

    fn name(db: &dyn Db, tid: TypeId<'_>) -> String {
        format!("{:?} {:?}", tid.origin(db), tid.fqn(db))
    }

    /// The workspace classes `com.example` declares, top-level and member.
    fn source_classes(db: &dyn Db) -> Vec<TypeId<'_>> {
        let mut classes: Vec<TypeId<'_>> = workspace_type_index(db).by_ordinal.clone();
        let mut next = 0;
        while let Some(&outer) = classes.get(next) {
            classes.extend(
                ["Lid", "Extra"]
                    .into_iter()
                    .filter_map(|member| crate::declared_nested_type_id(db, outer, member)),
            );
            next += 1;
        }
        classes
    }

    /// What each compilation reads for every source class: its identity,
    /// the superclass it declares, and `Box.Lid` looked up through the
    /// `Box` the compilation reads.
    fn readings(db: &dyn Db) -> Vec<String> {
        let mut out = vec![format!("shadowed {}", has_reader_dependent_sources(db))];
        for compilation in COMPILATIONS {
            let view = ClassViewKey::of_compilation(db, id(compilation));
            for tid in source_classes(db) {
                let superclass = crate::type_decl_in(db, view, tid).superclass(db);
                out.push(format!(
                    "{compilation}: {} reads {} extends {:?}",
                    name(db, tid),
                    name(db, canonical_in_view(db, view, tid)),
                    superclass.map(|s| name(db, s)),
                ));
            }
            let member = crate::resolve_type_id_in_view(db, view, "com.example", "Box")
                .and_then(|outer| crate::declared_nested_type_id_in(db, view, outer, "Lid"))
                .map(|lid| name(db, canonical_in_view(db, view, lid)));
            out.push(format!("{compilation}: Box.Lid is {member:?}"));
        }
        out
    }

    /// Patch `test` and take it away again, comparing each state's readings
    /// with a fresh database's (REQ-8538); `check` states what the patched
    /// and unpatched states read.
    fn toggle_patch(sources: &[&str], jar: &Path, check: impl Fn(&dyn Db, bool)) {
        let mut warmed = boxes(sources, jar, false);
        let files: Vec<FileId> = (0..sources.len() as u32).map(FileId::new).collect();
        for patched in [false, true, false] {
            set_patched(&mut warmed, &files, jar, patched);
            let fresh = boxes(sources, jar, patched);
            assert_eq!(
                readings(warmed.db()),
                readings(fresh.db()),
                "patched {patched}"
            );
            check(warmed.db(), patched);
        }
    }

    #[test]
    fn only_a_readers_own_patch_supplies_a_nested_platform_class() {
        let sources = [
            "package com.example; public class Box { public class Lid {} public class Extra {} }",
            "package com.example;
             class Holder extends Box.Lid { Holder(Box box) { box.super(); } }",
        ];
        toggle_patch(&sources, &fixture_jar(), |db, patched| {
            assert_eq!(has_reader_dependent_sources(db), patched);
            let outer = workspace_type_index(db).lookup("com.example", "Box")[0];
            let holder = workspace_type_index(db).lookup("com.example", "Holder")[0];
            let lid = crate::declared_nested_type_id(db, outer, "Lid").unwrap();
            let extra = crate::declared_nested_type_id(db, outer, "Extra").unwrap();
            for compilation in COMPILATIONS {
                let view = ClassViewKey::of_compilation(db, id(compilation));
                let actual = canonical_in_view(db, view, lid);
                let superclass = crate::type_decl_in(db, view, holder).superclass(db);
                assert_eq!(superclass, Some(actual), "{compilation}");
                if patched && compilation == "test" {
                    let platform = canonical_in_view(db, view, outer);
                    assert_eq!(actual.origin(db), DeclOrigin::Bytecode);
                    assert_eq!(
                        crate::declared_nested_type_id_in(db, view, platform, "Lid"),
                        Some(actual)
                    );
                } else {
                    assert_eq!(actual, lid, "{compilation}");
                }
                assert_eq!(canonical_in_view(db, view, extra), extra);
            }
        });
    }

    /// A patch holding `Box$Lid` without `Box` supplies the member class of
    /// the source `Box`, which itself stays source, under the one identity
    /// the class path names `Box$Lid` by.
    #[test]
    fn a_patch_supplies_a_member_class_without_its_top_level_class() {
        let dir = tempfile::tempdir().unwrap();
        let jar = lid_only_jar(dir.path());
        let sources = [
            "package com.example; public class Box { public static class Lid {} }",
            "package com.example; class Holder extends Box.Lid {}",
        ];
        toggle_patch(&sources, &jar, |db, patched| {
            assert_eq!(has_reader_dependent_sources(db), patched);
            let outer = workspace_type_index(db).lookup("com.example", "Box")[0];
            let lid = crate::declared_nested_type_id(db, outer, "Lid").unwrap();
            let view = ClassViewKey::of_compilation(db, id("test"));
            assert_eq!(canonical_in_view(db, view, outer), outer);
            let read = canonical_in_view(db, view, lid);
            if patched {
                assert_eq!(
                    Some(read),
                    crate::classpath_type_id(db, "com.example", "Box$Lid")
                );
            } else {
                assert_eq!(read, lid);
            }
        });
    }

    /// A source top-level class named `Box$Lid` and the patch's member
    /// class `Box.Lid` share a binary name, so the reader reads one class
    /// for both spellings.
    #[test]
    fn a_dollar_named_source_class_reads_the_patchs_member_class() {
        let sources = [
            "package com.example; public class Box$Lid {}",
            "package com.example; class Holder extends Box$Lid {}",
        ];
        toggle_patch(&sources, &fixture_jar(), |db, patched| {
            let source = workspace_type_index(db).lookup("com.example", "Box$Lid")[0];
            let view = ClassViewKey::of_compilation(db, id("test"));
            let member = crate::resolve_type_id_in_view(db, view, "com.example", "Box")
                .and_then(|outer| crate::declared_nested_type_id_in(db, view, outer, "Lid"));
            let read = canonical_in_view(db, view, source);
            if patched {
                assert_eq!(Some(read), member);
            } else {
                assert_eq!(read, source);
            }
        });
    }

    /// A source-path file, of its module and of no compilation, looks names
    /// up as the `main` view it reads through, so neither sees a class only
    /// `test` compiles (SPC-0600).
    #[test]
    fn a_file_outside_every_compilation_sees_as_its_modules_main() {
        let mut fixture = TestDb::new();
        let (_, shared) = fixture.add_java("package p; public class Shared {}");
        let (_, only) = fixture.add_java("package p; public class TestOnly {}");
        let (_, path) = fixture.add_java("package p; class OnPath {}");
        fixture.seal_workspace();
        let module = |name: &str| CompilationId {
            module: "m".into(),
            name: name.into(),
        };
        let assignments = vlie_salsa::ModuleAssignments::new(
            fixture.db(),
            [shared, only, path].map(|file| (file, "m".into())).into(),
            BTreeMap::new(),
        );
        fixture.db_mut().set_module_assignments(assignments);
        let compilation = |depends_on| Compilation {
            archives: None,
            depends_on,
            platform: None,
            patches: Arc::default(),
            ..Compilation::default()
        };
        let compilations = FileCompilations::new(
            fixture.db(),
            BTreeMap::from([(shared, module("main")), (only, module("test"))]),
            BTreeMap::from([
                (module("main"), compilation(Vec::new())),
                (module("test"), compilation(vec![module("main")])),
            ]),
        );
        fixture.db_mut().set_file_compilations(compilations);
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, path);
        assert_eq!(view.compilation(db), Some(&module("main")));
        let index = crate::ScopedTypeIndex::new(db, path);
        for (class, visible) in [("Shared", true), ("TestOnly", false), ("OnPath", true)] {
            let from = crate::resolve_type_id_from(db, path, "p", class);
            assert_eq!(from.is_some(), visible, "{class}");
            assert_eq!(
                crate::resolve_type_id_in_view(db, view, "p", class),
                from,
                "{class}"
            );
            let listed = index.types_in_package("p").iter().any(|(n, _)| n == class);
            assert_eq!(listed, visible, "{class}");
        }
        for (declaring, visible) in [(shared, true), (only, false), (path, true)] {
            assert_eq!(crate::compilation_sees(db, path, declaring), visible);
        }
    }
}
