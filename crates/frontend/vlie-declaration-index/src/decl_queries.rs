// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked queries for the declaration layer.
//!
//! Implements `type_decl` and reader-scoped lookup over the workspace type index,
//! consumed by `vlie-name-resolution`'s `FileImportMap`.
mod facades;
mod method_owners;
mod nested_types;
mod source_index;
mod visibility;

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, JarId, TypeId};

use crate::decl_provider::TypeDecl;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::Item;

pub use self::facades::classpath_facades;
pub use self::facades::{classpath_package_member, classpath_package_members, source_facade_parts};
pub use self::method_owners::{
    inner_method_type_param_owner, method_type_param_owner, method_type_param_owner_in_view,
    source_method_type_param_owner,
};
pub(crate) use self::nested_types::source_binary_member;
pub use self::nested_types::{
    NestedLookup, class_item_for_fqn, companion_type_id, companion_type_id_in,
    declared_nested_type_id, declared_nested_type_id_in, declared_nested_type_names_in,
    enclosing_class_type_id, enclosing_class_type_id_in, enclosing_instance_class,
    enclosing_instance_class_in, locate_class_path,
};
pub use self::source_index::{
    ScopedTypeIndex, classpath_type_id, classpath_type_id_from, is_importable_from,
    is_importable_from_in, package_declares_types, package_exists, resolve_type_id,
    resolve_type_id_from, resolve_type_id_in_view,
};
pub use self::visibility::visible_types;
pub(crate) use vlie_declaration_visibility::class_views;
pub(crate) use vlie_declaration_visibility::compilation_distance;
pub use vlie_declaration_visibility::compilation_sees;
pub use vlie_declaration_visibility::{
    ArchiveSet, ClassView, ClassViewKey, CompilationView, SourceView, ViewDependence, archives_in,
    class_copy_named, class_view,
};
pub(crate) use vlie_item_tree::file_types::indexed_file_types;
pub use vlie_workspace_type_index::{
    TypeIndex, source_facade, source_facade_name, workspace_type_index,
};

/// Why javac can't read the class file of `tid` in the compilation of the
/// file `from`, so a use reports `cant.access`, at the file's source level
/// and with its compiling JDK's javac (see
/// [`vlie_binary_declarations::ClassStub::rejected_at`]). `None` for a class it reads.
/// The class file is the copy `from`'s compilation reads (ADR-0571).
pub fn class_file_unreadable(db: &dyn Db, tid: TypeId<'_>, from: FileId) -> Option<SmolStr> {
    type_decl_from(db, from, tid).rejected_at(db, &vlie_salsa::resolve_target_versions(db, from))
}

/// Whether javac takes the class file type `tid`, used from the file `from`,
/// as internal proprietary API (`sun.proprietary`), as
/// `ClassFinder.getSupplementaryFlags` decides. A compilation without the
/// module system, at a source level below 9 with no `--release`, reads the
/// runtime image, and a class of it is proprietary when the compiler's
/// `ct.properties` marks its package so, as `sun.security.jca`; otherwise a
/// JDK class is when its package is one the `jdk.unsupported` module
/// exports, as `sun.misc`. The archive is the one holding the copy `from`'s
/// compilation reads (ADR-0571). A compilation with a `--system`, which
/// reads another JDK's runtime image, a build toolchain's included, marks no
/// class so, because javac's `JRTIndex` covers only its own image
/// (`ClassFinder.getSupplementaryFlags` asks `isInJRT`).
pub fn is_internal_proprietary(db: &dyn Db, tid: TypeId<'_>, from: FileId) -> bool {
    if vlie_salsa::javac_options_of(db, from).system.is_some() {
        return false;
    }
    let Some(copy) = class_copy_from(db, from, tid) else {
        return false;
    };
    let Some(archive) = db
        .classpath()
        .and_then(|classpath| classpath.jars(db).get(copy.jar_index as usize))
        .filter(|archive| archive.jdk_platform)
    else {
        return false;
    };
    let package = tid.fqn(db).package;
    let from_image = archive.path.file_name().is_some_and(|n| n == "modules");
    let without_modules =
        vlie_salsa::resolve_target_versions(db, from).java < vlie_core::JavaVersion(9);
    if from_image && without_modules {
        return vlie_library_index::jdk_proprietary_packages(db).contains(package.as_str());
    }
    vlie_library_index::jdk_module_descriptors_for_file(db, from)
        .iter()
        .find(|d| d.name == "jdk.unsupported")
        .is_some_and(|d| {
            d.exports
                .iter()
                .any(|e| e.targets.is_empty() && e.package.as_str() == package.as_str())
        })
}

/// One copy of a library class: the classpath position of the archive that
/// holds it and the class file's path there (ADR-0571).
pub use vlie_declaration_visibility::ClassCopy;

/// The item tree holding `file`'s declarations in the view `key` reads
/// (ADR-0417, ADR-0679): the file's own tree in the declared view, and a
/// Kotlin file's JVM projection in the JVM view. Every reader of a source
/// origin's declarations reads them through it.
pub fn declarations_in<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    file: vlie_salsa::SourceFile,
) -> &'db Arc<vlie_item_tree::ItemTree> {
    match key.source_view() {
        SourceView::Jvm if is_kotlin_source(db, file) => {
            crate::declaration_resolver::jvm_projection_tree(db, file)
        }
        _ => crate::declaration_resolver::source_declarations(db, file),
    }
}

/// Where the declaration at `member_index` of the class at `loc` sits in
/// `file`'s own item tree, when `key` read it there: a projected member's
/// Kotlin declaration in the JVM view, as a function body is lowered from
/// it, and the same place in any other (ADR-0679). A top-level Kotlin
/// function is `(its item, 0)`, as [`source_method_type_param_owner`] names
/// one.
pub fn declared_member_loc(
    db: &dyn Db,
    key: ClassViewKey<'_>,
    file: vlie_salsa::SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> (ItemLoc, u32) {
    if key.source_view() != SourceView::Jvm || !is_kotlin_source(db, file) {
        return (loc.clone(), member_index);
    }
    let kotlin =
        crate::declaration_resolver::jvm_projection_kotlin_decl(db, file, loc, member_index);
    (kotlin.loc, kotlin.member_index.unwrap_or(0))
}

/// The declaration a member one view reads stands for, in the declared
/// view (ADR-0679).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DeclaredMember<'db> {
    /// The member at `index` of `owner`, as `owner`'s language declares it.
    /// A Kotlin file facade's member index is its top-level item's.
    Member {
        /// The class declaring it, or the file facade of a top-level
        /// function or property.
        owner: TypeId<'db>,
        /// Its index among the declared view's members of `owner`.
        index: u32,
    },
    /// The class a field kotlinc adds holds: an object's `INSTANCE` field
    /// stands for the object, and a companion's field on its outer class
    /// for the companion.
    Type(TypeId<'db>),
}

/// The declaration in the declared view that the member at `member_index`
/// of `owner`, as `key` reads it, comes from (ADR-0679). It is the member
/// itself unless `key` reads a Kotlin class through its JVM projection:
/// there a getter stands for its property, a setter, a static copy or an
/// overload for the Kotlin member kotlinc made it from, a facade member for
/// its top-level item, and an `INSTANCE` or companion field for its class.
///
/// A member index belongs to the view that produced it, so every reader
/// that compares or shows members across views, as the editor features do
/// with what a Java file resolved, maps them through this one function.
pub fn declared_member<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> DeclaredMember<'db> {
    let same = DeclaredMember::Member {
        owner,
        index: member_index,
    };
    if key.source_view() != SourceView::Jvm {
        return same;
    }
    let Some(file) = kotlin_source_file(db, owner) else {
        return same;
    };
    let projected_tree = crate::declaration_resolver::jvm_projection_tree(db, file);
    let Some(loc) = locate_class_path(projected_tree, &owner.fqn(db).class_path) else {
        return same;
    };
    let kotlin =
        crate::declaration_resolver::jvm_projection_kotlin_decl(db, file, &loc, member_index);
    let tree = crate::declaration_resolver::source_declarations(db, file);
    let file_id = file.file_id(db);
    let class_at = |at: &ItemLoc| {
        if *at == loc {
            owner
        } else {
            TypeId::new(
                db,
                DeclOrigin::Source(file_id),
                crate::compute_fqn(file_id, tree, at),
            )
        }
    };
    let Some(index) = kotlin.member_index else {
        // A facade's member comes from a top-level function or property,
        // which the declared view counts as the facade's member at its
        // item's index; an `INSTANCE` field from its object.
        return match tree.items.get(kotlin.loc.top_level as usize) {
            Some(Item::Function(_) | Item::Property(_)) if kotlin.loc.nesting.is_empty() => {
                DeclaredMember::Member {
                    owner,
                    index: kotlin.loc.top_level,
                }
            }
            _ => DeclaredMember::Type(class_at(&kotlin.loc)),
        };
    };
    let member =
        crate::navigate_class_item(tree, &kotlin.loc).and_then(|c| c.members.get(index as usize));
    match member {
        // The field a companion object puts on its outer class.
        Some(vlie_item_tree::MemberItem::Nested(_)) => {
            DeclaredMember::Type(class_at(&kotlin.loc.clone().nested(index)))
        }
        _ => DeclaredMember::Member {
            owner: class_at(&kotlin.loc),
            index,
        },
    }
}

fn is_kotlin_source(db: &dyn Db, file: vlie_salsa::SourceFile) -> bool {
    matches!(
        file.language(db),
        vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
    )
}

/// The Kotlin source file declaring `tid`, when one does.
fn kotlin_source_file(db: &dyn Db, tid: TypeId<'_>) -> Option<vlie_salsa::SourceFile> {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return None;
    };
    db.lookup_file(file).filter(|sf| is_kotlin_source(db, *sf))
}

/// The declaration of `tid`, a class Kotlin source declares, as Java reads
/// it: a class of its file's JVM projection (ADR-0417).
#[salsa::tracked(returns(clone))]
fn jvm_type_decl<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<TypeDecl> {
    let Some(source_file) = kotlin_source_file(db, tid) else {
        return type_decl(db, tid);
    };
    let tree = crate::declaration_resolver::jvm_projection_tree(db, source_file);
    match locate_class_path(tree, &tid.fqn(db).class_path) {
        Some(loc) => Arc::new(TypeDecl::projected(
            vlie_item_tree::queries::file_header(db, source_file),
            tree,
            loc,
        )),
        None => Arc::new(TypeDecl::error(0)),
    }
}

/// Whether a read of `tid`'s own declaration can differ between class
/// views: it is a library class two or more archives hold, or a bytecode
/// class whose supertypes/bounds/permitted subclasses name a type that also
/// has a workspace source declaration (so modules that see that source
/// resolve it to `DeclOrigin::Source` while unrelated modules resolve it to
/// `DeclOrigin::Bytecode`), or a source declaration whose hierarchy or
/// bounds can name a platform class ([`crate::canonical_in_view`]). A memoized
/// read of it takes [`ClassViewKey::POOL`] and is shared by every
/// compilation.
pub fn copies_differ(db: &dyn Db, tid: TypeId<'_>) -> bool {
    class_copies(db, tid).len() > 1
        || bytecode_refs_shadowed_by_workspace(db, tid)
        || (crate::has_reader_dependent_sources(db) && crate::source_refs_depend_on_reader(db, tid))
}

/// Whether `tid` is a bytecode class in a multi-compilation workspace whose
/// supertypes, bounds, or permitted subclasses reference a type name that also
/// exists in `workspace_type_index(db)`.
#[salsa::tracked(returns(copy))]
fn bytecode_refs_shadowed_by_workspace<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if tid.origin(db) != DeclOrigin::Bytecode || db.file_compilations().is_none() {
        return false;
    }
    let index = workspace_type_index(db);
    type_decl(db, tid).references_workspace_type(&index)
        || class_copies(db, tid)
            .iter()
            .skip(1)
            .any(|copy| class_copy_decl_of(db, tid, copy).references_workspace_type(&index))
}

/// Whether class-file selection or workspace visibility can change this
/// declaration's hierarchy. Member-only differences do not affect a walk.
#[salsa::tracked(returns(copy))]
pub fn hierarchy_copies_differ<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if bytecode_refs_shadowed_by_workspace(db, tid) {
        return true;
    }
    let copies = class_copies(db, tid);
    if copies.len() < 2 {
        return false;
    }
    let first = type_decl(db, tid);
    copies
        .iter()
        .skip(1)
        .any(|copy| !first.same_supertype_walk(db, &class_copy_decl_of(db, tid, copy)))
}

/// The part of a view needed for this declaration, before visiting ancestors.
pub fn own_view_dependence<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> ViewDependence<'db> {
    if !hierarchy_copies_differ(db, tid) {
        return ViewDependence::None;
    }
    if bytecode_refs_shadowed_by_workspace(db, tid) {
        return ViewDependence::Compilation;
    }
    let copies = class_copies(db, tid);
    let mut archives: Vec<u32> = copies.iter().map(|copy| copy.jar_index).collect();
    archives.sort_unstable();
    archives.dedup();
    ViewDependence::Copies(ArchiveSet::new(db, archives.into_boxed_slice()))
}

/// The supertypes the copies of the library class `tid` after the pool's
/// first name, which a view reading one of them walks on to; empty for a
/// class one archive holds.
pub fn later_copy_supertypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    let copies = class_copies(db, tid);
    let mut supertypes: Vec<TypeId<'db>> = Vec::new();
    let mut seen = FxHashSet::default();
    for copy in copies.iter().skip(1) {
        let decl = class_copy_decl_of(db, tid, copy);
        for sup in decl.binary_supertypes(db).iter().flat_map(|s| s.iter()) {
            if seen.insert(sup) {
                supertypes.push(sup);
            }
        }
    }
    supertypes
}

/// The binary name of the library class `tid`, `p.Outer$Inner`.
pub(super) fn binary_name(fqn: &FqName) -> String {
    let path = fqn.class_path.join("$");
    if fqn.package.is_empty() {
        path
    } else {
        format!("{}.{path}", fqn.package)
    }
}

/// Every copy of the library class `tid` the pool holds, in the pool's
/// order; empty for any other type or a class no archive holds.
#[salsa::tracked(returns(clone))]
pub fn class_copies<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<[ClassCopy]> {
    let (DeclOrigin::Bytecode, Some(classpath)) = (tid.origin(db), db.classpath()) else {
        return Arc::from([]);
    };
    let index = vlie_library_index::classpath_class_index(db, classpath);
    index.copies(&binary_name(&tid.fqn(db))).cloned().collect()
}

/// Whether the selected copy of this library class is a Kotlin friend output.
pub fn is_friend_archive<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, tid: TypeId<'db>) -> bool {
    let Some(options) = view
        .compilation(db)
        .and_then(|id| db.file_compilations()?.compilations(db).get(id))
        .and_then(|compilation| compilation.kotlinc.as_ref())
        .filter(|options| !options.friend_paths.is_empty())
    else {
        return false;
    };
    class_copy_in(db, view, tid)
        .and_then(|copy| db.classpath()?.jars(db).get(copy.jar_index as usize))
        .is_some_and(|entry| options.friend_paths.contains(&entry.path))
}

/// The copy of the library class `tid` that `from`'s compilation reads
/// (ADR-0571): the pool's first for a file of no compilation, and `None`
/// when the compilation hides every copy or `tid` is no library class.
pub fn class_copy_from(db: &dyn Db, from: FileId, tid: TypeId<'_>) -> Option<ClassCopy> {
    class_copy_in(db, ClassViewKey::of_file(db, from), tid)
}

/// The copy of the library class `tid` the view `key` reads, as
/// [`class_copy_from`] gives a file's.
pub fn class_copy_in(db: &dyn Db, key: ClassViewKey<'_>, tid: TypeId<'_>) -> Option<ClassCopy> {
    let copies = class_copies(db, tid);
    let first = copies.first()?;
    match class_view(db, key) {
        Some(view) if copies.len() > 1 || view.hides(first.jar_index) => {
            view.pick(copies.iter()).cloned()
        }
        _ => Some(first.clone()),
    }
}

/// The declaration of `tid` as the analysis of file `from` reads it: for a
/// library class, from the copy `from`'s compilation reads (ADR-0571), and
/// for any other type its one declaration. A class whose every copy the
/// compilation hides is read from the pool's first, as a class-file
/// reference to it is resolved by name.
pub fn type_decl_from<'db>(db: &'db dyn Db, from: FileId, tid: TypeId<'db>) -> Arc<TypeDecl> {
    // A single bytecode copy can still have competing owner copies.
    let reader_identity = match tid.origin(db) {
        DeclOrigin::Bytecode => {
            let name = tid.fqn_ref(db);
            name.class_path.len() > 1 || name.class_path.iter().any(|segment| segment.contains('$'))
        }
        DeclOrigin::BytecodeMethodTypeParams { .. } => true,
        _ => false,
    };
    if !reader_identity
        && !copies_differ(db, tid)
        && kotlin_source_file(db, tid).is_none()
        && (!matches!(tid.origin(db), DeclOrigin::Bytecode)
            || vlie_salsa::target_platform_of(db, from).uses_jvm())
    {
        let decl = type_decl(db, tid);
        return if matches!(tid.origin(db), DeclOrigin::Bytecode)
            && db
                .lookup_file(from)
                .is_some_and(|file| file.language(db) == vlie_salsa::Language::Java)
        {
            decl.with_jvm_view()
        } else {
            decl
        };
    }
    type_decl_in(db, ClassViewKey::of_file(db, from), tid)
}

/// The declaration of `tid` as the view `key` reads it (ADR-0620), as
/// [`type_decl_from`] gives a file's.
pub fn type_decl_in<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Arc<TypeDecl> {
    let copies = class_copies(db, tid);
    let base = if key.source_view() == SourceView::Jvm && kotlin_source_file(db, tid).is_some() {
        jvm_type_decl(db, tid)
    } else if copies.len() < 2 {
        type_decl(db, tid)
    } else {
        match class_view(db, key).and_then(|view| view.pick(copies.iter()).cloned()) {
            Some(copy) if copy != copies[0] => class_copy_decl_of(db, tid, &copy),
            _ => type_decl(db, tid),
        }
    };
    let base = match key.source_view() {
        SourceView::Jvm => base.with_jvm_view(),
        SourceView::Declared => base,
    };
    match key.compilation_view(db) {
        Some(_)
            if matches!(
                tid.origin(db),
                DeclOrigin::Source(_) | DeclOrigin::MethodTypeParams { .. }
            ) && !crate::has_reader_dependent_sources(db) =>
        {
            base
        }
        Some(comp) => TypeDecl::with_compilation(&base, comp),
        None => base.with_binary_view(db, key),
    }
}

/// The language `tid` is written in, read through the compilation `key`
/// names: its source file's for a class, local or anonymous class declared in
/// source, and for a library class Kotlin when the class file carries
/// `@kotlin.Metadata` and Java when it doesn't. `None` for a declaration of
/// neither, such as an error type, a builtin stand-in or a class file no copy
/// of which can be read, so a caller never mistakes an unknown origin for a
/// known one.
pub fn declaring_language<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<vlie_salsa::Language> {
    match tid.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => db.lookup_file(file).map(|sf| sf.language(db)),
        DeclOrigin::Schema { .. } => Some(vlie_salsa::Language::Kotlin),
        DeclOrigin::Bytecode => {
            let decl = type_decl_in(db, key, tid);
            match decl.kind(db) {
                vlie_declaration_types::DeclKind::Error => None,
                _ if decl.is_kotlin_class(db) => Some(vlie_salsa::Language::Kotlin),
                _ => Some(vlie_salsa::Language::Java),
            }
        }
        DeclOrigin::MethodTypeParams { .. }
        | DeclOrigin::BytecodeMethodTypeParams { .. }
        | DeclOrigin::InnerMethodTypeParams { .. }
        | DeclOrigin::Error => None,
    }
}

/// The declaration one copy of the library class `tid` gives.
pub fn class_copy_decl_of<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    copy: &ClassCopy,
) -> Arc<TypeDecl> {
    let Some(jar) = db
        .classpath()
        .and_then(|classpath| jar_id_at(db, classpath, copy.jar_index))
    else {
        return Arc::new(TypeDecl::error(0));
    };
    let path = vlie_salsa::InternedPath::new(db, copy.class_path.clone());
    class_copy_decl(db, tid, jar, copy.jar_index, path)
}

/// The declaration of the copy of `tid` in archive `jar` at `path`, memoized
/// per copy, so compilations that read the same copy share it.
#[salsa::tracked(returns(clone))]
fn class_copy_decl<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    jar: JarId<'db>,
    jar_index: u32,
    path: vlie_salsa::InternedPath<'db>,
) -> Arc<TypeDecl> {
    match vlie_library_index::lookup_class_stub(db, jar, path).filter(|stub| !stub.parse_failed()) {
        Some(stub) => Arc::new(TypeDecl::bytecode(
            stub,
            tid.origin(db),
            ClassCopy {
                jar_index,
                class_path: path.path(db),
            },
        )),
        None => Arc::new(TypeDecl::error(0)),
    }
}

/// Whether javac, completing the classpath class `tid` for the file `from`,
/// finds no class file it can load — the fact `CannotAccessClassFile`
/// (J04005) needs. The copy the file's compilation reads is **present but
/// unloadable** (unreadable, corrupt or truncated), or `tid` is a member class
/// that a Java reader sees declared and **no copy** supplies. A compilation
/// reads its own copy of a class, such as the base or a `META-INF/versions/N`
/// entry of a multi-release archive (ADR-0571), so only that copy decides.
/// Returns `false` when no classpath is set or the copy loads cleanly.
pub fn classpath_class_unloadable(db: &dyn Db, from: FileId, tid: TypeId<'_>) -> bool {
    let Some(classpath) = db.classpath() else {
        return false;
    };
    let Some(copy) = class_copy_from(db, from, tid) else {
        return is_unsupplied_member_class(db, ClassViewKey::of_file(db, from), tid);
    };
    let Some(jar_id) = jar_id_at(db, classpath, copy.jar_index) else {
        return false;
    };
    // The class is indexed on the classpath. An absent stub or a stub that
    // records a parse failure means the indexed class cannot be loaded.
    // `lookup_class_stub` is
    // salsa-memoized and disk-cached, so the common (loadable) case is not
    // re-parsed on every import.
    let interned = vlie_salsa::InternedPath::new(db, copy.class_path);
    vlie_library_index::lookup_class_stub(db, jar_id, interned)
        .is_none_or(|stub| stub.parse_failed())
}

/// Whether `tid`, of which the view reads no copy, is a member class that the
/// class file enclosing it declares.
fn is_unsupplied_member_class(db: &dyn Db, view: ClassViewKey<'_>, tid: TypeId<'_>) -> bool {
    if !matches!(tid.origin(db), DeclOrigin::Bytecode) {
        return false;
    }
    let fqn = tid.fqn(db);
    let Some((name, enclosing)) = fqn.class_path.split_last() else {
        return false;
    };
    if enclosing.is_empty() {
        return false;
    }
    let parent = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::new(fqn.package, enclosing.into()),
    );
    declares_member_class(db, view, parent, name)
}

/// Whether the class file of `parent` a Java reader's view reads declares a
/// member class `name`. kotlinc resolves a member class by its class file
/// alone, so no other reader sees one that is only declared.
fn declares_member_class(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    parent: TypeId<'_>,
    name: &str,
) -> bool {
    !view.is_kotlin_reader()
        && class_copy_in(db, view, parent)
            .and_then(|copy| bytecode_class_stub(db, copy.jar_index, &copy.class_path))
            .is_some_and(|stub| stub.member_classes.iter().any(|member| member == name))
}

/// The `JarId` for the archive at `jar_index` on `classpath`.
///
/// The merged index names an archive by its classpath position; a stub read
/// needs the interned identity. Re-minting it here keeps the merged map free of
/// database-lifetime handles, so it stays a plain derived value.
fn jar_id_at<'db>(
    db: &'db dyn Db,
    classpath: vlie_salsa::ClasspathInput,
    jar_index: u32,
) -> Option<JarId<'db>> {
    Some(classpath.jars(db).get(jar_index as usize)?.jar_id(db))
}

/// Whether the copy of the classpath class `tid` the file `from` reads
/// declares a superclass or an interface naming a transitive dependency type
/// absent from the reader's source and classpath view — the fact
/// `MissingDependencyClass` (K06014) needs. Returns the first such missing
/// dependency's name as source spells it, `p.Outer.Inner` (superclass checked
/// before interfaces, in declaration order), or `None` when no classpath is
/// set, `from` reads no copy, the copy is corrupt, or every declared
/// supertype resolves. A parameterized supertype counts by its class.
///
/// Checks only the class's own **immediate** supertypes — one hop into the
/// bytecode dependency graph. A deeper transitive gap (a supertype-of-a-
/// supertype) has no source-file span to attach a diagnostic to and is left
/// unflagged; it still surfaces indirectly once something in the workspace
/// references that deeper type directly.
pub fn classpath_class_missing_dependency(
    db: &dyn Db,
    from: FileId,
    tid: TypeId<'_>,
) -> Option<SmolStr> {
    let copy = class_copy_from(db, from, tid)?;
    let stub = bytecode_class_stub(db, copy.jar_index, &copy.class_path)?;
    stub.superclass
        .iter()
        .chain(stub.interfaces.iter())
        .find_map(|type_ref| {
            let (vlie_binary_declarations::TypeRef::Single(name)
            | vlie_binary_declarations::TypeRef::Generic { base: name, .. }) = type_ref
            else {
                return None;
            };
            missing_class_name(db, from, name)
        })
}

/// The name source spells for the class of binary name `name`, when nothing
/// declares it. A member class can come from source, whose declarations the
/// index holds by top-level name alone, so its `$`-separated name is followed
/// through the classes enclosing it (JLS 13.1).
fn missing_class_name(db: &dyn Db, from: FileId, name: &str) -> Option<SmolStr> {
    let (package, simple) = crate::decl_provider::split_stub_fqn(name);
    if resolve_type_id_from(db, from, package, simple).is_some() {
        return None;
    }
    let segments = crate::decl_provider::binary_class_segments(simple);
    let view = ClassViewKey::of_file(db, from);
    let declared = nested_types::source_binary_member(db, view, simple, |top| {
        resolve_type_id_from(db, from, package, top)
            .filter(|tid| matches!(tid.origin(db), DeclOrigin::Source(_)))
    });
    if declared.is_some() {
        return None;
    }
    let classes = segments.join(".");
    Some(if package.is_empty() {
        SmolStr::from(classes)
    } else {
        format_smolstr!("{package}.{classes}")
    })
}

/// The stub of the classfile at `class_path` in the classpath's
/// `jar_index`-th jar, if the classpath has it.
pub(super) fn bytecode_class_stub(
    db: &dyn Db,
    jar_index: u32,
    class_path: &SmolStr,
) -> Option<Arc<vlie_binary_declarations::ClassStub>> {
    let classpath = db.classpath()?;
    let jars = classpath.jars(db);
    let jar_id = jars.get(jar_index as usize)?.jar_id(db);
    let interned_path = vlie_salsa::InternedPath::new(db, SmolStr::clone(class_path));
    vlie_library_index::lookup_class_stub(db, jar_id, interned_path)
        .filter(|stub| !stub.parse_failed())
}

/// The source file declaring `type_id` when it is an auxiliary class: a
/// top-level Java class whose name isn't its file's, which javac's
/// `auxiliaryclass` lint asks no other file to use, because a compiler
/// looking for the class by name can't find its file.
pub fn auxiliary_class_file(db: &dyn Db, type_id: TypeId<'_>) -> Option<FileId> {
    let DeclOrigin::Source(file) = type_id.origin(db) else {
        return None;
    };
    let fqn = type_id.fqn(db);
    let [name] = &fqn.class_path[..] else {
        return None;
    };
    let source = db.lookup_file(file)?;
    let path = source.path(db);
    let file_name = path.rsplit(['/', '\\']).next()?;
    let stem = file_name.strip_suffix(".java")?;
    (stem != name.as_str()).then_some(file)
}

/// Resolve a `TypeId` to its declaration in the pool and declared source
/// view. Source origins read their owning declaration, bytecode origins
/// read the first archive copy, and method-type-parameter origins read
/// their owner's signature. Missing or unsupported origins yield an
/// error declaration, except modeled Kotlin builtins.
#[salsa::tracked(returns(clone))]
pub fn type_decl<'db>(db: &'db dyn Db, type_id: TypeId<'db>) -> Arc<TypeDecl> {
    let origin = type_id.origin(db);

    if let DeclOrigin::Schema {
        ref location,
        ref columns,
    } = origin
    {
        return Arc::new(TypeDecl::schema(
            type_id.fqn(db),
            location.clone(),
            Arc::clone(columns),
        ));
    }

    // A Kotlin builtin type no library declares has the declaration Vlie
    // models, so its subtype chain resolves without a standard library.
    if matches!(origin, DeclOrigin::Error)
        && let Some(builtin) = crate::decl_provider::builtin_of(type_id.fqn_ref(db))
    {
        return Arc::new(TypeDecl::kotlin_builtin(builtin));
    }

    // A library class without a file that looks: the pool's first copy
    // (ADR-0571); `type_decl_from` reads the looking compilation's.
    if let DeclOrigin::Bytecode = origin {
        return match class_copies(db, type_id).first() {
            Some(copy) => {
                class_copy_decl_of(db, type_id, copy).with_binary_view(db, ClassViewKey::POOL)
            }
            None => Arc::new(TypeDecl::error(0)),
        };
    }

    // A classfile method's own type parameters: their declaration is the
    // method's generic signature in the stub of the copy that listed it.
    if let DeclOrigin::BytecodeMethodTypeParams {
        jar_index,
        ref class_path,
        member_index,
    } = origin
    {
        return match bytecode_class_stub(db, jar_index, class_path) {
            Some(stub) => Arc::new(TypeDecl::bytecode_method_type_params(
                stub,
                ClassCopy {
                    jar_index,
                    class_path: class_path.clone(),
                },
                member_index,
                origin.clone(),
            )),
            None => Arc::new(TypeDecl::error(0)),
        };
    }

    // A function's own type parameters: their declaration is the function in
    // its file's item tree (`MethodTypeParamsDecl`).
    if let DeclOrigin::MethodTypeParams {
        file,
        top_level,
        ref nesting,
        member_index,
    } = origin
    {
        let Some(source_file) = db.lookup_file(file) else {
            return Arc::new(TypeDecl::error(0));
        };
        // A plugin's generic method, `builder()`, indexes the extended tree.
        let tree = crate::declaration_resolver::source_declarations(db, source_file);
        let loc = ItemLoc {
            top_level,
            nesting: nesting.clone(),
        };
        return Arc::new(TypeDecl::method_type_params(
            vlie_item_tree::queries::file_header(db, source_file),
            tree,
            &loc,
            member_index,
            origin.clone(),
        ));
    }

    let DeclOrigin::Source(file_id) = origin else {
        return Arc::new(TypeDecl::error(0));
    };

    let Some(source_file) = db.lookup_file(file_id) else {
        return Arc::new(TypeDecl::error(0));
    };

    let tree = crate::declaration_resolver::source_declarations(db, source_file);
    let fqn = type_id.fqn(db);

    match locate_class_path(tree, &fqn.class_path) {
        Some(loc) => Arc::new(TypeDecl::source(
            vlie_item_tree::queries::file_header(db, source_file),
            tree,
            loc,
        )),
        None if matches!(&fqn.class_path[..], [name] if source_facade_name(db, source_file).as_ref() == Some(name)) => {
            Arc::new(TypeDecl::source_facade(file_id, tree, fqn))
        }
        None => Arc::new(TypeDecl::error(0)),
    }
}
