// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declared nested types, enclosing classes and Kotlin companions.

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use super::{
    ClassViewKey, binary_name, bytecode_class_stub, class_copy_in, class_copy_named,
    declares_member_class, type_decl_in,
};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::Item;

/// Resolve a `class_path` (top-level name, then nested names) to the [`ItemLoc`]
/// of the [`vlie_item_tree::item_tree::ClassItem`] it names within `tree`.
///
/// The first segment matches a top-level `Item::Class`; each subsequent segment
/// matches a `MemberItem::Nested` by name, and its **raw member index** is
/// recorded in the returned `ItemLoc::nesting`. Returns `None` if any segment
/// fails to match.
pub fn locate_class_path(
    tree: &vlie_item_tree::ItemTree,
    class_path: &[SmolStr],
) -> Option<ItemLoc> {
    let (first, rest) = class_path.split_first()?;

    let (top_idx, mut class) = tree.items.iter().enumerate().find_map(|(i, item)| {
        let Item::Class(c) = item else { return None };
        (c.name.as_ref().map(|n| n.as_str()) == Some(first.as_str())).then_some((i as u32, c))
    })?;

    let mut loc = ItemLoc::top_level(top_idx);
    for seg in rest {
        let (member_idx, child) = class
            .members
            .iter()
            .enumerate()
            .find_map(|(i, m)| match m {
                vlie_item_tree::item_tree::MemberItem::Nested(c)
                    if c.name.as_ref().map(|n| n.as_str()) == Some(seg.as_str()) =>
                {
                    Some((i as u32, c))
                }
                _ => None,
            })?;
        loc = loc.nested(member_idx);
        class = child;
    }
    Some(loc)
}

/// The [`vlie_item_tree::item_tree::ClassItem`] named by `fqn` within `tree` (`tree`
/// must be `fqn`'s own file's item tree) — the full-nesting-aware
/// counterpart of matching `fqn.class_path` against only `tree.items`'
/// top-level entries, which silently misses (or, worse, matches a same-named
/// *different* top-level class than) any nested type.
pub fn class_item_for_fqn<'a>(
    tree: &'a vlie_item_tree::ItemTree,
    fqn: &FqName,
) -> Option<&'a vlie_item_tree::item_tree::ClassItem> {
    let loc = locate_class_path(tree, &fqn.class_path)?;
    crate::decl_provider::navigate_class_item(tree, &loc)
}

// ── Nested-type resolution ───────────────────────────────────────────────────

/// The outcome of looking a nested type up *through* an enclosing type.
///
/// The distinction between [`NestedLookup::Declared`] and
/// [`NestedLookup::Inherited`] is exactly the canonical-vs-non-canonical name
/// question `import a.b.Outer.Inner` (J03005) turns on: a nested type named
/// through the type that *declares* it is canonical; named through a subtype
/// that merely *inherits* it, it is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NestedLookup<'db> {
    /// The nested type is declared directly in the queried type.
    Declared(TypeId<'db>),
    /// The nested type is inherited; `declaring` is the supertype that declares
    /// it, and `type_id` is rooted there (its canonical name).
    Inherited {
        type_id: TypeId<'db>,
        declaring: TypeId<'db>,
    },
    /// No nested type of that name is reachable from the queried type.
    Absent,
}

impl<'db> NestedLookup<'db> {
    /// The resolved nested `TypeId`, if any (declared or inherited).
    pub fn type_id(self) -> Option<TypeId<'db>> {
        match self {
            NestedLookup::Declared(t) => Some(t),
            NestedLookup::Inherited { type_id, .. } => Some(type_id),
            NestedLookup::Absent => None,
        }
    }
}

/// Resolve a nested type named `name` *declared directly* within `parent`.
///
/// Inheritance-blind: it returns the child `TypeId` — `parent`'s class-path
/// extended by `name` — only when `parent`'s own body declares a nested type of
/// that name. Supports source parents (via the item tree) and, best-effort,
/// bytecode parents (via the member's class-file identity).
pub fn declared_nested_type_id<'db>(
    db: &'db dyn Db,
    parent: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    declared_nested_type_id_in(db, ClassViewKey::POOL, parent, name)
}

/// [`declared_nested_type_id`] as the view `view` sees the classpath
/// (ADR-0571, ADR-0702): a bytecode nested type resolves when an archive
/// `view` reads holds the member class, or, for a Java reader, when the class
/// file of `Outer` it reads declares the member class, which javac then fails
/// to complete (see [`crate::classpath_class_unloadable`]).
pub fn declared_nested_type_id_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let fqn = parent.fqn(db);
    match parent.origin(db) {
        DeclOrigin::Source(file_id) => {
            let source_file = db.lookup_file(file_id)?;
            let tree = crate::declaration_resolver::source_declarations(db, source_file);
            let loc = locate_class_path(tree, &fqn.class_path)?;
            let class = crate::decl_provider::navigate_class_item(tree, &loc)?;
            let declares = class.members.iter().any(|m| {
                matches!(m,
                    vlie_item_tree::item_tree::MemberItem::Nested(c)
                        if c.name.as_ref().map(|n| n.as_str()) == Some(name))
            });
            if !declares {
                return None;
            }
            let mut segs: Vec<SmolStr> = fqn.class_path.to_vec();
            segs.push(SmolStr::new(name));
            let child = FqName::new(fqn.package, segs.into_boxed_slice());
            Some(TypeId::new(db, DeclOrigin::Source(file_id), child))
        }
        DeclOrigin::Bytecode => {
            let binary = binary_name(&fqn);
            if !bytecode_member_exists(db, view, &binary, name)
                && !declares_member_class(db, view, parent, name)
            {
                return None;
            }
            let mut segs: Vec<SmolStr> = fqn.class_path.to_vec();
            segs.push(SmolStr::new(name));
            let child = FqName::new(fqn.package, segs.into_boxed_slice());
            Some(TypeId::new(db, DeclOrigin::Bytecode, child))
        }
        _ => None,
    }
}

/// Resolves a binary name by following the actual names of source members.
/// Dollar signs can be part of any one of those names. Each candidate
/// boundary is tested against a declaration, starting with the longest.
pub(crate) fn source_binary_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    simple: &str,
    mut top_level: impl FnMut(&str) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    let mut pending = Vec::new();
    for (offset, _) in simple.match_indices('$') {
        if let Some(top) = top_level(&simple[..offset]) {
            pending.push((top, &simple[offset + 1..]));
        }
    }
    while let Some((parent, rest)) = pending.pop() {
        if let Some(member) = declared_nested_type_id_in(db, view, parent, rest) {
            return Some(member);
        }
        for (offset, _) in rest.match_indices('$') {
            if let Some(member) = declared_nested_type_id_in(db, view, parent, &rest[..offset]) {
                pending.push((member, &rest[offset + 1..]));
            }
        }
    }
    None
}

/// A JVM class's member identity comes from its own InnerClasses entry.
/// Metadata-only library entries do not have a JVM attribute, so their
/// encoded member name is used.
fn bytecode_member_exists(db: &dyn Db, view: ClassViewKey<'_>, outer: &str, name: &str) -> bool {
    let binary = format!("{outer}${name}");
    let Some(copy) = class_copy_named(db, view, &binary) else {
        return false;
    };
    let Some(stub) = bytecode_class_stub(db, copy.jar_index, &copy.class_path) else {
        return false;
    };
    if stub.member_class_name.is_some() {
        return stub.enclosing_class.as_deref() == Some(outer)
            && stub.member_class_name.as_deref() == Some(name);
    }
    copy.class_path
        .starts_with(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX)
        && !name.is_empty()
        && !name.contains('$')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// Simple names of nested types declared directly inside `parent`, as `view`
/// sees the classpath (source declarations or classpath `Outer$Inner` entries).
pub fn declared_nested_type_names_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
) -> Vec<SmolStr> {
    let fqn = parent.fqn(db);
    let mut names: Vec<SmolStr> = match parent.origin(db) {
        DeclOrigin::Source(file_id) => {
            let Some(source_file) = db.lookup_file(file_id) else {
                return Vec::new();
            };
            let tree = crate::declaration_resolver::source_declarations(db, source_file);
            let Some(loc) = locate_class_path(tree, &fqn.class_path) else {
                return Vec::new();
            };
            let Some(class) = crate::decl_provider::navigate_class_item(tree, &loc) else {
                return Vec::new();
            };
            class
                .members
                .iter()
                .filter_map(|m| match m {
                    vlie_item_tree::item_tree::MemberItem::Nested(c) => {
                        c.name.as_ref().map(|n| SmolStr::new(n.as_str()))
                    }
                    _ => None,
                })
                .collect()
        }
        DeclOrigin::Bytecode => {
            let Some(cp) = db.classpath() else {
                return Vec::new();
            };
            let mut prefix = fqn.class_path.join("$");
            prefix.push('$');
            let base_binary = binary_name(&fqn);
            let mut names: Vec<_> = vlie_library_index::classpath_class_index(db, cp)
                .classes_in_package(&fqn.package)
                .into_iter()
                .filter_map(|simple| {
                    let rest = simple.strip_prefix(&prefix)?;
                    if !bytecode_member_exists(db, view, &base_binary, rest) {
                        return None;
                    }
                    Some(SmolStr::new(rest))
                })
                .collect();
            // javac also enters members named by the enclosing class file
            // even when a classpath entry does not supply their bytecode.
            if !view.is_kotlin_reader()
                && let Some(stub) = class_copy_in(db, view, parent)
                    .and_then(|copy| bytecode_class_stub(db, copy.jar_index, &copy.class_path))
            {
                names.extend(stub.member_classes.iter().cloned());
            }
            names
        }
        _ => Vec::new(),
    };
    names.sort_unstable();
    names.dedup();
    names
}

/// The class that declares the member type `tid`, the inverse of
/// [`declared_nested_type_id`]: `p.Outer` for `p.Outer.Inner`, read from the
/// same file for a source class and the same JAR for a class file. `None`
/// for a top-level type.
pub fn enclosing_class_type_id<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<TypeId<'db>> {
    enclosing_class_type_id_in(db, ClassViewKey::POOL, tid)
}

/// [`enclosing_class_type_id`] as the view `view` sees the classpath: a
/// bytecode enclosing class resolves only when an archive `view` reads holds
/// it.
pub fn enclosing_class_type_id_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let fqn = tid.fqn(db);
    let (_, enclosing_path) = fqn.class_path.split_last()?;
    if enclosing_path.is_empty() {
        return None;
    }
    let enclosing = FqName::new(fqn.package, enclosing_path.into());
    match tid.origin(db) {
        DeclOrigin::Source(file_id) => {
            Some(TypeId::new(db, DeclOrigin::Source(file_id), enclosing))
        }
        DeclOrigin::Bytecode => {
            let name = fqn.class_path.last()?;
            let binary = binary_name(&enclosing);
            if !bytecode_member_exists(db, view, &binary, name) {
                return None;
            }
            class_copy_named(db, view, &binary)?;
            Some(TypeId::new(db, DeclOrigin::Bytecode, enclosing))
        }
        _ => None,
    }
}

/// The class whose instance encloses every instance of the inner class
/// `tid` (JLS 8.1.3): its [`enclosing_class_type_id`] when `tid` is an inner
/// class, and `None` for any other type.
pub fn enclosing_instance_class<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<TypeId<'db>> {
    enclosing_instance_class_in(db, ClassViewKey::POOL, tid)
}

/// [`enclosing_instance_class`] reading `tid`'s declaration and enclosing
/// class from the copy `view` selects.
pub fn enclosing_instance_class_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    if matches!(tid.origin(db), DeclOrigin::Bytecode) && class_copy_in(db, view, tid).is_none() {
        return None;
    }
    if !type_decl_in(db, view, tid).is_inner_class(db) {
        return None;
    }
    enclosing_class_type_id_in(db, view, tid)
}

/// The companion object `tid` declares, as a `TypeId`.
///
/// Kotlin makes a companion's members reachable through the *containing
/// class's* name (`Result.success(x)` means `Result.Companion.success(x)`),
/// but the members themselves live on the companion type, never on the class:
/// on the JVM they are `Outer$Companion` members, and an `@InlineOnly` one
/// (`kotlin.Result.Companion.success`) is emitted `private` there, so nothing
/// about it appears on `Outer` at all. Every lookup that follows a bare class
/// name therefore has to hop here first.
///
/// Uniform across origins: the companion's simple name comes from the
/// declaration itself (the item tree for source, `@Metadata`'s
/// `companion_object_name` for bytecode), and the type is then the ordinary
/// nested type under that name. `None` when the declaration has no companion.
pub fn companion_type_id<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<TypeId<'db>> {
    companion_type_id_in(db, ClassViewKey::POOL, tid)
}

/// [`companion_type_id`] reading `tid`'s declaration and nested companion
/// class from the copy `view` selects.
pub fn companion_type_id_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    if matches!(tid.origin(db), DeclOrigin::Bytecode) && class_copy_in(db, view, tid).is_none() {
        return None;
    }
    let name = type_decl_in(db, view, tid).companion_object_name(db)?;
    declared_nested_type_id_in(db, view, tid, name.as_str())
}
