// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolved Kotlin source and classpath facade queries.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_salsa::{CompilationId, Db, DeclOrigin, FileCompilations, TypeId};

use super::{
    ClassCopy, ClassViewKey, class_copy_in, classpath_type_id, is_friend_archive, type_decl,
    type_decl_in,
};
use vlie_declaration_visibility::compilation_id_distance;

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
/// output of a workspace compilation containing a visible Kotlin source
/// file (its own or one of its refined source sets) with the same package
/// and facade simple name (including multifile facade parts whose
/// `multifile_facade` names the shared facade). Independent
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
    let Some(owners) = class_output_owners(db, compilations).get(&archive_path) else {
        return false;
    };
    let refinement = compilations.refinement(db);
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
            vlie_workspace_type_index::source_files_for_facade(db, package, facade_name)
        })
        .any(|file_id| {
            let file_id = vlie_salsa::declaring_file(db, file_id);
            let Some(src_comp_id) = compilations.compilation_of(db, file_id) else {
                return false;
            };
            owners
                .iter()
                .any(|owner| *owner == src_comp_id || refinement.refines(owner, &src_comp_id))
                && reader_comp.is_none_or(|reader| {
                    compilation_id_distance(db, compilations, reader, file_id).is_some()
                })
        })
}

/// The compilations that write each class output. Kotlin source sets can
/// contribute to an output without owning its compiler invocation.
#[salsa::tracked(returns(ref))]
fn class_output_owners(
    db: &dyn Db,
    compilations: FileCompilations,
) -> FxHashMap<PathBuf, Vec<CompilationId>> {
    let mut owners: FxHashMap<PathBuf, Vec<CompilationId>> = FxHashMap::default();
    for (id, compilation) in compilations.compilations(db) {
        let kotlin_arg = compilation
            .kotlinc
            .as_deref()
            .and_then(|options| kotlinc_output_path(&options.raw_args));
        for path in compilation
            .class_output_dir
            .as_deref()
            .into_iter()
            .chain(compilation.kotlin_output_dirs.iter().map(PathBuf::as_path))
            .chain(kotlin_arg)
        {
            let entries = owners.entry(normalize_path(path)).or_default();
            if entries.last() != Some(id) {
                entries.push(id.clone());
            }
        }
    }
    owners
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;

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

fn kotlinc_output_path(raw_args: &[String]) -> Option<&Path> {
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
    last_d.map(Path::new)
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
    vlie_workspace_type_index::source_facade_parts_for_file(
        db,
        file,
        fqn.package.as_str(),
        name.as_str(),
    )
    .unwrap_or_else(|| vec![facade])
}
