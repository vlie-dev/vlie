// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Binary names in declarations read from another compilation's output.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_visibility::compilation_of_file;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, ModulePlacement, TypeId};

use crate::decl_queries::{TypeIndex, binary_name, bytecode_class_stub};
use crate::{ClassViewKey, ViewDependence, actuals, class_copy_named, workspace_type_index};

/// Keep only the archive choices a hierarchy walk observes, unless reader-dependent
/// source declarations need the compilation view to resolve their supertypes.
pub fn class_view_for_walk<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    dependence: ViewDependence<'db>,
) -> ClassViewKey<'db> {
    if view.compilation(db).is_some() && has_reader_dependent_sources(db) {
        return view;
    }
    view.projected_for_walk(db, dependence)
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
    let classes = vlie_library_index::classpath_class_index(db, classpath);
    let index = workspace_type_index(db);
    let mut files: FxHashSet<FileId> = index
        .types_in_ordinal_order()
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
        let archive = vlie_library_index::jar_class_index(db, jar.jar_id(db));
        files.extend(
            archive
                .iter()
                .flat_map(|(name, _)| member_class_files(db, &index, name)),
        );
    }
    files
}

/// Every workspace file declaring the member class of binary name `name`.
/// Dollar signs can also be part of a source class's simple name, so try
/// each possible top-level prefix and match the actual member names.
fn member_class_files(db: &dyn Db, index: &TypeIndex<'_>, name: &str) -> Vec<FileId> {
    let (package, relative) = crate::decl_provider::split_stub_fqn(name);
    let mut files = Vec::new();
    for (split, _) in relative.match_indices('$') {
        let top = &relative[..split];
        let remainder = &relative[split + 1..];
        for &tid in index.lookup(package, top) {
            let DeclOrigin::Source(file) = tid.origin(db) else {
                continue;
            };
            let Some(source) = db.lookup_file(file) else {
                continue;
            };
            let tree = crate::declaration_resolver::source_declarations(db, source);
            let Some(class) = crate::class_item_for_fqn(tree, tid.fqn_ref(db)) else {
                continue;
            };
            if has_member_binary_name(class, remainder) {
                files.push(file);
            }
        }
    }
    files
}

/// Match a member's binary name against the declaration tree, including
/// names containing literal dollar signs.
fn has_member_binary_name(class: &vlie_item_tree::ClassItem, name: &str) -> bool {
    let mut pending = vec![(class, name)];
    while let Some((class, suffix)) = pending.pop() {
        for member in &class.members {
            let vlie_item_tree::MemberItem::Nested(child) = member else {
                continue;
            };
            let Some(simple) = &child.name else {
                continue;
            };
            if simple.as_str() == suffix {
                return true;
            }
            if let Some(rest) = suffix
                .strip_prefix(simple.as_str())
                .and_then(|s| s.strip_prefix('$'))
            {
                pending.push((child, rest));
            }
        }
    }
    false
}

/// Whether compilations in this workspace can resolve a Kotlin builtin
/// (`kotlin.Int`, `kotlin.String`, `kotlin.collections.List`, …) to
/// different identities: either a workspace source declares a builtin, or
/// two compilations' class views disagree on whether the classpath supplies
/// one (for example, a common source set with no `.kotlin_builtins` beside a
/// platform compilation with `kotlin-stdlib`).
#[salsa::tracked(returns(copy))]
pub fn has_divergent_kotlin_builtins(db: &dyn Db) -> bool {
    let Some(compilations) = db.file_compilations() else {
        return false;
    };
    if compilations.compilations(db).len() < 2 {
        return false;
    }
    let index = workspace_type_index(db);
    for package in [
        "kotlin",
        "kotlin.collections",
        "kotlin.sequences",
        "kotlin.coroutines",
    ] {
        if index
            .types_in_package(package)
            .iter()
            .any(|(_, tid)| crate::is_kotlin_builtin(tid.fqn_ref(db)))
        {
            return true;
        }
    }
    let Some(classpath) = db.classpath() else {
        return false;
    };
    let views = crate::decl_queries::class_views(db, compilations, classpath);
    let mut unique: Vec<&crate::ClassView> = Vec::new();
    let mut seen: FxHashSet<*const crate::ClassView> = FxHashSet::default();
    for view in views.views() {
        let ptr: *const crate::ClassView = std::sync::Arc::as_ptr(view);
        if seen.insert(ptr) {
            unique.push(view);
        }
    }
    if unique.len() < 2 {
        return false;
    }
    let classes = vlie_library_index::classpath_class_index(db, classpath);
    let mut fqn = String::with_capacity(48);
    for (package, name) in crate::decl_provider::kotlin_builtin_entries() {
        fqn.clear();
        fqn.push_str(package);
        fqn.push('.');
        fqn.push_str(name);
        let copies: Vec<_> = classes.copies(&fqn).collect();
        if copies.is_empty() {
            continue;
        }
        let first = unique[0].pick(copies.iter().copied()).is_some();
        if unique[1..]
            .iter()
            .any(|view| view.pick(copies.iter().copied()).is_some() != first)
        {
            return true;
        }
    }
    false
}

/// Whether some compilation can read another class than a source signature
/// names: a platform class of the same binary name, the `actual` of an
/// `expect` class, or a Kotlin builtin whose identity differs across
/// compilations' classpaths.
pub fn has_reader_dependent_sources(db: &dyn Db) -> bool {
    !platform_shadowable_files(db).is_empty()
        || actuals::has_expect_classes(db)
        || has_divergent_kotlin_builtins(db)
}

/// Whether a source hierarchy can vary by reader. Conservatively retain the
/// view for written edges and bounds, including aliases and nested arguments.
/// Resolving these edges here would reenter declaration lookup during pooling.
#[salsa::tracked(returns(copy))]
pub fn source_refs_depend_on_reader<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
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
    if has_divergent_kotlin_builtins(db) && source.language(db).is_kotlin() {
        return true;
    }
    let tree = crate::declaration_resolver::source_declarations(db, source);
    crate::class_item_for_fqn(tree, &tid.fqn(db)).is_some_and(|class| {
        matches!(
            class.kind,
            vlie_item_tree::ClassKind::Enum
                | vlie_item_tree::ClassKind::Record
                | vlie_item_tree::ClassKind::AnnotationDecl
        ) || class.superclass.is_some()
            || !class.interfaces.is_empty()
            || class
                .type_params
                .iter()
                .any(|param| !param.bounds.is_empty())
    })
}

/// The identity of a source or library class as read by this compilation:
/// the `actual` class or actual typealias target it sees for an `expect`
/// class, the platform class it reads
/// in place of another compilation's output, the reader's own Kotlin builtin
/// declaration when another compilation resolved a builtin differently, else
/// the class itself. Only potential collisions acquire a per-compilation memo.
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
    if view.compilation(db).is_some()
        && has_divergent_kotlin_builtins(db)
        && matches!(tid.origin_ref(db), DeclOrigin::Error | DeclOrigin::Bytecode)
        && let Some(builtin) = builtin_in_view(db, view, tid)
    {
        return builtin;
    }
    tid
}

/// The identity `view`'s compilation reads for a Kotlin builtin class (or a
/// member nested in one, such as `Int.Companion` or `Map.Entry`), when `tid`
/// names one.
fn builtin_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let fqn = tid.fqn_ref(db);
    let (top, nested) = fqn.class_path.split_first()?;
    if !crate::decl_provider::is_kotlin_builtin_named(&fqn.package, top) {
        return None;
    }
    let view = view.declared();
    let base = crate::kotlin_builtin_type_id_in_view(db, view, top)?;
    if nested.is_empty() {
        return Some(base);
    }
    nested.iter().try_fold(base, |outer, segment| {
        crate::declared_nested_type_id_in(db, view, outer, segment)
    })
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

/// Resolve a binary class name in the reader's classpath to its declaration identity.
pub fn resolve_binary_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    let binary = if package.is_empty() {
        name.to_owned()
    } else {
        format!("{package}.{name}")
    };
    class_copy_named(db, view, &binary)?;
    Some(class_file_identity(
        db,
        view,
        &SmolStr::new(package),
        &binary,
    ))
}

/// The one identity of the class file of binary name `name` in `view`,
/// following its own member entries. A dollar sign in a top-level name or
/// a member's simple name is preserved, and a missing outer class retains
/// the binary name recorded in its child's member entry.
fn class_file_identity<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &SmolStr,
    name: &str,
) -> TypeId<'db> {
    let (_, relative) = crate::decl_provider::split_stub_fqn(name);
    if !relative.contains('$') {
        return TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments(package, &[relative]),
        );
    }
    let fqn = class_copy_named(db, view, name)
        .and_then(|copy| {
            let stub = bytecode_class_stub(db, copy.jar_index, &copy.class_path)?;
            Some(binary_class_fqn(db, view, &stub, &copy.class_path))
        })
        .unwrap_or_else(|| {
            let (_, relative) = crate::decl_provider::split_stub_fqn(name);
            FqName::new(package.clone(), Box::new([SmolStr::new(relative)]))
        });
    TypeId::new(db, DeclOrigin::Bytecode, fqn)
}

/// The identity of a particular stub in the reader's view. Follow member
/// entries across archives, retaining literal dollars and missing owners'
/// binary names. Only metadata-only entries use encoded name segments.
pub(crate) fn binary_class_fqn(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    stub: &vlie_binary_declarations::ClassStub,
    class_path: &str,
) -> FqName {
    let (package, relative) = crate::decl_provider::split_stub_fqn(&stub.fqn);
    if !relative.contains('$') {
        return FqName::from_segments(package, &[relative]);
    }
    let mut current = stub.fqn.clone();
    let mut owner = stub.enclosing_class.clone();
    let mut member = stub.member_class_name.clone();
    let mut metadata_only =
        class_path.starts_with(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX);
    let mut segments = Vec::new();
    let mut seen = FxHashSet::default();
    while seen.insert(current.clone()) {
        let (Some(outer), Some(simple)) = (owner, member) else {
            if metadata_only {
                let (_, relative) = crate::decl_provider::split_stub_fqn(&current);
                segments.extend(
                    crate::decl_provider::binary_class_segments(relative)
                        .into_iter()
                        .rev()
                        .map(SmolStr::new),
                );
                segments.reverse();
                return FqName::new(SmolStr::new(package), segments.into());
            }
            break;
        };
        if format!("{outer}${simple}") != current || seen.contains(&outer) {
            break;
        }
        segments.push(simple);
        current = outer;
        let Some(copy) = class_copy_named(db, view, &current) else {
            break;
        };
        let Some(stub) = bytecode_class_stub(db, copy.jar_index, &copy.class_path) else {
            break;
        };
        owner = stub.enclosing_class.clone();
        member = stub.member_class_name.clone();
        metadata_only = copy
            .class_path
            .starts_with(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX);
    }
    let (_, relative) = crate::decl_provider::split_stub_fqn(&current);
    segments.push(SmolStr::new(relative));
    segments.reverse();
    FqName::new(SmolStr::new(package), segments.into())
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
    if view.is_kotlin_platform() {
        return db
            .file_compilations()
            .and_then(|files| {
                files
                    .compilations(db)
                    .get(reader)?
                    .kotlinc
                    .as_deref()?
                    .jdk_release
            })
            .map(u16::from);
    }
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
        .unwrap_or(u16::from(vlie_core::JavaVersion::LATEST.0));
    release >= served
        || vlie_library_index::jdk_has_class_at(jar, jars, release, name) != Some(false)
}
