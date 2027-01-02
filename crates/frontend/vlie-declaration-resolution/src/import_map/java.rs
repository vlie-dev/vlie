// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java import resolution: single-type, static, and nested-type walks.

use rustc_hash::FxHashSet;
use smallvec::{SmallVec, smallvec};
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};

use crate::types::ImportTarget;

use super::{ImportAt, dotted, package_name, resolve_type_path};

/// What the qualified name of a type in an import of a Java file names.
pub(crate) enum ImportedName<'db> {
    Class(ImportedClass<'db>),
    /// The name at this index of the path names two member types that the
    /// class before it inherits (JLS 8.5).
    Ambiguous(usize),
    Missing,
}

impl<'db> ImportedName<'db> {
    pub(crate) fn class(self) -> Option<ImportedClass<'db>> {
        match self {
            Self::Class(class) => Some(class),
            Self::Ambiguous(_) | Self::Missing => None,
        }
    }
}

/// The class an import names.
pub(crate) struct ImportedClass<'db> {
    pub(crate) class: TypeId<'db>,
    /// Whether the path reaches the class through a type that only inherits
    /// it, which J03005 reports.
    pub(super) noncanonical: bool,
    /// The first class of the path that the importing file can't use.
    pub(super) hidden: Option<HiddenClass>,
}

impl ImportedClass<'_> {
    /// Whether a single-type import binds the class. javac recovers a class
    /// the file can't use where the import names it, so that each use of the
    /// name reports on its own, and finds nothing in a member class the file
    /// can't use.
    pub(crate) fn binds(&self) -> bool {
        self.hidden.as_ref().is_none_or(|hidden| hidden.binds)
    }

    /// Whether the file can use each class of the path, which an import of
    /// the class's members needs.
    pub(crate) fn is_usable(&self) -> bool {
        self.hidden.is_none()
    }
}

/// A class of an import's path that the importing file can't use (JLS 6.6.1,
/// 7.5).
pub(crate) struct HiddenClass {
    /// Where the path selects the class.
    segment: usize,
    name: SmolStr,
    access: &'static str,
    /// Whether an import that isn't static takes the class's name for a
    /// package's, as javac does for a top-level class it can't use.
    pub(super) reads_as_package: bool,
    binds: bool,
}

impl HiddenClass {
    /// J04006 at the class.
    pub(super) fn diagnostic(&self, at: ImportAt<'_, '_>) -> Diagnostic {
        Diagnostic::with_args(
            DiagnosticKind::InaccessibleType,
            at.span(),
            [self.name.clone(), SmolStr::new_static(self.access)],
        )
        .with_reported_at(at.segment(self.segment))
    }
}

/// J06003 for the name at `segment` of an import's path, which names two
/// member types.
pub(super) fn ambiguous_segment(segment: usize, at: ImportAt<'_, '_>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::AmbiguousReference, at.span())
        .with_reported_at(at.segment(segment))
}

/// The class the qualified name `path` names in an import of the Java file
/// `index` reads for: a top-level type of a package, or a member type of the
/// class before it.
///
/// No import reaches a type of the unnamed package (JLS 7.5). javac resolves
/// a file's imports while it completes the first class the file declares,
/// before any class of the file has its supertypes (`TypeEnter.ImportsPhase`
/// runs ahead of `HierarchyPhase`), so a member type the import reaches only
/// through the supertypes of a class declared in that same file isn't found
/// there. A class of another file completes before the importing one when
/// javac reads that file first, and Vlie reads every other file as completed.
pub(crate) fn imported_class<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    is_static: bool,
) -> ImportedName<'db> {
    if path.len() > 1
        && let Some(top) = resolve_type_path(db, path, index)
    {
        let chain = smallvec![top];
        return classify(db, path, index, is_static, &ClassChain::of(chain));
    }
    let importing = index.from();
    // A class header resolves its imports through this walk, and a header
    // never reads a JVM projection, which reads headers itself.
    let view = index.view();
    let mut ambiguous = None;
    for split in 1..path.len().saturating_sub(1) {
        let Some(top) = resolve_type_path(db, &path[..=split], index) else {
            continue;
        };
        let mut found = ClassChain::of(smallvec![top]);
        let mut owner = top;
        for (at, name) in path.iter().enumerate().skip(split + 1) {
            let members = member_types_of(db, view, importing, owner, name.as_str());
            match members.as_slice() {
                [] => break,
                [(member, reached)] => {
                    found.noncanonical |= *reached != Reached::Declared;
                    if *reached == Reached::NotInherited {
                        found.not_inherited.get_or_insert(found.classes.len());
                    }
                    found.classes.push(*member);
                    owner = *member;
                }
                _ => {
                    ambiguous.get_or_insert(at);
                    break;
                }
            }
        }
        if found.classes.len() == path.len() - split {
            return classify(db, path, index, is_static, &found);
        }
    }
    ambiguous.map_or(ImportedName::Missing, ImportedName::Ambiguous)
}

/// How a class has a member type of a name.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Reached {
    Declared,
    Inherited,
    /// A superclass declares it and the class can't inherit it.
    NotInherited,
}

/// The classes that the last names of an import's path select, outermost
/// first.
struct ClassChain<'db> {
    classes: SmallVec<[TypeId<'db>; 3]>,
    /// Whether a class of the path doesn't declare the next one.
    noncanonical: bool,
    /// The first of `classes` that the one before it can't inherit.
    not_inherited: Option<usize>,
}

impl<'db> ClassChain<'db> {
    fn of(classes: SmallVec<[TypeId<'db>; 3]>) -> Self {
        Self {
            classes,
            noncanonical: false,
            not_inherited: None,
        }
    }
}

/// The member types `name` of `owner` that an import of the file `importing`
/// finds. One that `owner`'s superclass declares and `owner` can't inherit is
/// found all the same, as the class that is there and can't be used
/// (`Resolve.findMemberType`).
fn member_types_of<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    importing: FileId,
    owner: TypeId<'db>,
    name: &str,
) -> SmallVec<[(TypeId<'db>, Reached); 1]> {
    if let Some(member) = vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name)
    {
        return smallvec![(member, Reached::Declared)];
    }
    if owner.origin(db) == DeclOrigin::Source(importing)
        && view.source_view() != vlie_declaration_index::SourceView::Unaugmented
    {
        return SmallVec::new();
    }
    let inherited = crate::inherited_nested_types_in(db, view, owner, name);
    if !inherited.is_empty() {
        return inherited
            .into_iter()
            .map(|(class, _)| (class, Reached::Inherited))
            .collect();
    }
    let mut seen = FxHashSet::default();
    std::iter::successors(Some(owner), |&class| {
        crate::resolved_superclass_in(db, view, class)
    })
    .skip(1)
    .take_while(|&class| seen.insert(class))
    .find_map(|class| vlie_declaration_index::declared_nested_type_id_in(db, view, class, name))
    .map(|member| (member, Reached::NotInherited))
    .into_iter()
    .collect()
}

/// The class at the end of `chain`, the classes the last names of `path`
/// select, and the first of them the importing file can't use. javac reads
/// an import from outside every class, so a `private` member class is out of
/// reach even in its own file, and a `protected` one in another package.
fn classify<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    is_static: bool,
    found: &ClassChain<'db>,
) -> ImportedName<'db> {
    let chain = &found.classes;
    let Some(&class) = chain.last() else {
        return ImportedName::Missing;
    };
    let importing = index.from();
    let package = db
        .lookup_file(importing)
        .map(|file| package_name(db, file))
        .unwrap_or_default();
    let view = index.view();
    let hidden = chain.iter().enumerate().find_map(|(depth, &class)| {
        let visibility = crate::type_imports::java_type_visibility(db, view, class);
        if found.not_inherited != Some(depth)
            && crate::resolve::java_import_reaches(db, class, visibility, &package)
        {
            return None;
        }
        let access = match visibility {
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            _ => "package-private",
        };
        let reads_as_package = depth == 0 && !is_static;
        // javac reports such a class at the name after it.
        let selected = (depth + usize::from(reads_as_package)).min(chain.len() - 1);
        Some(HiddenClass {
            segment: path.len() - chain.len() + selected,
            name: class.fqn(db).class_path.last().cloned().unwrap_or_default(),
            access,
            reads_as_package,
            binds: depth == 0 || depth + 1 == chain.len(),
        })
    });
    ImportedName::Class(ImportedClass {
        class,
        noncanonical: found.noncanonical,
        hidden,
    })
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

/// The class the single-type import of `path` binds, with a diagnostic for
/// what is wrong with the name: `J03001` when it names no type, `J04006` or
/// `J06003` at a name of the path that can't be used or names two types, and
/// `J03005` when a type that only inherits the class stands in the path. That
/// import binds the class all the same, so that its uses resolve.
pub(super) fn resolve_import_path<'db>(
    db: &'db dyn Db,
    path: &[Name],
    at: ImportAt<'_, '_>,
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    importing: FileId,
    diagnostics: &mut Vec<Diagnostic>,
) -> ImportTarget<'db> {
    // A class that only encloses the imported one, which javac can't
    // complete, is the import's one fault.
    let owner = path.len().saturating_sub(1);
    let incomplete = report_uncompletable_owner(db, path, owner, at, index, importing, diagnostics);
    let found = match imported_class(db, path, index, false) {
        ImportedName::Class(found) => found,
        ImportedName::Ambiguous(_) | ImportedName::Missing if incomplete => {
            return ImportTarget::Unresolved;
        }
        ImportedName::Ambiguous(segment) => {
            diagnostics.push(ambiguous_segment(segment, at));
            return ImportTarget::Unresolved;
        }
        ImportedName::Missing => {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::UnresolvedImport,
                at.span(),
                [SmolStr::new(dotted(path))],
            ));
            return ImportTarget::Unresolved;
        }
    };
    let target = if found.binds() {
        ImportTarget::Type(found.class)
    } else {
        ImportTarget::Unresolved
    };
    if incomplete {
        return target;
    }
    match found.hidden {
        Some(hidden) => diagnostics.push(hidden.diagnostic(at)),
        None if found.noncanonical => push_requires_canonical(db, found.class, at, diagnostics),
        None => {}
    }
    report_uncompletable_import(db, found.class, path, at, importing, diagnostics);
    target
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, importing).declared();
    let mut pkg = String::new();
    let mut chains: SmallVec<[TypeId<'db>; 2]> = SmallVec::new();
    for (i, segment) in path[..len].iter().enumerate() {
        let seg = segment.as_str();
        // A name alone is a package, because no import reaches a class of
        // the unnamed one (JLS 7.5).
        if i > 0 {
            let top = index.lookup(&pkg, seg).first().copied().or_else(|| {
                vlie_declaration_index::classpath_type_id_from(db, index.from(), &pkg, seg)
            });
            chains.retain_mut(|current| {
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
            chains.extend(top);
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

/// The class a qualified name `package.Outer.Inner` names in the file `from`,
/// for a name that isn't a top-level type of a package: the shortest prefix
/// that names a top-level type, then a member type for each name after it.
/// The top-level type is the one `from`'s module and compilation see, so a
/// file of guava's `android/` reactor reaches its own copy of a class the
/// main reactor declares too (ADR-0387).
pub(crate) fn resolve_nested_type_path<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    path: &[Name],
    from: FileId,
) -> Option<TypeId<'db>> {
    // A class header resolves its names through this walk, and a header
    // never reads a JVM projection, which reads headers itself.
    let first = usize::from(!sees_unnamed_package(db, from));
    (first..path.len().saturating_sub(1)).find_map(|split| {
        let package = dotted(&path[..split]);
        let top =
            vlie_declaration_index::resolve_type_id_from(db, from, &package, path[split].as_str())?;
        path[split + 1..].iter().try_fold(top, |owner, name| {
            crate::resolve_nested_type_in(db, view, owner, name.as_str()).type_id()
        })
    })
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
    // package+top-level-type split in `resolve_type_path` cannot see, so
    // the walk of ordinary type imports, `imported_class`, finds it.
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
    let fault = match imported_class(db, class_path, index, true) {
        ImportedName::Class(owner) => match owner.hidden {
            Some(hidden) => Some(hidden.diagnostic(at)),
            None => {
                if owner.noncanonical {
                    push_requires_canonical(db, owner.class, at, diagnostics);
                }
                return static_members_of(
                    db,
                    file,
                    owner.class,
                    class_path,
                    member,
                    at,
                    diagnostics,
                );
            }
        },
        ImportedName::Ambiguous(segment) => Some(ambiguous_segment(segment, at)),
        ImportedName::Missing => None,
    };
    // The owner names no class or interface the file can use, the one a
    // static import must name (JLS 7.5.3). javac reports that beside the name
    // it can't resolve or use, both for this one fault.
    diagnostics.push(static_import_not_from_class(class_path, at));
    diagnostics.extend(fault);
    SmallVec::new()
}

/// What a static import of `member` from the class `type_id`, which it names
/// as `class_path`, binds in `file`, or `J03001` for nothing.
fn static_members_of<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    type_id: TypeId<'db>,
    class_path: &[Name],
    member: &Name,
    at: ImportAt<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> SmallVec<[ImportTarget<'db>; 1]> {
    let from_file = file.file_id(db);
    let mut targets = java_static_members(db, file, type_id, member.as_str());
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from_file);
    targets.extend(
        static_member_types(db, view, type_id, member.as_str(), &package_name(db, file))
            .into_iter()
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

/// The member types `name` of `owner` that a static import of a Java file in
/// `package` binds.
///
/// A member type is a static member too (JLS 8.5.1), so the same import
/// brings it into scope beside the fields and methods: `import static
/// io.vavr.API.Match;` imports both the method `Match` and the class
/// `API.Match`, as javac's `TypeEnter.importNamedStatic` does. It imports one
/// that is static and that the whole package can use, and finds no other
/// (`Check.importAccessible`). Of two that `owner` inherits it imports both,
/// and only a use of the name is ambiguous.
pub(crate) fn static_member_types<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    package: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    let mut types = static_types_of(db, view, owner, name);
    types.retain(|class| crate::type_imports::is_java_importable_type(db, view, *class, package));
    types
}

/// The static member types `name` that `owner` declares or else inherits,
/// whoever can use them.
pub(crate) fn static_types_of<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    let mut types: SmallVec<[TypeId<'db>; 1]> =
        match vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name) {
            Some(declared) => smallvec![declared],
            None => crate::inherited_nested_types_in(db, view, owner, name)
                .into_iter()
                .map(|(class, _)| class)
                .collect(),
        };
    types
        .retain(|class| !vlie_declaration_index::type_decl_in(db, view, *class).is_inner_class(db));
    types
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
        true,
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
