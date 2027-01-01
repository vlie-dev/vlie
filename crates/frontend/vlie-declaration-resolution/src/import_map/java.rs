// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java import resolution: single-type, static, and nested-type walks.

#[cfg(feature = "test-utils")]
use std::cell::Cell;

use smallvec::SmallVec;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};

use crate::types::ImportTarget;

use super::{ImportAt, dotted, package_name, resolve_type_path};

#[cfg(feature = "test-utils")]
thread_local! {
    /// Number of owner path steps on the current thread.
    pub static OWNER_SCAN_STEPS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(feature = "test-utils")]
fn bump_owner_scan_step() {
    OWNER_SCAN_STEPS.with(|steps| steps.set(steps.get() + 1));
}

/// An import whose path goes through a class the importing file can't use.
pub(super) struct HiddenImport {
    /// J04006 at that class.
    pub(super) diagnostic: Diagnostic,
    /// Whether a single-type import binds the class it names all the same, so
    /// that each use of the name reports on its own: javac recovers the class
    /// it can't use where the import names it, and finds nothing in a member
    /// class it can't use.
    pub(super) binds: bool,
}

/// The first class of the import path `path` that the importing file can't
/// use, where the path names `class` (JLS 6.6.1, 7.5). javac reads an import
/// from outside every class, so a `private` member class is out of reach even
/// in its own file, and a `protected` one in another package.
///
/// A top-level class that isn't `public` is no class to an import that isn't
/// static: javac reads its name as a package and reports the class selected
/// from it. `None` as well when the path reaches the class through a type
/// that only inherits it, which J03005 reports.
pub(super) fn inaccessible_import<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    path: &[Name],
    class: TypeId<'db>,
    is_static: bool,
    at: ImportAt<'_, '_>,
) -> Option<HiddenImport> {
    let importing = file.file_id(db);
    let from_package = package_name(db, file);
    let fqn = class.fqn(db);
    let same_package = fqn.package.as_str() == from_package;
    let class_path = &fqn.class_path;
    let canonical = path.len() >= class_path.len()
        && path[path.len() - class_path.len()..]
            .iter()
            .map(Name::as_str)
            .eq(class_path.iter().map(SmolStr::as_str));
    if !canonical || same_package && class_path.len() == 1 {
        return None;
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, importing);
    let mut enclosing = None;
    for (depth, name) in class_path.iter().enumerate() {
        let current = if depth + 1 == class_path.len() {
            class
        } else {
            match enclosing {
                None => vlie_declaration_index::resolve_type_id_from(
                    db,
                    importing,
                    &fqn.package,
                    name.as_str(),
                ),
                Some(outer) => vlie_declaration_index::declared_nested_type_id_in(
                    db,
                    view,
                    outer,
                    name.as_str(),
                ),
            }?
        };
        enclosing = Some(current);
        let access = match vlie_declaration_index::type_decl_from(db, importing, current)
            .visibility(db)
        {
            // kotlinc gives a private top-level class package access.
            Visibility::Private if depth > 0 => "private",
            Visibility::Private | Visibility::PackagePrivate if !same_package => "package-private",
            Visibility::Protected if !same_package => "protected",
            _ => continue,
        };
        let reported = if depth == 0 && !is_static { 1 } else { depth };
        let segment = path.len() - class_path.len() + reported.min(class_path.len() - 1);
        return Some(HiddenImport {
            diagnostic: Diagnostic::with_args(
                DiagnosticKind::InaccessibleType,
                at.span(),
                [name.clone(), SmolStr::new_static(access)],
            )
            .with_reported_at(at.segment(segment)),
            binds: depth == 0 || depth + 1 == class_path.len(),
        });
    }
    None
}

/// Whether the file declares a top-level type named `name`.
pub(super) fn declares_top_level_type(tree: &vlie_item_tree::ItemTree, name: &str) -> bool {
    tree.items.iter().any(|item| {
        matches!(
            item,
            vlie_item_tree::Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name)
        )
    })
}

/// Whether `tid` is the file's own top-level type `name`, which the file may
/// import without a clash.
pub(super) fn is_own_top_level_type(
    db: &dyn Db,
    tree: &vlie_item_tree::ItemTree,
    tid: TypeId<'_>,
    name: &str,
) -> bool {
    let fqn = tid.fqn(db);
    let package = tree
        .package
        .as_ref()
        .map(|p| dotted(p.segments()))
        .unwrap_or_default();
    fqn.package.as_str() == package && fqn.class_path.len() == 1 && fqn.class_path[0] == name
}

/// Resolve a dotted import path like `["com", "example", "Foo"]` to an `ImportTarget`.
///
/// Treats `path[..n-1]` as the package and `path[n-1]` as the type name. Emits
/// `J03001` if no type is found in the workspace index or classpath.
pub(super) fn resolve_import_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    at: ImportAt<'_, '_>,
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    importing: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> ImportTarget<'db> {
    let Some((last, owner)) = path.split_last() else {
        return ImportTarget::Unresolved;
    };
    let name = last.as_str();
    let package = dotted(owner);

    // A class that only encloses the imported one, which javac can't
    // complete, is the import's one fault.
    if report_uncompletable_owner(db, path, owner.len(), at, index, importing, diagnostics) {
        return resolve_java_import_owner(db, path, index, importing)
            .map_or(ImportTarget::Unresolved, |(tid, _)| ImportTarget::Type(tid));
    }

    let hits = index.lookup(&package, name);
    match hits.as_slice() {
        [] => {
            // Not a source type — try the classpath (JDK / dependency JARs).
            if let Some(tid) =
                vlie_declaration_index::classpath_type_id_from(db, index.from(), &package, name)
            {
                report_uncompletable_import(db, tid, path, at, importing, diagnostics);
                return ImportTarget::Type(tid);
            }
            // A nested-type import (`a.b.Outer.Inner`) — the last segment is not a
            // top-level type in `a.b.Outer`; re-interpret the tail as a nested
            // chain rooted at a top-level type. Also where J03005 is decided.
            if let Some(target) = resolve_nested_import(db, path, at, importing, diagnostics) {
                return target;
            }
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::UnresolvedImport,
                at.span(),
                [SmolStr::new(dotted(path))],
            ));
            ImportTarget::Unresolved
        }
        [single] => ImportTarget::Type(*single),
        // Multiple hits — ambiguous; store the first, caller can check
        [first, ..] => ImportTarget::Type(*first),
    }
}

/// Re-interpret a dotted import path as `package + top-level type + nested chain`
/// when the plain `package.Type` split failed to resolve.
///
/// Finds the shortest prefix that names a top-level type, then walks each
/// remaining segment as a nested type ([`crate::resolve_nested_type_in`]). If any
/// segment is reached through a subtype that merely *inherits* it — and that
/// subtype is a **source** type, where declared-vs-inherited is reliable — the
/// written name is non-canonical: emit `J03005` with the canonical FQN. The
/// import still binds to the (canonical) type so uses resolve. Returns `None`
/// when no nested interpretation resolves.
fn resolve_nested_import<'db>(
    db: &'db dyn Db,
    path: &[Name],
    at: ImportAt<'_, '_>,
    importing: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ImportTarget<'db>> {
    let (current, noncanonical) = walk_nested_type_path(db, path, importing, true)?;
    if noncanonical {
        push_requires_canonical(db, current, at, diagnostics);
    }
    report_uncompletable_import(db, current, path, at, importing, diagnostics);
    Some(ImportTarget::Type(current))
}

/// The first of the `len` prefixes of a qualified name that names a class
/// file type javac can't complete, as its length, where `resolve` names the
/// type a prefix of that length names, if any. javac reads a qualified name
/// left to right and reports `cant.access` at that class, and nothing else
/// about the name.
pub fn uncompletable_prefix<'db>(
    db: &'db dyn Db,
    from: FileId,
    len: usize,
    mut resolve: impl FnMut(usize) -> Option<TypeId<'db>>,
) -> Option<usize> {
    (1..=len).find(|&end| {
        resolve(end).is_some_and(|tid| {
            matches!(tid.origin(db), DeclOrigin::Bytecode)
                && vlie_declaration_index::classpath_class_unloadable(db, from, tid)
        })
    })
}

/// J04005 for a Java import that names, within its first `len` names, a class
/// whose class file javac can't load: javac completes each while it reads the
/// import. Reported at the `.` that selects that class's name.
///
/// Walks the path left to right once, advancing any active nested-type chains
/// by a single segment per step instead of re-resolving every prefix.
pub(super) fn report_uncompletable_owner<'db>(
    db: &'db dyn Db,
    path: &[Name],
    len: usize,
    at: ImportAt<'_, '_>,
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    importing: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    let len = len.min(path.len());
    // A top-level class of the unnamed package can't be imported.
    if len <= 1 {
        return false;
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, importing).declared();
    let mut pkg = String::new();
    let mut chains: SmallVec<[TypeId<'db>; 2]> = SmallVec::new();
    for (i, segment) in path[..len].iter().enumerate() {
        let seg = segment.as_str();
        #[cfg(feature = "test-utils")]
        bump_owner_scan_step();
        let top = if i == 0 {
            vlie_declaration_index::resolve_type_id_from(db, importing, "", seg)
        } else {
            index.lookup(&pkg, seg).first().copied().or_else(|| {
                vlie_declaration_index::classpath_type_id_from(db, index.from(), &pkg, seg)
            })
        };
        if i > 0 {
            chains.retain_mut(|current| {
                #[cfg(feature = "test-utils")]
                bump_owner_scan_step();
                match crate::resolve_nested_type_in(db, view, *current, seg) {
                    vlie_declaration_index::NestedLookup::Declared(child) => {
                        *current = child;
                        true
                    }
                    vlie_declaration_index::NestedLookup::Inherited { type_id, .. }
                        if current.origin(db) != DeclOrigin::Source(importing) =>
                    {
                        *current = type_id;
                        true
                    }
                    vlie_declaration_index::NestedLookup::Inherited { .. }
                    | vlie_declaration_index::NestedLookup::Absent => false,
                }
            });
            let resolved = top.or_else(|| chains.first().copied());
            if resolved.is_some_and(|tid| {
                matches!(tid.origin(db), DeclOrigin::Bytecode)
                    && vlie_declaration_index::classpath_class_unloadable(db, importing, tid)
            }) {
                diagnostics.push(
                    Diagnostic::new(DiagnosticKind::CannotAccessClassFile, at.span())
                        .with_reported_at(at.segment(i)),
                );
                return true;
            }
        }
        if let Some(tid) = top
            && i + 1 < len
        {
            chains.push(tid);
        }
        if !pkg.is_empty() {
            pkg.push('.');
        }
        pkg.push_str(seg);
    }
    false
}

/// javac's `TypeEnter` completes a single-type import's class, so a class
/// whose class file it can't load is J04005 at the import, and one it keeps
/// but rejects, such as a version it doesn't read, J06009 there as at each
/// use. javac reports either at the `.` that selects the class's name.
fn report_uncompletable_import<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    path: &[Name],
    at: ImportAt<'_, '_>,
    importing: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if vlie_declaration_index::classpath_class_unloadable(db, importing, tid) {
        diagnostics.push(
            Diagnostic::new(DiagnosticKind::CannotAccessClassFile, at.span())
                .with_reported_at(at.selected_at()),
        );
    } else if let Some(reason) = vlie_declaration_index::class_file_unreadable(db, tid, importing) {
        diagnostics.push(
            Diagnostic::with_args(
                DiagnosticKind::ClassFileUnreadable,
                at.span(),
                [SmolStr::new(dotted(path)), reason],
            )
            .with_reported_at(at.selected_at()),
        );
    }
}

/// J03006 for a static import of a name from `owner`.
fn static_import_not_from_class(owner: &[Name], at: ImportAt<'_, '_>) -> Diagnostic {
    Diagnostic::with_args(
        DiagnosticKind::StaticImportNotFromClassOrInterface,
        at.span(),
        [SmolStr::new(dotted(owner))],
    )
}

/// J03005 for an import whose qualified name reaches `type_id` through a
/// type that only inherits it, naming the canonical name javac asks for
/// (`Check.checkCanonical`).
pub(super) fn push_requires_canonical(
    db: &dyn Db,
    type_id: TypeId<'_>,
    at: ImportAt<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::ImportRequiresCanonical,
        at.span(),
        [SmolStr::new(canonical_fqn_string(db, type_id))],
    ));
}

/// Re-interpret a dotted path as `package + top-level type + nested chain`,
/// walking each remaining segment as a nested type
/// ([`crate::resolve_nested_type_in`]). Returns the resolved `TypeId` plus
/// whether the path reached it through an *inherited* (non-canonical) member
/// of a source supertype, mirroring [`resolve_nested_import`]'s own
/// canonical-name check — shared so [`resolve_static_member`] can resolve a
/// static import whose owner is itself a nested type
/// (`import static a.b.Outer.Inner.CONST`), not just a top-level one. Also
/// reused by [`crate::resolve_type_ref_to_id`] for a qualified
/// `Outer.Inner` value-position type reference (`new Outer.Inner()`), which
/// otherwise only tries `Outer` as a *package* name.
///
/// The top-level type is the one `from`'s module and compilation see, so a
/// file of guava's `android/` reactor reaches its own copy of a class the
/// main reactor declares too (ADR-0387).
pub(crate) fn resolve_nested_type_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    from: FileId,
) -> Option<(TypeId<'db>, bool)> {
    walk_nested_type_path(db, path, from, false)
}

/// An import's owner path in a Java file: a package and a top-level type, or
/// a nested chain as [`walk_nested_type_path`] reads it from `importing`,
/// with whether the chain is non-canonical.
pub(crate) fn resolve_java_import_owner<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    importing: FileId,
) -> Option<(TypeId<'db>, bool)> {
    resolve_type_path(db, path, index)
        .map(|type_id| (type_id, false))
        .or_else(|| walk_nested_type_path(db, path, importing, true))
}

/// Whether a proper prefix of `path` names a type, so a name after it that
/// resolves to nothing is a member javac can't find in that type
/// (`cant.resolve.location`) and not a package that doesn't exist.
pub(super) fn prefix_names_type<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
) -> bool {
    let mut pkg = String::new();
    for segment in &path[..path.len().saturating_sub(1)] {
        let seg = segment.as_str();
        #[cfg(feature = "test-utils")]
        bump_owner_scan_step();
        let found = !index.lookup(&pkg, seg).is_empty()
            || vlie_declaration_index::classpath_type_id_from(db, index.from(), &pkg, seg)
                .is_some();
        if found {
            return true;
        }
        if !pkg.is_empty() {
            pkg.push('.');
        }
        pkg.push_str(seg);
    }
    false
}

/// [`resolve_nested_type_path`] as the file `from` sees it, read for an
/// import of that file when `import` is set. javac resolves a file's imports
/// while it completes the first class the file declares, before any class of
/// the file has its supertypes (`TypeEnter.ImportsPhase` runs ahead of
/// `HierarchyPhase`), so a member type the import reaches only through the
/// supertypes of a class declared in that same file isn't found there. A
/// class of another file completes before the importing one when javac reads
/// that file first, and Vlie reads every other file as completed.
fn walk_nested_type_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    from: FileId,
    import: bool,
) -> Option<(TypeId<'db>, bool)> {
    // A class header resolves its imports through this walk, and a header
    // never reads a JVM projection, which reads headers itself.
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from).declared();
    let importing = import.then_some(from);
    let first = usize::from(!import && !sees_unnamed_package(db, from));
    for split in first..path.len().saturating_sub(1) {
        let pkg = dotted(&path[..split]);
        let top_name = path[split].as_str();
        let Some(mut current) =
            vlie_declaration_index::resolve_type_id_from(db, from, &pkg, top_name)
        else {
            continue;
        };

        let mut noncanonical = false;
        let mut resolved = true;
        for seg in &path[split + 1..] {
            match crate::resolve_nested_type_in(db, view, current, seg.as_str()) {
                vlie_declaration_index::NestedLookup::Declared(child) => current = child,
                vlie_declaration_index::NestedLookup::Inherited { .. }
                    if importing
                        .is_some_and(|file| current.origin(db) == DeclOrigin::Source(file)) =>
                {
                    resolved = false;
                    break;
                }
                vlie_declaration_index::NestedLookup::Inherited { type_id, .. } => {
                    // The path names the member type through a type that only
                    // inherits it when the type found isn't nested in that
                    // type, which its own name tells for a class file too.
                    let outer = current.fqn(db);
                    let found = type_id.fqn(db);
                    if found.package != outer.package
                        || found.class_path.split_last().map(|(_, o)| o)
                            != Some(&outer.class_path[..])
                    {
                        noncanonical = true;
                    }
                    current = type_id;
                }
                vlie_declaration_index::NestedLookup::Absent => {
                    resolved = false;
                    break;
                }
            }
        }
        if !resolved {
            continue;
        }
        return Some((current, noncanonical));
    }
    None
}

/// Whether a name in `file` can start with a top-level type of the unnamed
/// package: a Java file of a named package sees none of them (JLS 7.4.2),
/// and Kotlin code sees them from any package.
fn sees_unnamed_package(db: &dyn Db, file: FileId) -> bool {
    db.lookup_file(file).is_none_or(|source| {
        source.language(db) != Language::Java
            || vlie_item_tree::queries::file_header(db, source)
                .package
                .is_none()
    })
}

/// Render a resolved `TypeId`'s canonical dotted name (`pkg.Outer.Inner`).
fn canonical_fqn_string<'db>(db: &'db dyn Db, type_id: TypeId<'db>) -> String {
    let fqn = type_id.fqn(db);
    let path = fqn
        .class_path
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".");
    if fqn.package.is_empty() {
        path
    } else {
        format!("{}.{}", fqn.package, path)
    }
}

/// Resolve the class part of a static import (`import static pkg.Cls.member`).
///
/// Returns one `ImportTarget::Member` per static member named `member` that the
/// resolved owner declares or inherits — a static single-import of an
/// overloaded method (`import static Foo.bar;` where `Foo` declares several
/// `bar` overloads) must bring every overload into scope as a call candidate,
/// not just whichever one happens to be declared first. Empty when
/// unresolved.
pub(super) fn resolve_static_member<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    class_path: &[Name],
    member: &Name,
    at: ImportAt<'_, '_>,
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    diagnostics: &mut Vec<Diagnostic>,
) -> SmallVec<[ImportTarget<'db>; 1]> {
    let from_file = file.file_id(db);
    // A static import's owner may itself be a nested type
    // (`import static a.b.Outer.Inner.CONST`), which the plain
    // package+top-level-type split in `resolve_type_path` cannot see — fall
    // back to the same nested-chain walk `resolve_nested_import` uses for
    // ordinary type imports.
    // javac reports a static import whose owner it can't complete as it
    // reports one whose owner is no class.
    if report_uncompletable_owner(
        db,
        class_path,
        class_path.len(),
        at,
        index,
        from_file,
        diagnostics,
    ) {
        diagnostics.push(static_import_not_from_class(class_path, at));
        return SmallVec::new();
    }
    let owner = resolve_java_import_owner(db, class_path, index, from_file);
    let hidden = match owner {
        Some((tid, false)) => inaccessible_import(db, file, class_path, tid, true, at),
        _ => None,
    };
    let type_id = match owner {
        Some((tid, noncanonical)) if hidden.is_none() => {
            if noncanonical {
                push_requires_canonical(db, tid, at, diagnostics);
            }
            tid
        }
        _ => {
            // The owner names no class or interface the file can use, the
            // one a static import must name (JLS 7.5.3). javac reports that
            // beside the name it can't resolve or use, both for this one
            // fault.
            diagnostics.push(static_import_not_from_class(class_path, at));
            diagnostics.extend(hidden.map(|hidden| hidden.diagnostic));
            return SmallVec::new();
        }
    };

    let package = package_name(db, file);
    let mut targets = java_static_members(db, file, type_id, member.as_str());

    // A member type is a static member too (JLS 8.5.1), so the same import
    // brings a member type of the name into scope beside the fields and
    // methods: `import static io.vavr.API.Match;` imports both the method
    // `Match` and the class `API.Match`, as javac's
    // `TypeEnter.importNamedStatic` does. It imports one the whole package
    // can use alone, and finds no other (`Check.importAccessible`).
    let member_type = match crate::resolve_nested_type_in(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, from_file),
        type_id,
        member.as_str(),
    ) {
        vlie_declaration_index::NestedLookup::Declared(nested) => Some(nested),
        vlie_declaration_index::NestedLookup::Inherited { type_id, .. } => Some(type_id),
        vlie_declaration_index::NestedLookup::Absent => None,
    };
    targets.extend(
        member_type
            .filter(|&nested| {
                crate::resolve::java_import_reaches(
                    db,
                    nested,
                    vlie_declaration_index::type_decl_from(db, from_file, nested).visibility(db),
                    &package,
                )
            })
            .map(ImportTarget::Type),
    );
    // No static member of the name: javac's `cant.resolve.location`, when the
    // owner's declaration could be read to know.
    if targets.is_empty()
        && vlie_declaration_index::type_decl_from(db, from_file, type_id).kind(db)
            != vlie_declaration_types::DeclKind::Error
    {
        let full_path = format_smolstr!("{}.{}", dotted(class_path), member.as_str());
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::UnresolvedImport,
            at.span(),
            [full_path],
        ));
    }
    targets
}

/// The static members `name` of `owner` that a static import of the Java
/// `file` binds.
///
/// JLS §7.5.3: a single-static-import names *every* static member of the
/// type with that simple name — the whole overload set, inherited members
/// included, and a member is inherited unless one the type declares or
/// inherits nearer hides it by signature (JLS 8.4.8). That is the member
/// set a static-import-on-demand reads at its use site, so both come from
/// one closure. A member the file's package can't use is no member the
/// import finds.
pub(super) fn java_static_members<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    owner: TypeId<'db>,
    name: &str,
) -> SmallVec<[ImportTarget<'db>; 1]> {
    let from = file.file_id(db);
    let package = package_name(db, file);
    crate::resolve::members_over_type_closure_keyed(
        db,
        owner,
        name,
        from,
        false,
        crate::resolve::ParamKeys::Written,
    )
    .into_iter()
    .filter(|resolved| crate::resolve::is_java_static_importable(db, from, &package, resolved))
    .filter_map(|resolved| match resolved {
        crate::ResolvedName::Member {
            owner,
            member_index,
        } => Some(ImportTarget::Member {
            owner,
            member_index,
        }),
        _ => None,
    })
    .collect()
}
