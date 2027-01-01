// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin source and classpath facade queries.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};

use super::indexed_file_types;
use vlie_declaration_visibility::compilation_id_distance;
use super::{
    ClassCopy, ClassViewKey, class_copy_in, classpath_type_id, is_friend_archive, type_decl,
    type_decl_in,
};

/// First public static declaration of `name` on a Kotlin facade or package part.
pub fn classpath_package_member<'db>(
    db: &'db dyn Db,
    package: &str,
    name: &str,
) -> Option<(TypeId<'db>, u32)> {
    classpath_package_members(db, ClassViewKey::POOL, package, name).next()
}

/// All public facade overloads, in classpath order, for receiver-sensitive
/// Kotlin lookup, including those the reader's Kotlin API version hides:
/// import existence is independent of that version, and a use of the name
/// filters by
/// [`DeclProvider::member_kotlin_api_availability`](crate::DeclProvider::member_kotlin_api_availability).
pub fn classpath_package_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    name: &str,
) -> impl Iterator<Item = (TypeId<'db>, u32)> + use<'db> {
    // Avoid interning arbitrary receiver text and creating a facade memo for
    // a name that no archive can declare as a Kotlin package.
    let members: &[(Box<str>, TypeId<'db>, u32)] = if db.classpath().is_some_and(|classpath| {
        vlie_library_index::classpath_class_index(db, classpath).may_have_kotlin_facades(package)
    }) {
        classpath_facade_members(db, vlie_salsa::Name::new(db, SmolStr::new(package)), view)
    } else {
        &[]
    };
    let start = members.partition_point(|(member, ..)| &**member < name);
    let rest = &members[start..];
    let count = rest.partition_point(|(member, ..)| &**member == name);
    rest[..count].iter().map(|(_, tid, index)| (*tid, *index))
}

/// Package membership can backdate independently of a change to an unrelated archive.
#[salsa::tracked(returns(ref))]
fn classpath_kotlin_facades<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
) -> Box<[SmolStr]> {
    let Some(classpath) = db.classpath() else {
        return Box::default();
    };
    let index = vlie_library_index::classpath_class_index(db, classpath);
    index
        .kotlin_facade_candidates(&package.text(db))
        .into_iter()
        .map(SmolStr::new)
        .collect()
}

/// The Kotlin file facades and multi-file parts `package` holds on the
/// classpath that `view` reads, in classpath order. Multi-file facade
/// dispatchers (`@Metadata(k = 4)`) repeat their parts' JVM static methods
/// without Kotlin member metadata, so the parts (`k = 5`) supply the
/// declarations while `const val` backing fields on the dispatcher are
/// resolved via `KotlinClassInfo::multifile_facade`.
pub fn classpath_facades<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
    view: ClassViewKey<'db>,
) -> impl Iterator<Item = TypeId<'db>> + use<'db> {
    classpath_kotlin_facades(db, package)
        .iter()
        .filter_map(move |fqn| {
            let (jvm_package, simple) = fqn.rsplit_once('.').unwrap_or(("", fqn.as_str()));
            let tid = classpath_type_id(db, jvm_package, simple)?;
            let copy = class_copy_in(db, view, tid)?;
            let decl = type_decl_in(db, view, tid);
            if !(decl.is_kotlin_file_facade(db) && !decl.is_kotlin_multifile_facade(db)) {
                return None;
            }
            if is_shadowed_by_own_source_facade(
                db,
                view,
                package.text(db).as_str(),
                tid,
                &decl,
                &copy,
            ) {
                return None;
            }
            Some(tid)
        })
}

/// Whether `tid`'s selected classpath copy comes from the compiled class
/// output of a visible workspace source compilation that declares a Kotlin
/// file with the same package and facade simple name (including multifile
/// facade parts whose `multifile_facade` names the shared facade). Independent
/// library archives are never shadowed even when a workspace source file
/// shares the same facade name.
fn is_shadowed_by_own_source_facade<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    tid: TypeId<'db>,
    decl: &crate::TypeDecl,
    copy: &ClassCopy,
) -> bool {
    let Some(compilations) = db.file_compilations() else {
        return false;
    };
    let Some(archive_path) = db
        .classpath()
        .and_then(|cp| cp.jars(db).get(copy.jar_index as usize))
        .map(|entry| normalize_path(&entry.path))
    else {
        return false;
    };
    let table = compilations.compilations(db);
    let owns_archive = |comp: &vlie_salsa::Compilation| {
        comp.class_output_dir
            .as_deref()
            .is_some_and(|dir| normalize_path(dir) == archive_path)
            || comp
                .kotlinc
                .as_deref()
                .is_some_and(|k| kotlinc_output_matches(&k.raw_args, &archive_path))
    };
    if !table.values().any(owns_archive) {
        return false;
    }
    let fqn = tid.fqn(db);
    let own_name = fqn.class_path.first().map(SmolStr::as_str);
    let multifile_name = decl
        .kotlin_class_info()
        .and_then(|info| info.multifile_facade.as_deref())
        .filter(|name| !name.is_empty())
        .map(|name| name.rsplit(['.', '/']).next().unwrap_or(name))
        .filter(|&name| Some(name) != own_name);
    let reader_comp = view.compilation(db);
    own_name
        .into_iter()
        .chain(multifile_name)
        .flat_map(|facade_name| {
            crate::source_callables::source_files_for_facade(db, package, facade_name)
        })
        .any(|file_id| {
            let Some(src_comp_id) = compilations.compilation_of(db, file_id) else {
                return false;
            };
            let Some(src_comp) = table.get(&src_comp_id) else {
                return false;
            };
            if !owns_archive(src_comp) {
                return false;
            }
            match reader_comp {
                Some(reader) => {
                    *reader == src_comp_id
                        || compilation_id_distance(db, compilations, reader, file_id).is_some()
                }
                None => true,
            }
        })
}

fn normalize_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::{Component, PathBuf};

    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() && !path.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

fn kotlinc_output_matches(raw_args: &[String], archive_path: &std::path::Path) -> bool {
    let mut iter = raw_args.iter().map(String::as_str);
    let mut last_d: Option<&str> = None;
    while let Some(arg) = iter.next() {
        if arg == "-d" {
            if let Some(val) = iter.next() {
                last_d = Some(val);
            }
        } else if let Some(val) = arg.strip_prefix("-d=") {
            last_d = Some(val);
        }
    }
    last_d.is_some_and(|d| normalize_path(std::path::Path::new(d)) == normalize_path(archive_path))
}

/// The public static members of the Kotlin file facades `package` holds on
/// the classpath, stably sorted by Kotlin name to keep overloads in
/// declaration order.
///
/// Built once per package and compilation view, with binary search by name.
/// The candidates are the classes the archives' `.kotlin_module` files name
/// for the package, and the package's classes in archives without one, so
/// a library with a module file costs no read of its other classes. A
/// class the index lists but no type id resolves is skipped, and the
/// facades after it in the package stay.
#[salsa::tracked(returns(ref))]
fn classpath_facade_members<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
    view: ClassViewKey<'db>,
) -> Box<[(Box<str>, TypeId<'db>, u32)]> {
    let mut members = Vec::new();
    for tid in classpath_facades(db, package, view) {
        let decl = type_decl_in(db, view, tid);
        for m in decl.members(db).iter() {
            if (m.visibility == vlie_item_tree::Visibility::Public
                || (m.visibility == vlie_item_tree::Visibility::Internal
                    && is_friend_archive(db, view, tid)))
                && m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
            {
                // Kotlin code names a function as its source does, whatever
                // JVM name `@JvmName` gives it: `sum` and not `sumOfInt`.
                let Some(name) = decl.kotlin_package_member_name(m) else {
                    continue;
                };
                members.push((Box::<str>::from(name), tid, m.member_index));
            }
        }
    }
    // A stable sort keeps the first facade's member first among equal names.
    members.sort_by(|a, b| a.0.cmp(&b.0));
    members.into_boxed_slice()
}

/// The name of the facade class a Kotlin source file's top-level functions
/// and properties compile into, `BoxKt` for `Box.kt` or the name
/// `@file:JvmName` gives, or `None` for a Java file or a Kotlin file without
/// top-level members (SPC-0600, REQ-9913).
pub fn source_facade_name(db: &dyn Db, file: vlie_salsa::SourceFile) -> Option<SmolStr> {
    if !matches!(file.language(db), vlie_salsa::Language::Kotlin) {
        return None;
    }
    indexed_file_types(db, file).kotlin_facade.clone()
}

/// One facade class Java sees, with the Kotlin source files kotlinc compiles
/// into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SourceFacadeClass {
    pub(super) package: SmolStr,
    pub(super) name: SmolStr,
    /// The build module of its files, `None` where it isn't known.
    module: Option<SmolStr>,
    /// Its parts, one file, or every file of a multi-file class, in path
    /// order.
    pub(super) files: Vec<FileId>,
}

/// The facade classes of the workspace's Kotlin files. The files of one
/// module whose facades share a package and a name are one class, as kotlinc
/// merges the files of a `@file:JvmMultifileClass` (and refuses two files
/// that clash without one). Sorted by package, name, module and path, so no
/// lookup depends on the order the workspace lists its files in.
#[salsa::tracked(returns(clone))]
pub(super) fn source_facade_classes(db: &dyn Db) -> Arc<[SourceFacadeClass]> {
    let Some(workspace) = db.workspace() else {
        return Arc::from([]);
    };
    let assignments = db.module_assignments();
    let mut parts: Vec<_> = workspace
        .files(db)
        .iter()
        .filter(|&&file| vlie_salsa::declaring_file(db, file) == file)
        .filter_map(|&file| {
            let source = db.lookup_file(file)?;
            let fqn = source_facade(db, source)?.fqn(db);
            let module = assignments.and_then(|a| a.module_of(db, file));
            Some((
                fqn.package.clone(),
                fqn.class_path.first()?.clone(),
                module,
                db.file_compilations()
                    .and_then(|t| t.compilation_of(db, file))
                    .map(|id| id.name),
                crate::source_callables::source_file_is_multifile(db, source),
                source.path(db).to_string(),
                file,
            ))
        })
        .collect();
    parts.sort();
    let mut classes: Vec<SourceFacadeClass> = Vec::new();
    let mut previous = None;
    for (package, name, module, compilation, multifile, _, file) in parts {
        let merge = multifile && previous.as_ref() == Some(&compilation);
        previous = multifile.then_some(compilation);
        match classes.last_mut() {
            Some(class)
                if merge
                    && class.package == package
                    && class.name == name
                    && class.module == module =>
            {
                class.files.push(file);
            }
            _ => classes.push(SourceFacadeClass {
                package,
                name,
                module,
                files: vec![file],
            }),
        }
    }
    Arc::from(classes)
}

/// The parts of the facade class `facade` belongs to, each the facade of one
/// of its files, in path order: `facade` alone for a single-file class, and
/// every file's facade for a `@file:JvmMultifileClass` (ADR-0453). Java sees
/// one class, so a Java lookup on it searches every part, and each member
/// stays the member of its own file's facade. Any other type is its own
/// only part.
pub fn source_facade_parts<'db>(db: &'db dyn Db, facade: TypeId<'db>) -> Vec<TypeId<'db>> {
    let DeclOrigin::Source(file) = facade.origin(db) else {
        return vec![facade];
    };
    let fqn = facade.fqn(db);
    let [name] = &fqn.class_path[..] else {
        return vec![facade];
    };
    if !type_decl(db, facade).is_kotlin_file_facade(db) {
        return vec![facade];
    }
    let classes = source_facade_classes(db);
    let key = (fqn.package.as_str(), name.as_str());
    let start = classes.partition_point(|c| (c.package.as_str(), c.name.as_str()) < key);
    let Some(class) = classes[start..]
        .iter()
        .take_while(|c| (c.package.as_str(), c.name.as_str()) == key)
        .find(|c| c.files.contains(&file))
    else {
        return vec![facade];
    };
    class
        .files
        .iter()
        .filter_map(|&part| source_facade(db, db.lookup_file(part)?))
        .collect()
}

/// The facade class of a Kotlin source file, as Java names it, or `None`
/// where the file has none (see [`source_facade_name`]).
pub fn source_facade<'db>(db: &'db dyn Db, file: vlie_salsa::SourceFile) -> Option<TypeId<'db>> {
    if !matches!(file.language(db), vlie_salsa::Language::Kotlin) {
        return None;
    }
    let types = indexed_file_types(db, file);
    let name = types.kotlin_facade.as_ref()?;
    let fqn = FqName::new(types.package.clone(), Box::new([name.clone()]));
    Some(TypeId::new(db, DeclOrigin::Source(file.file_id(db)), fqn))
}
