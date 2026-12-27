// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The visibility of a Kotlin override that writes none (ADR-0696).
//!
//! Kotlin gives an override without a visibility modifier the visibility of
//! the member it overrides, and kotlinc writes that into the class file, so
//! Java reads `override fun f()` over a `protected open fun f()` as
//! `protected`. The member overridden is one of the same name and erased
//! parameters, never a `private` or `static` one. The walk reads the supertypes in the declared view, each
//! Kotlin class's own item tree, never another file's projection, so a
//! projection never depends on another.

mod signature;

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::decl_provider::{MemberDecl, MemberDeclKind, TypeDecl};
use crate::item_tree::{
    ItemTree, MemberItem, Modifiers, Name, ParamItem, TypeParam, TypeRef, Visibility,
};
use crate::{ClassViewKey, ItemLoc};
use signature::{Binding, Erased, Scope};

/// What an override is: a function, which a supertype declares under its
/// name, or a property, which a Java or class-file supertype declares as its
/// getter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum OverrideKind {
    Function,
    Property,
}

/// The Kotlin member that writes no visibility, as its source declares it. A
/// property's parameters are those of its getter.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Overriding<'a> {
    pub(crate) name: &'a str,
    pub(crate) kind: OverrideKind,
    pub(crate) receiver: Option<&'a TypeRef>,
    pub(crate) context_params: &'a [ParamItem],
    pub(crate) params: &'a [ParamItem],
    pub(crate) type_params: &'a [TypeParam],
    pub(crate) is_suspend: bool,
}

/// The JVM visibility of `overriding`, a member of the class at `class` of
/// `file`'s `tree` that writes none: the widest of the members it overrides,
/// each the nearest one on its supertype path that writes a visibility,
/// `internal` read as `public`, as kotlinc writes it, and `public` when no
/// supertype declares one.
pub(crate) fn inherited_visibility(
    db: &dyn Db,
    file: FileId,
    tree: &ItemTree,
    class: &ItemLoc,
    overriding: &Overriding<'_>,
) -> Visibility {
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        crate::compute_fqn(file, tree, class),
    );
    let key = ClassViewKey::of_file(db, file).declared();
    let owner_decl = crate::type_decl_in(db, key, owner);
    let scope = Scope {
        db,
        source: Some((file, &tree.imports)),
        kotlin: true,
        bindings: &[],
    };
    let type_params = owner_decl.type_params(db);
    let class_bindings = scope.bindings_of(&signature::decl_params(&type_params));
    let class_scope = Scope {
        bindings: &class_bindings,
        ..scope
    };
    let member_bindings = class_scope.bindings_of(&signature::item_params(overriding.type_params));
    let member_scope = Scope {
        bindings: &member_bindings,
        ..scope
    };
    let wanted: Vec<Option<Erased>> = overriding
        .receiver
        .map(|r| member_scope.erase(r))
        .into_iter()
        .chain(member_scope.params(overriding.context_params))
        .chain(member_scope.params(overriding.params))
        .collect();

    let mut seen: FxHashSet<TypeId<'_>> = FxHashSet::default();
    let mut stack = Vec::new();
    push_supertypes(db, key, &owner_decl, &class_bindings, &mut stack);
    let mut widest: Option<Visibility> = None;
    while let Some((tid, arguments)) = stack.pop() {
        if !seen.insert(tid) {
            continue;
        }
        let decl = crate::type_decl_in(db, key, tid);
        let type_params = decl.type_params(db);
        // A raw supertype leaves its variables to their bounds.
        let declared = Scope {
            db,
            source: None,
            kotlin: false,
            bindings: &[],
        }
        .bindings_of(&signature::decl_params(&type_params));
        let bindings: Vec<Binding> = declared
            .into_iter()
            .enumerate()
            .map(|(i, (name, bound))| match arguments.get(i) {
                Some(argument) => (name, argument.clone()),
                None => (name, bound),
            })
            .collect();
        let candidates = Candidates {
            db,
            key,
            tid,
            decl: &decl,
            bindings: &bindings,
            overriding,
            wanted: &wanted,
        };
        match candidates.overridden() {
            Some(member) if !member.modifiers.contains(Modifiers::INHERITED_VISIBILITY) => {
                let visibility = match member.visibility {
                    Visibility::Internal => Visibility::Public,
                    other => other,
                };
                if widest.is_none_or(|w| width(visibility) > width(w)) {
                    widest = Some(visibility);
                }
            }
            // An override that writes none either: its own overridden
            // member decides, further up.
            _ => push_supertypes(db, key, &decl, &bindings, &mut stack),
        }
    }
    widest.unwrap_or(Visibility::Public)
}

/// A supertype still to read, with the erasure of each type argument given
/// to it.
type Supertype<'db> = (TypeId<'db>, Arc<[Option<Erased>]>);

fn push_supertypes<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    decl: &TypeDecl,
    bindings: &[Binding],
    stack: &mut Vec<Supertype<'db>>,
) {
    let interfaces = decl.interfaces(db);
    let supertypes = decl
        .superclass(db)
        .into_iter()
        .chain(interfaces.iter().copied());
    for supertype in supertypes {
        let arguments = decl
            .supertype_type_args(db, supertype)
            .iter()
            .map(|arg| signature::argument(db, arg, bindings))
            .collect();
        stack.push((crate::canonical_in_view(db, key, supertype), arguments));
    }
}

fn width(visibility: Visibility) -> u8 {
    match visibility {
        Visibility::Public | Visibility::Internal => 3,
        Visibility::Protected => 2,
        Visibility::PackagePrivate => 1,
        Visibility::Private => 0,
    }
}

/// The members of one supertype that `overriding` may override.
struct Candidates<'a, 'db> {
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    tid: TypeId<'db>,
    decl: &'a TypeDecl,
    bindings: &'a [Binding],
    overriding: &'a Overriding<'a>,
    wanted: &'a [Option<Erased>],
}

impl Candidates<'_, '_> {
    /// The member the override overrides: one of its name, or its getter,
    /// that is neither `private` nor `static` and takes its parameters.
    fn overridden(&self) -> Option<MemberDecl> {
        let kind = self.overriding.kind;
        let name = self.overriding.name;
        let getter = (kind == OverrideKind::Property).then(|| getter_name(name));
        std::iter::once(name)
            .chain(getter.as_deref())
            .find_map(|wanted_name| {
                self.decl
                    .members_named_in(
                        self.db,
                        vlie_common::Language::Kotlin,
                        &Name::new(wanted_name),
                    )
                    .iter()
                    .find(|m| {
                        let shape = match (&m.kind, kind) {
                            (MemberDeclKind::Method { .. }, OverrideKind::Function) => true,
                            (MemberDeclKind::Property { .. }, OverrideKind::Property) => true,
                            (MemberDeclKind::Method { .. }, OverrideKind::Property) => {
                                wanted_name != name || getter.as_deref() == Some(name)
                            }
                            _ => false,
                        };
                        shape
                            && m.visibility != Visibility::Private
                            && !m.modifiers.contains(Modifiers::STATIC)
                            && self.takes_the_parameters(m)
                    })
                    .cloned()
            })
    }

    fn takes_the_parameters(&self, member: &MemberDecl) -> bool {
        match self.tid.origin(self.db) {
            DeclOrigin::Source(file) => self.source_parameters(file, member.member_index),
            _ => self.binary_parameters(member.member_index),
        }
    }

    fn source_parameters(&self, file: FileId, index: u32) -> bool {
        let Some(source) = self.db.lookup_file(file) else {
            return false;
        };
        let tree = crate::declarations_in(self.db, self.key, source);
        let Some(member) = crate::class_item_for_fqn(tree, &self.tid.fqn(self.db))
            .and_then(|class| class.members.get(index as usize))
        else {
            return false;
        };
        let (receiver, context_params, params, type_params) = match member {
            MemberItem::Method(f) => (
                f.receiver_type.as_ref(),
                &*f.context_params,
                &*f.params,
                &*f.type_params,
            ),
            MemberItem::Property(p) => (
                p.receiver_type.as_ref(),
                &*p.context_params,
                &[][..],
                &*p.type_params,
            ),
            _ => return false,
        };
        // An extension never overrides a member, nor a member an extension.
        if receiver.is_some() != self.overriding.receiver.is_some() {
            return false;
        }
        let scope = Scope {
            db: self.db,
            source: Some((file, &tree.imports)),
            kotlin: matches!(
                source.language(self.db),
                vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
            ),
            bindings: self.bindings,
        };
        let bindings = scope.bindings_of(&signature::item_params(type_params));
        let scope = Scope {
            bindings: &bindings,
            ..scope
        };
        let theirs: Vec<Option<Erased>> = receiver
            .map(|r| scope.erase(r))
            .into_iter()
            .chain(scope.params(context_params))
            .chain(scope.params(params))
            .collect();
        signature::same_parameters(self.wanted, &theirs)
    }

    /// A class file's parameters, which hold an extension's receiver and a
    /// `suspend` function's continuation.
    fn binary_parameters(&self, index: u32) -> bool {
        let scope = Scope {
            db: self.db,
            source: None,
            kotlin: false,
            bindings: self.bindings,
        };
        let generic = self.decl.member_generic_signature(self.db, index);
        let bindings = match &generic {
            Some((type_params, _)) => scope.bindings_of(&signature::decl_params(type_params)),
            None => self.bindings.to_vec(),
        };
        let scope = Scope {
            bindings: &bindings,
            ..scope
        };
        let mut types = self.decl.member_param_type_refs(self.db, index).into_vec();
        if self.overriding.is_suspend {
            types.pop();
        }
        let theirs: Vec<Option<Erased>> = types.iter().map(|t| scope.erase(t)).collect();
        signature::same_parameters(self.wanted, &theirs)
    }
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

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use crate::item_tree::{Item, MemberItem, Visibility};

    /// The projected visibility of each method of `Impl` in `kotlin`, with
    /// `java` beside it.
    fn projected(kotlin: &str, java: &str) -> Vec<(String, Visibility)> {
        let mut db = TestDb::new();
        db.add_java(java);
        let (file, _) = db.add_kotlin(kotlin);
        db.seal_workspace();
        let projection = crate::jvm_projection::jvm_projection(db.db(), file);
        projection
            .tree
            .items
            .iter()
            .find_map(|item| match item {
                Item::Class(class) if class.name.as_ref().is_some_and(|n| n.as_str() == "Impl") => {
                    Some(class)
                }
                _ => None,
            })
            .unwrap()
            .members
            .iter()
            .filter_map(|member| match member {
                MemberItem::Method(f) => Some((f.name.to_string(), f.visibility)),
                _ => None,
            })
            .collect()
    }

    fn named(members: &[(&str, Visibility)]) -> Vec<(String, Visibility)> {
        members
            .iter()
            .map(|(name, visibility)| ((*name).to_string(), *visibility))
            .collect()
    }

    #[test]
    fn a_private_or_static_member_is_not_overridden() {
        let visibility = projected(
            r#"
            abstract class Base : p.Parent() {
                private fun run(x: Int) {}
                open fun run() {}
                private val title: String = ""
                private fun getTitle(x: Int): String = ""
            }
            interface Titled { val title: String }
            class Impl : Base(), Titled {
                override fun run() {}
                override val title: String = ""
                override fun go(x: Int) {}
            }
            "#,
            "package p; public class Parent { static public void go(int x) {} }",
        );
        assert_eq!(
            visibility,
            named(&[
                ("run", Visibility::Public),
                ("getTitle", Visibility::Public),
                ("go", Visibility::Public),
            ])
        );
    }

    #[test]
    fn the_overload_with_the_same_erased_parameters_decides() {
        let visibility = projected(
            r#"
            import java.util.Date as Day
            abstract class Base<T> : p.Parent<String>() {
                open fun a(x: Int) {}
                protected open fun a(x: T) {}
                open fun b(x: List<T>) {}
                protected open fun b(x: Array<T>) {}
                open fun <R> c(x: R, y: Int) {}
                protected open fun <R : CharSequence> c(x: R) {}
                open fun d(x: Day) {}
                protected open fun d(x: java.sql.Date) {}
                open fun e(x: Int) {}
                protected open fun e(vararg x: Int) {}
                open fun String.f() {}
                protected open fun f(x: String) {}
            }
            class Impl : Base<Long>() {
                override fun a(x: Long) {}
                override fun b(x: Array<Long>) {}
                override fun <R : CharSequence> c(x: R) {}
                override fun d(x: java.sql.Date) {}
                override fun e(vararg x: Int) {}
                override fun f(x: String) {}
                override fun g(x: String, y: IntArray) {}
            }
            "#,
            "package p; public class Parent<E> {
                public void g(int x) {}
                protected void g(E x, int... y) {}
            }",
        );
        let names: Vec<_> = visibility.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        for (name, found) in names {
            assert_eq!(found, Visibility::Protected, "{name}");
        }
        assert_eq!(visibility.len(), 7);
    }

    #[test]
    fn the_widest_overridden_member_decides() {
        let visibility = projected(
            r#"
            abstract class Narrow { protected open fun both() {} }
            interface Wide { fun both() }
            class Impl : Narrow(), Wide { override fun both() {} }
            "#,
            "class Unused {}",
        );
        assert_eq!(visibility, named(&[("both", Visibility::Public)]));
    }
}
