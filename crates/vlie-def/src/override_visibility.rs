// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The visibility of a Kotlin override that writes none (ADR-0696).
//!
//! Kotlin gives an override without a visibility modifier the visibility of
//! the member it overrides, and kotlinc writes that into the class file, so
//! Java reads `override fun f()` over a `protected open fun f()` as
//! `protected`. The walk reads the supertypes in the declared view, each
//! Kotlin class's own item tree, never another file's projection, so a
//! projection never depends on another.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::decl_provider::MemberDeclKind;
use crate::item_tree::{ItemTree, Modifiers, Visibility};
use crate::{ClassViewKey, ItemLoc};

/// What an override is: a function, which a supertype declares under its
/// name, or a property, which a Java or class-file supertype declares as its
/// getter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum OverrideKind {
    Function,
    Property,
}

/// The JVM visibility of the member named `name` that the class at `class`
/// of `file`'s `tree` overrides without writing a visibility: the first
/// member of the name its supertypes declare with a written visibility,
/// `internal` read as `public`, as kotlinc writes it, and `public` when no
/// supertype declares one.
pub(crate) fn inherited_visibility(
    db: &dyn Db,
    file: FileId,
    tree: &ItemTree,
    class: &ItemLoc,
    name: &str,
    kind: OverrideKind,
) -> Visibility {
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        crate::compute_fqn(file, tree, class),
    );
    let key = ClassViewKey::of_file(db, file).declared();
    let getter = getter_name(name);
    let supertypes = |tid: TypeId<'_>| -> Vec<TypeId<'_>> {
        let decl = crate::type_decl_in(db, key, tid);
        decl.superclass(db)
            .into_iter()
            .chain(decl.interfaces(db).iter().copied())
            .collect()
    };
    let mut seen: FxHashSet<TypeId<'_>> = FxHashSet::default();
    let mut stack = supertypes(owner);
    while let Some(tid) = stack.pop() {
        if !seen.insert(tid) {
            continue;
        }
        let decl = crate::type_decl_in(db, key, tid);
        let members = decl.members(db);
        let found = members.iter().find(|m| match (&m.kind, kind) {
            (MemberDeclKind::Method { .. }, OverrideKind::Function) => m.name.as_str() == name,
            (MemberDeclKind::Property { .. }, OverrideKind::Property) => m.name.as_str() == name,
            (MemberDeclKind::Method { .. }, OverrideKind::Property) => m.name.as_str() == getter,
            _ => false,
        });
        match found {
            Some(member) if !member.modifiers.contains(Modifiers::INHERITED_VISIBILITY) => {
                return match member.visibility {
                    Visibility::Internal => Visibility::Public,
                    other => other,
                };
            }
            // An override that writes none either: its own overridden
            // member decides, further up.
            _ => stack.extend(supertypes(tid)),
        }
    }
    Visibility::Public
}

/// The getter Java names a Kotlin property `name` by: `isOpen` for `isOpen`,
/// `getTitle` for `title`.
fn getter_name(name: &str) -> String {
    let is_prefixed = name
        .strip_prefix("is")
        .and_then(|rest| rest.chars().next())
        .is_some_and(char::is_uppercase);
    if is_prefixed {
        return name.to_string();
    }
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => format!("get{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}
