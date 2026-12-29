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

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};
use vlie_stubs::kotlin_model::{
    KotlinMemberInfo, KotlinType, KotlinTypeParameter, KotlinValueParameter,
};

use crate::decl_provider::{MemberDecl, MemberDeclKind, TypeDecl};
use crate::declaration_resolver::supertypes_in;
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

/// Maps source override declarations to their owning class's member index.
/// Build once per CST consumer; the syntax nodes never enter a Salsa query
/// result. This avoids walking the complete declaration tree for each member.
pub struct OverrideVisibilityIndex {
    file: FileId,
    members: FxHashMap<SyntaxNode, (Arc<ItemLoc>, usize)>,
}

impl OverrideVisibilityIndex {
    /// Index the file's source Kotlin class members using collector AST IDs.
    pub fn new(db: &dyn Db, source: SourceFile, root: &SyntaxNode) -> Self {
        let declarations = DeclarationNodeTable::new(root, source.language(db));
        let tree = crate::queries::item_tree(db, source);
        let mut classes: Vec<_> = tree
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                crate::Item::Class(class) => Some((
                    class.as_ref(),
                    ItemLoc::top_level(u32::try_from(index).ok()?),
                )),
                _ => None,
            })
            .collect();
        let mut members = FxHashMap::default();
        while let Some((class, loc)) = classes.pop() {
            let loc = Arc::new(loc);
            for (index, member) in class.members.iter().enumerate() {
                if member.is_generated() {
                    continue;
                }
                let id = match member {
                    MemberItem::Method(f) => f.ast_id,
                    MemberItem::Property(p) => p.ast_id,
                    MemberItem::Nested(nested) => {
                        if let Ok(index) = u32::try_from(index) {
                            classes.push((nested.as_ref(), loc.as_ref().clone().nested(index)));
                        }
                        continue;
                    }
                    _ => continue,
                };
                if let Some(node) = declarations.get(id) {
                    members.insert(node.clone(), (loc.clone(), index));
                }
            }
        }
        Self {
            file: source.file_id(db),
            members,
        }
    }

    /// The Kotlin visibility of an override that writes none.
    /// An absent or recovered declaration defaults to public.
    pub fn visibility(&self, db: &dyn Db, declaration: &SyntaxNode) -> Visibility {
        let Some((loc, index)) = self.members.get(declaration) else {
            return Visibility::Public;
        };
        let Some(source) = db.lookup_file(self.file) else {
            return Visibility::Public;
        };
        let tree = crate::queries::item_tree(db, source);
        let Some(class) = crate::navigate_class_item(tree, loc) else {
            return Visibility::Public;
        };
        let overriding = match class.members.get(*index) {
            Some(MemberItem::Method(f)) => Overriding::of_function(f),
            Some(MemberItem::Property(p)) => Overriding::of_property(p),
            _ => return Visibility::Public,
        };
        inherited_visibility(db, self.file, tree, loc, &overriding).member
    }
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
    push_supertypes(
        db,
        key,
        owner,
        &owner_decl,
        &class_bindings,
        pending,
        &mut stack,
    );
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
                    push_supertypes(db, key, tid, &decl, &bindings, pending, &mut stack);
                }
            }
            None => push_supertypes(db, key, tid, &decl, &bindings, pending, &mut stack),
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

/// Push the direct supertypes of `class`, whose declaration is `decl`, as
/// `key` reads them.
fn push_supertypes<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    class: TypeId<'db>,
    decl: &TypeDecl,
    bindings: &[Binding],
    pending: PendingVisibility,
    stack: &mut Vec<Supertype<'db>>,
) {
    for supertype in supertypes_in(db, key, class).iter() {
        let arguments = decl
            .supertype_type_args(db, supertype)
            .iter()
            .map(|arg| signature::argument(db, arg, bindings))
            .collect();
        stack.push(Supertype {
            tid: supertype,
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
