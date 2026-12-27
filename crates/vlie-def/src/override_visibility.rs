// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The visibility of a Kotlin override that writes none (ADR-0696).
//!
//! Kotlin gives an override without a visibility modifier the visibility of
//! the member it overrides, and kotlinc writes that into the class file, so
//! Java reads `override fun f()` over a `protected open fun f()` as
//! `protected`. The member overridden is one of the same name, erased
//! parameters and `suspend`, never a `private` or `static` one. The walk
//! reads the supertypes in the declared view, each Kotlin class's own item
//! tree, never another file's projection, so a projection never depends on
//! another.

mod signature;

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};
use vlie_stubs::kotlin_model::{
    KotlinMemberInfo, KotlinType, KotlinTypeParameter, KotlinValueParameter,
};

use crate::decl_provider::{MemberDecl, MemberDeclKind, TypeDecl};
use crate::item_tree::{
    FunctionItem, ItemTree, MemberItem, Modifiers, Name, ParamItem, PropertyItem, TypeParam,
    TypeRef, Visibility,
};
use crate::{ClassViewKey, DeclarationNodeTable, ItemLoc};
use signature::{Binding, Erased, Fit, Scope};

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

impl<'a> Overriding<'a> {
    pub(crate) fn of_function(f: &'a FunctionItem) -> Self {
        Self {
            name: f.name.as_str(),
            kind: OverrideKind::Function,
            receiver: f.receiver_type.as_ref(),
            context_params: &f.context_params,
            params: &f.params,
            type_params: &f.type_params,
            is_suspend: f.modifiers.contains(Modifiers::SUSPEND),
        }
    }

    pub(crate) fn of_property(p: &'a PropertyItem) -> Self {
        Self {
            name: p.name.as_str(),
            kind: OverrideKind::Property,
            receiver: p.receiver_type.as_ref(),
            context_params: &p.context_params,
            params: &[],
            type_params: &p.type_params,
            is_suspend: false,
        }
    }
}

/// The independently inherited visibility of the member and its setter.
#[derive(Copy, Clone, Debug)]
pub(crate) struct VisibilityPair {
    pub(crate) member: Visibility,
    pub(crate) setter: Option<Visibility>,
}

/// The declared member and setter visibilities inherited by `overriding`.
///
/// The JVM visibility of `overriding`, a member of the class at `class` of
/// `file`'s `tree` that writes none: that of [`widest_overridden`], with
/// `internal` read as `public`, as kotlinc writes it.
///
/// Projection needs the declared visibility intact to compute the JVM name
/// before that conversion. A property's setter inherits independently,
/// including when the property itself states a visibility.
pub(crate) fn inherited_visibility(
    db: &dyn Db,
    file: FileId,
    tree: &ItemTree,
    class: &ItemLoc,
    overriding: &Overriding<'_>,
) -> VisibilityPair {
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        crate::compute_fqn(file, tree, class),
    );
    widest_overridden(db, file, tree, owner, overriding)
}

/// The Kotlin visibility of `declaration`, an override that writes none, in
/// the source class `owner`: that of `widest_overridden`, and `public` when
/// the class doesn't declare such a member.
pub fn overridden_visibility(
    db: &dyn Db,
    owner: TypeId<'_>,
    declaration: &SyntaxNode,
) -> Visibility {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return Visibility::Public;
    };
    let Some(source) = db.lookup_file(file) else {
        return Visibility::Public;
    };
    let tree = crate::queries::item_tree(db, source);
    let Some(class) = crate::class_item_for_fqn(tree, &owner.fqn(db)) else {
        return Visibility::Public;
    };
    let Some(root) = declaration.ancestors().last() else {
        return Visibility::Public;
    };
    let declarations = DeclarationNodeTable::new(&root, source.language(db));
    let overriding = class.members.iter().find_map(|member| {
        let (id, overriding) = match member {
            MemberItem::Method(f) => (f.ast_id, Overriding::of_function(f)),
            MemberItem::Property(p) => (p.ast_id, Overriding::of_property(p)),
            _ => return None,
        };
        (declarations.get(id) == Some(declaration)).then_some(overriding)
    });
    overriding.map_or(Visibility::Public, |overriding| {
        widest_overridden(db, file, tree, owner, &overriding).member
    })
}

/// The widest visibility of the members `overriding`, a member of `owner`,
/// overrides, each the nearest one on its supertype path that writes a
/// visibility, and `public` when no supertype declares one.
/// The setter is resolved independently and is absent when no matching
/// setter is found.
fn widest_overridden(
    db: &dyn Db,
    file: FileId,
    tree: &ItemTree,
    owner: TypeId<'_>,
    overriding: &Overriding<'_>,
) -> VisibilityPair {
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
    // As the JVM orders them: context parameters, receiver, value parameters.
    let wanted: Vec<Option<Erased>> = member_scope
        .params(overriding.context_params)
        .into_iter()
        .chain(overriding.receiver.map(|r| member_scope.erase(r)))
        .chain(member_scope.params(overriding.params))
        .collect();

    let mut seen = FxHashSet::default();
    let mut stack = Vec::new();
    let pending = PendingVisibility {
        member: true,
        setter: overriding.kind == OverrideKind::Property,
    };
    push_supertypes(db, key, &owner_decl, &class_bindings, pending, &mut stack);
    let mut widest: Option<Visibility> = None;
    let mut widest_setter: Option<Visibility> = None;
    while let Some(Supertype {
        tid,
        arguments,
        mut pending,
    }) = stack.pop()
    {
        if !seen.insert((tid, pending)) {
            continue;
        }
        let decl = crate::type_decl_in(db, key, tid);
        let type_params = decl.type_params(db);
        // A raw supertype leaves its variables to their bounds, which the
        // supertype's own file writes.
        let declared = Written::of(db, key, tid)
            .scope(db, &[])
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
            Some(member) => {
                let inherits_member = member.modifiers.contains(Modifiers::INHERITED_VISIBILITY);
                if pending.member && !inherits_member {
                    keep_widest(&mut widest, member.visibility);
                    pending.member = false;
                }
                // A property's getter and setter may inherit independently. Even
                // after its written visibility stops the member walk, an override
                // with an implicit setter must find the overridden setter.
                if pending.setter {
                    match member.kind {
                        MemberDeclKind::Property { is_var: true, .. } => {
                            let setter = member.setter_visibility.or_else(|| {
                                (!inherits_member
                                    && !member.modifiers.contains(Modifiers::OVERRIDE))
                                .then_some(member.visibility)
                            });
                            if let Some(setter) = setter {
                                keep_widest(&mut widest_setter, setter);
                                pending.setter = false;
                            }
                        }
                        _ => pending.setter = false,
                    }
                }
                if pending.member || pending.setter {
                    push_supertypes(db, key, &decl, &bindings, pending, &mut stack);
                }
            }
            None => push_supertypes(db, key, &decl, &bindings, pending, &mut stack),
        }
    }
    VisibilityPair {
        member: widest.unwrap_or(Visibility::Public),
        setter: widest_setter,
    }
}

/// Which visibilities remain unsettled on a supertype path. The cycle guard
/// distinguishes paths that still need the member from those needing only
/// its setter.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct PendingVisibility {
    member: bool,
    setter: bool,
}

/// A supertype still to read, with the erasure of each type argument given
/// to it and the visibilities that remain to be inherited.
struct Supertype<'db> {
    tid: TypeId<'db>,
    arguments: Arc<[Option<Erased>]>,
    pending: PendingVisibility,
}

fn push_supertypes<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    decl: &TypeDecl,
    bindings: &[Binding],
    pending: PendingVisibility,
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
        stack.push(Supertype {
            tid: crate::canonical_in_view(db, key, supertype),
            arguments,
            pending,
        });
    }
}

fn keep_widest(widest: &mut Option<Visibility>, visibility: Visibility) {
    if widest.is_none_or(|w| width(visibility) > width(w)) {
        *widest = Some(visibility);
    }
}

fn width(visibility: Visibility) -> u8 {
    match visibility {
        Visibility::Public => 4,
        Visibility::Internal => 3,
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
    /// that is neither `private` nor `static`, is `suspend` as it is and
    /// takes its parameters, a primitive one before its wrapper.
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
                    .filter(|m| {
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
                            && m.modifiers.contains(Modifiers::SUSPEND)
                                == self.overriding.is_suspend
                    })
                    .filter_map(|m| Some((self.fit(m)?, m)))
                    .min_by_key(|(fit, _)| *fit)
                    .map(|(_, m)| m.clone())
            })
    }

    /// How `member` takes the override's parameters.
    fn fit(&self, member: &MemberDecl) -> Option<Fit> {
        match self.tid.origin(self.db) {
            DeclOrigin::Source(_) => self.source_parameters(member.member_index),
            _ => self.binary_parameters(member.member_index),
        }
    }

    /// Whether a member with `context` context parameters, and a receiver or
    /// none, has the override's shape: an extension never overrides a member,
    /// nor a member an extension.
    fn same_shape(&self, context: usize, receiver: bool) -> bool {
        context == self.overriding.context_params.len()
            && receiver == self.overriding.receiver.is_some()
    }

    fn source_parameters(&self, index: u32) -> Option<Fit> {
        let written = Written::of(self.db, self.key, self.tid);
        let member = crate::class_item_for_fqn(written.tree?, &self.tid.fqn(self.db))?
            .members
            .get(index as usize)?;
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
            _ => return None,
        };
        if !self.same_shape(context_params.len(), receiver.is_some()) {
            return None;
        }
        let scope = written.scope(self.db, self.bindings);
        let bindings = scope.bindings_of(&signature::item_params(type_params));
        let scope = Scope {
            bindings: &bindings,
            ..scope
        };
        let theirs: Vec<Option<Erased>> = scope
            .params(context_params)
            .into_iter()
            .chain(receiver.map(|r| scope.erase(r)))
            .chain(scope.params(params))
            .collect();
        signature::same_parameters(self.wanted, &theirs)
    }

    /// A compiled Kotlin member as its metadata declares it, which keeps
    /// what the class file's descriptor loses; a Java one by its descriptor.
    fn binary_parameters(&self, index: u32) -> Option<Fit> {
        match self.decl.kotlin_member(index) {
            Some(KotlinMemberInfo::Function(f)) => self.metadata_parameters(
                &f.context_receivers,
                &f.context_parameters,
                f.receiver.as_ref(),
                &f.value_parameters,
                &f.type_parameters,
            ),
            Some(KotlinMemberInfo::Property(p)) => self.metadata_parameters(
                &p.context_receivers,
                &p.context_parameters,
                p.receiver.as_ref(),
                &[],
                &p.type_parameters,
            ),
            // The property itself is the candidate, not its accessor.
            Some(KotlinMemberInfo::PropertyPart { .. }) => None,
            _ => self.java_parameters(index),
        }
    }

    fn metadata_parameters(
        &self,
        context_receivers: &[KotlinType],
        context_params: &[KotlinValueParameter],
        receiver: Option<&KotlinType>,
        params: &[KotlinValueParameter],
        type_params: &[KotlinTypeParameter],
    ) -> Option<Fit> {
        let context = context_receivers.len() + context_params.len();
        if !self.same_shape(context, receiver.is_some()) {
            return None;
        }
        let scope = Scope {
            db: self.db,
            source: None,
            kotlin: true,
            bindings: self.bindings,
        };
        let bounds: Vec<(&str, Vec<TypeRef>)> = type_params
            .iter()
            .map(|p| {
                let bounds = p
                    .upper_bounds
                    .iter()
                    .map(crate::decl_provider::declared_kotlin_type);
                (p.name.as_str(), bounds.collect())
            })
            .collect();
        let declared: Vec<signature::Declared<'_>> = bounds
            .iter()
            .map(|(name, bounds)| (*name, bounds.as_slice()))
            .collect();
        let bindings = scope.bindings_of(&declared);
        let scope = Scope {
            bindings: &bindings,
            ..scope
        };
        let theirs: Vec<Option<Erased>> = context_receivers
            .iter()
            .chain(context_params.iter().map(|p| &p.ty))
            .chain(receiver)
            .chain(params.iter().map(|p| &p.ty))
            .map(|ty| scope.erase(&crate::decl_provider::declared_kotlin_type(ty)))
            .collect();
        signature::same_parameters(self.wanted, &theirs)
    }

    fn java_parameters(&self, index: u32) -> Option<Fit> {
        if !self.same_shape(0, false) {
            return None;
        }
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
        let theirs: Vec<Option<Erased>> = self
            .decl
            .member_param_type_refs(self.db, index)
            .iter()
            .map(|t| scope.erase(t))
            .collect();
        signature::same_parameters(self.wanted, &theirs)
    }
}

/// How the file declaring a supertype writes its types.
struct Written<'db> {
    file: Option<FileId>,
    /// The declaring file's tree; `None` for a class file.
    tree: Option<&'db ItemTree>,
    kotlin: bool,
}

impl<'db> Written<'db> {
    fn of(db: &'db dyn Db, key: ClassViewKey<'db>, tid: TypeId<'db>) -> Self {
        let source = match tid.origin(db) {
            DeclOrigin::Source(file) => db.lookup_file(file).map(|source| (file, source)),
            _ => None,
        };
        Self {
            file: source.map(|(file, _)| file),
            tree: source.map(|(_, source)| &**crate::declarations_in(db, key, source)),
            kotlin: source.is_some_and(|(_, source)| {
                matches!(
                    source.language(db),
                    vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
                )
            }),
        }
    }

    fn scope<'a>(&'a self, db: &'a dyn Db, bindings: &'a [Binding]) -> Scope<'a> {
        Scope {
            db,
            source: self.file.zip(self.tree.map(|tree| &*tree.imports)),
            kotlin: self.kotlin,
            bindings,
        }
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
    use std::sync::Arc;

    use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

    use crate::item_tree::{Item, MemberItem, Visibility};

    /// The projected visibility of each method of `Impl` in `kotlin`, with
    /// `java` beside it.
    fn projected(kotlin: &str, java: &str) -> Vec<(String, Visibility)> {
        projected_over(&[java], &[], kotlin, &[])
    }

    /// [`projected`] with several Java and further Kotlin files, and the
    /// fixture jars `jars` on the classpath.
    fn projected_over(
        java: &[&str],
        others: &[&str],
        kotlin: &str,
        jars: &[&str],
    ) -> Vec<(String, Visibility)> {
        let mut db = TestDb::new();
        for source in java {
            db.add_java(source);
        }
        for source in others {
            db.add_kotlin(source);
        }
        let (file, _) = db.add_kotlin(kotlin);
        db.seal_workspace();
        let jars: Vec<JarEntry> = jars
            .iter()
            .map(|name| {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../vlie-stubs/tests/fixtures")
                    .join(name);
                let hash = *vlie_common::ContentHash::of_archive(&path)
                    .unwrap()
                    .as_bytes();
                JarEntry::new(path, hash)
            })
            .collect();
        let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
        db.db_mut().set_classpath(classpath);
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

    /// Overrides of `lib.overrides`, each of a `protected` member declared
    /// after a `public` one of its name.
    const OVERRIDES: &str = r#"
        import lib.overrides.Base
        import lib.overrides.Cell
        class Impl : Base() {
            override fun boxed(x: Int?) {}
            override fun primitive(x: Int) {}
            override suspend fun load(x: Int) {}
            override val label: String = ""
            context(a: String)
            override fun Int.mix(b: Long) {}
            override fun fill(x: Array<*>) {}
            override fun drain(x: Array<in String>) {}
            override fun on(action: (String) -> Unit) {}
        }
        class Numbers : Cell<Int>() {
            override fun set(x: Int) {}
        }
    "#;

    fn assert_all_protected(visibility: &[(String, Visibility)], count: usize) {
        for (name, found) in visibility {
            assert_eq!(*found, Visibility::Protected, "{name}");
        }
        assert_eq!(visibility.len(), count, "{visibility:?}");
    }

    #[test]
    fn a_source_overload_is_told_apart_by_its_jvm_shape() {
        let base = include_str!("../../vlie-stubs/tests/fixtures/kotlin-overrides/Overrides.kt");
        let visibility = projected_over(&[], &[base], OVERRIDES, &[]);
        assert_all_protected(&visibility, 8);
        let numbers = OVERRIDES.replace("class Impl", "class Other");
        let numbers = numbers.replace("class Numbers", "class Impl");
        assert_all_protected(&projected_over(&[], &[base], &numbers, &[]), 1);
    }

    #[test]
    fn a_compiled_overload_is_told_apart_by_its_metadata() {
        let jars = ["stdlib-slice.jar", "kotlin-overrides.jar"];
        let visibility = projected_over(&[], &[], OVERRIDES, &jars);
        assert_all_protected(&visibility, 8);
        let numbers = OVERRIDES.replace("class Impl", "class Other");
        let numbers = numbers.replace("class Numbers", "class Impl");
        assert_all_protected(&projected_over(&[], &[], &numbers, &jars), 1);
    }

    #[test]
    fn suspend_context_and_extension_members_keep_to_their_own() {
        let visibility = projected(
            r#"
            abstract class Base {
                open suspend fun run(x: Int) {}
                protected open fun run(x: Long) {}
                open fun String.ext() {}
                protected open fun ext(x: String) {}
                context(a: Long) open fun tie(b: Int) {}
                protected open fun tie(a: Long, b: Int) {}
                open suspend fun stop() {}
                protected open fun halt() {}
            }
            class Impl : Base() {
                override fun run(x: Long) {}
                override fun ext(x: String) {}
                override fun tie(a: Long, b: Int) {}
                override fun halt() {}
                override fun stop() {}
            }
            "#,
            "class Unused {}",
        );
        let (stop, others) = visibility.split_last().unwrap();
        // Only a `suspend` member is overridden by one, so this overrides none.
        assert_eq!(*stop, ("stop".to_owned(), Visibility::Public));
        assert_all_protected(others, 4);
    }

    #[test]
    fn a_java_parameter_is_read_as_kotlin_sees_it() {
        let java = [
            "package p; import java.util.List; public class Parent {
                public void exact(Integer x) {}
                protected void exact(int x) {}
                protected void boxed(Integer x) {}
                public void call(Object x) {}
                protected void call(kotlin.jvm.functions.Function1<String, Object> f) {}
            }",
            "package p; public class Mid extends Bounded {}",
        ];
        let bounded = "package p
            abstract class Bounded<T : CharSequence> {
                open fun take(x: Any) {}
                protected open fun take(x: T) {}
            }";
        let visibility = projected_over(
            &java,
            &[bounded],
            r#"
            class Impl : p.Parent() {
                override fun exact(x: Int) {}
                override fun boxed(x: Int) {}
                override fun call(f: (String) -> Any) {}
            }
            "#,
            &[],
        );
        assert_all_protected(&visibility, 3);
        let raw = projected_over(
            &java,
            &[bounded],
            "class Impl : p.Mid() { override fun take(x: CharSequence) {} }",
            &[],
        );
        assert_all_protected(&raw, 1);
    }

    #[test]
    fn a_static_member_of_the_same_signature_is_passed_over() {
        let visibility = projected_over(
            &["package p; public interface Statics { static void go(String x) {} }"],
            &[],
            r#"
            abstract class Base { protected open fun go(x: String) {} }
            class Impl : Base(), p.Statics { override fun go(x: String) {} }
            "#,
            &[],
        );
        assert_eq!(visibility, named(&[("go", Visibility::Protected)]));
    }
}
