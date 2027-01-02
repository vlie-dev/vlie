// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member-closure traversal over a type's supertype hierarchy.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_declaration_types::FieldScope as ClosureFieldScope;
use vlie_item_tree::Name;
use vlie_salsa::{Db, DeclOrigin, FileId, Language, TypeId};

use crate::types::ResolvedName;

use super::enclosing_types::member_name;
use super::is_kotlin_callable_available;
pub use super::member_shape::supertypes_of;
use super::member_shape::{
    MemberFlags, MemberShape, ParamKeys, Shape, Substitution, closure_member_flags,
    is_interface_type, member_signature, member_signature_by_index, reaches_supertype,
    supertype_edges_of,
};
use super::shared;
use super::visibility::visible_by_origin;

/// Visible [`ResolvedName::Member`] candidates named `name` declared on
/// `owner` or inherited across its transitive supertype closure, filtered by
/// access from `from_file`.
///
/// A member declared on `owner` shadows an inherited member of the same erased
/// signature (JLS 8.3, 6.4.1, 8.4.8.1), while differently-shaped overloads
/// from supertypes remain visible. Fields and methods occupy separate
/// namespaces (JLS 6.5.6.1), and Kotlin extension properties are tracked in a
/// third namespace so ordinary fields never hide inherited member extensions.
pub fn members_over_type_closure<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let mut found = members_over_type_closure_impl(db, owner, name, from_file, true);
    found.retain(|candidate| is_kotlin_callable_available(db, candidate, from_file));
    found
}

/// Like [`members_over_type_closure`], without filtering candidates by
/// visibility, for resolve-then-flag access diagnostics.
pub fn members_over_type_closure_any<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let mut found = members_over_type_closure_impl(db, owner, name, from_file, false);
    found.retain(|candidate| is_kotlin_callable_available(db, candidate, from_file));
    found
}

/// Whether a subtype of `owner` inherits `member`: every member except a
/// static method of an interface, which belongs to that interface alone
/// (JLS 8.4.8, 9.4.1).
pub fn is_inherited<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member: &vlie_declaration_types::MemberDecl,
) -> bool {
    !(matches!(
        member.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
    ) && member.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        && vlie_declaration_index::type_decl(db, owner)
            .kind(db)
            .is_interface_like())
}

/// Whether `subtype` inherits `member` declared on its supertype `owner`
/// (JLS 8.4.8, 9.2, 9.4.1): excludes static methods of an interface, and when
/// `subtype` is an interface (`Interface` or `AnnotationDecl`) excludes
/// non-`public` or `static` members of class supertypes.
pub fn is_inherited_by<'db>(
    db: &'db dyn Db,
    subtype: TypeId<'db>,
    owner: TypeId<'db>,
    member: &vlie_declaration_types::MemberDecl,
) -> bool {
    if !is_inherited(db, owner, member) {
        return false;
    }
    let subtype_is_interface = is_interface_type(db, subtype);
    if subtype_is_interface {
        let owner_is_interface = is_interface_type(db, owner);
        if !owner_is_interface
            && (member.visibility != vlie_item_tree::Visibility::Public
                || member.modifiers.contains(vlie_item_tree::Modifiers::STATIC))
        {
            return false;
        }
    }
    true
}

/// [`members_over_type_closure`], filtered by access only when
/// `enforce_visibility` is set.
pub fn members_over_type_closure_impl<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_over_type_closure_with_scope(
        db,
        owner,
        name,
        from_file,
        enforce_visibility,
        ParamKeys::Resolved,
        ClosureFieldScope::Any,
    )
}

/// Like [`members_over_type_closure_impl`], but excludes Java `static` fields
/// before shadowing so an instance receiver sees inherited instance fields
/// even when a subclass declares a same-named static field.
pub fn members_over_type_closure_instance<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_over_type_closure_with_scope(
        db,
        owner,
        name,
        from_file,
        enforce_visibility,
        ParamKeys::Resolved,
        ClosureFieldScope::InstanceOnly,
    )
}

/// [`members_over_type_closure_impl`] with the parameter keys `keys` names.
pub(crate) fn members_over_type_closure_keyed<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
    keys: ParamKeys,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_over_type_closure_with_scope(
        db,
        owner,
        name,
        from_file,
        enforce_visibility,
        keys,
        ClosureFieldScope::Any,
    )
}

fn members_over_type_closure_with_scope<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
    keys: ParamKeys,
    field_scope: ClosureFieldScope,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let key = MemberClosureKey::new(
        db,
        owner,
        SmolStr::new(name),
        from_file,
        enforce_visibility,
        keys,
        field_scope,
    );
    member_closure(db, key)
        .iter()
        .map(|m| ResolvedName::Member {
            owner: m.owner,
            member_index: m.member_index,
        })
        .collect()
}

/// A member a closure walk keeps: the type that declares it and its index
/// among that type's members.
#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ClosureMember<'db> {
    owner: TypeId<'db>,
    member_index: u32,
}

/// Inputs keying a memoized `member_closure` query.
#[salsa::interned(debug)]
struct MemberClosureKey<'db> {
    #[returns(clone)]
    owner: TypeId<'db>,
    #[returns(ref)]
    name: SmolStr,
    #[returns(clone)]
    from_file: FileId,
    #[returns(clone)]
    enforce_visibility: bool,
    #[returns(clone)]
    keys: ParamKeys,
    #[returns(clone)]
    field_scope: ClosureFieldScope,
}

/// Size `member_closure`'s LRU memo for `budget`.
pub(super) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(1024, 64) {
        member_closure::set_lru_capacity(db, cap);
    }
}

/// The members of a name over a type's supertype closure, memoized.
///
/// No query cycle runs through it: it reads declarations, supertypes, and for
/// [`ParamKeys::Resolved`] the declaring files' import maps, while import-map
/// construction calls it only with [`ParamKeys::Written`], which reads no
/// import map. It evaluates no constants, so cyclic field initializers pass
/// through it only as completed calls.
#[salsa::tracked(lru = 1024, returns(clone))]
fn member_closure<'db>(db: &'db dyn Db, key: MemberClosureKey<'db>) -> Arc<[ClosureMember<'db>]> {
    let owner = key.owner(db);
    let from_file = key.from_file(db);
    let source = db.lookup_file(from_file);
    let from_package = source
        .map(|sf| shared::package_to_string(&vlie_item_tree::queries::file_header(db, sf).package))
        .unwrap_or_default();
    let keys = match key.keys(db) {
        ParamKeys::Written if matches!(owner.origin(db), DeclOrigin::Bytecode) => {
            ParamKeys::ClassFile
        }
        keys => keys,
    };
    let ctx = ClosureContext {
        db,
        name: key.name(db).as_str(),
        owner_is_interface: is_interface_type(db, owner),
        from_file,
        from_package: from_package.as_str(),
        language: source.map_or(Language::Java, |sf| sf.language(db)),
        enforce_visibility: key.enforce_visibility(db),
        keys,
        field_scope: key.field_scope(db),
    };
    let mut state = ClosureState::default();
    let mut visited = FxHashMap::default();
    visited.insert((owner, None), false);
    let above = |below: &Visit<'db>, declares_field: bool| {
        let fields_hidden = below.fields_hidden || (ctx.enforce_visibility && declares_field);
        let delegated = if ctx.language.is_kotlin() {
            crate::hierarchy::delegated_interfaces(
                db,
                vlie_declaration_index::ClassViewKey::of_file(db, from_file),
                below.tid,
            )
        } else {
            Vec::new()
        };
        supertype_edges_of(db, from_file, below.tid, keys, &below.subst)
            .into_iter()
            .map(|(tid, subst)| Visit {
                tid,
                subst,
                fields_hidden,
                delegator: below
                    .delegator
                    .or_else(|| delegated.contains(&tid).then_some(below.tid)),
                package: package_of(db, tid)
                    .filter(|package| below.package.as_ref() == Some(package)),
            })
            .collect::<Vec<_>>()
    };
    let root = Visit {
        tid: owner,
        subst: Substitution::default(),
        fields_hidden: false,
        delegator: None,
        package: package_of(db, owner),
    };
    let (own, declares_field) = visible_members_of(&ctx, owner, &root.subst);
    state.keep_own_members(
        own,
        is_kotlin_declared(db, from_file, owner),
        ctx.language.is_kotlin(),
    );
    let mut frontier = above(&root, declares_field);
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for visit in frontier {
            if visit.tid == owner {
                continue;
            }
            let key = (visit.tid, visit.delegator);
            let fields_only = match visited.get(&key) {
                None => false,
                Some(true) if !visit.fields_hidden => true,
                Some(_) => continue,
            };
            visited.insert(key, visit.fields_hidden);
            let declares_field = state.keep_inherited_members(&ctx, &visit, fields_only);
            next.extend(above(&visit, declares_field));
        }
        state.end_level();
        frontier = next;
    }
    state.out.into_iter().flatten().collect()
}

/// A supertype on a path of the walk.
struct Visit<'db> {
    tid: TypeId<'db>,
    subst: Substitution<'db>,
    /// Whether a class below on the path declares a field of the name.
    fields_hidden: bool,
    /// The class implementing this interface path by delegation, if any.
    delegator: Option<TypeId<'db>>,
    /// The package of `tid` when every class below on the path is in it, as
    /// inheriting a package-private member takes (JLS 8.2).
    package: Option<SmolStr>,
}

/// The package a class is declared in, the one of its file for a local or an
/// anonymous class.
fn package_of(db: &dyn Db, tid: TypeId<'_>) -> Option<SmolStr> {
    match tid.origin(db) {
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let header = vlie_item_tree::queries::file_header(db, db.lookup_file(file)?);
            Some(shared::package_to_string(&header.package))
        }
        _ => Some(SmolStr::new(tid.fqn(db).package.as_str())),
    }
}

/// Whether Kotlin declares `tid`, so its parameter types are Kotlin's.
fn is_kotlin_declared(db: &dyn Db, from: FileId, tid: TypeId<'_>) -> bool {
    match tid.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => db
            .lookup_file(file)
            .is_some_and(|source| source.language(db).is_kotlin()),
        DeclOrigin::Bytecode => {
            let fqn = tid.fqn(db);
            fqn.package == "kotlin"
                || fqn.package.starts_with("kotlin.")
                || vlie_declaration_index::type_decl_from(db, from, tid).is_kotlin_class(db)
        }
        _ => false,
    }
}

struct ClosureContext<'a, 'db> {
    db: &'db dyn Db,
    name: &'a str,
    owner_is_interface: bool,
    from_file: FileId,
    from_package: &'a str,
    language: Language,
    enforce_visibility: bool,
    keys: ParamKeys,
    field_scope: ClosureFieldScope,
}

#[derive(Default)]
struct ClosureState<'db> {
    out: SmallVec<[Option<ClosureMember<'db>>; 1]>,
    claims: FxHashMap<(MemberNamespace, Shape, bool), ShapeClaim<'db>>,
    mixed: FxHashMap<(Vec<SmolStr>, bool), FxHashSet<Shape>>,
    /// The namespaces a class below the current level has a member in.
    seen_below: [bool; 3],
    /// The namespaces the current level added a member to.
    seen_in_level: [bool; 3],
}

impl<'db> ClosureState<'db> {
    fn keep_own_members(&mut self, own: VisibleMembers<'db>, kotlin: bool, mixed_language: bool) {
        for (ns, shape, member) in own {
            self.seen_below[ns.idx()] = true;
            if let Some(shape) = shape {
                if mixed_language && ns == MemberNamespace::Method {
                    self.mixed
                        .entry((shape.mixed_key(), kotlin))
                        .or_default()
                        .insert(shape.clone());
                }
                let claim = self.claims.entry((ns, shape, kotlin)).or_default();
                claim.own = true;
            }
            self.out.push(Some(member));
        }
    }

    fn end_level(&mut self) {
        for (below, level) in self.seen_below.iter_mut().zip(&mut self.seen_in_level) {
            *below |= std::mem::take(level);
        }
    }

    /// Keep the members of `visit` that the owner inherits and no kept one
    /// overrides or hides. Returns whether the supertype declares a field of
    /// the name.
    fn keep_inherited_members(
        &mut self,
        ctx: &ClosureContext<'_, 'db>,
        visit: &Visit<'db>,
        fields_only: bool,
    ) -> bool {
        let db = ctx.db;
        let tid = visit.tid;
        let tid_is_interface = is_interface_type(db, tid);
        let is_java = ctx.language == Language::Java;
        let (members, declares_field) = visible_members_of(ctx, tid, &visit.subst);
        for (ns, shape, member) in members {
            // A Java field hides the fields above it. It hides no Kotlin
            // property, which a Kotlin file reads on every path.
            let hidden_by_field = ns != MemberNamespace::Method
                && visit.fields_hidden
                && (is_java || (ns == MemberNamespace::Value && shape.is_none()));
            if hidden_by_field || (fields_only && ns == MemberNamespace::Method) {
                continue;
            }
            let flags = closure_member_flags(db, ctx.from_file, tid, member.member_index);
            if flags.is_some_and(|flags| !is_inherited_member(ctx, visit, tid_is_interface, flags))
            {
                continue;
            }
            match shape {
                Some(shape) => {
                    let kotlin = is_kotlin_declared(db, ctx.from_file, tid);
                    let delegated = visit.delegator.filter(|_| {
                        tid_is_interface
                            && flags.is_some_and(|(visibility, modifiers, _)| {
                                visibility == vlie_item_tree::Visibility::Public
                                    && !modifiers.contains(vlie_item_tree::Modifiers::FINAL)
                                    && !modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                                    && (kotlin
                                        || modifiers.contains(vlie_item_tree::Modifiers::ABSTRACT))
                            })
                    });
                    let declaration = Inherited {
                        member,
                        by_class: delegated.is_some() || !tid_is_interface,
                        by_concrete_class: delegated.is_some()
                            || !tid_is_interface
                                && flags.is_some_and(|(visibility, modifiers, _)| {
                                    visibility == vlie_item_tree::Visibility::Public
                                        && !modifiers.contains(vlie_item_tree::Modifiers::ABSTRACT)
                                        && !modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                                }),
                        kotlin,
                    };
                    self.keep_unless_overridden(
                        ctx,
                        delegated.unwrap_or(tid),
                        ns,
                        shape,
                        &declaration,
                    );
                }
                None => {
                    let shadowed =
                        if is_java && ctx.enforce_visibility && ns == MemberNamespace::Value {
                            self.out.iter().flatten().any(|kept| kept == &member)
                        } else {
                            self.seen_below[ns.idx()]
                        };
                    if !shadowed {
                        self.push(ns, member);
                    }
                }
            }
        }
        declares_field
    }

    fn push(&mut self, ns: MemberNamespace, member: ClosureMember<'db>) -> usize {
        self.seen_in_level[ns.idx()] = true;
        self.out.push(Some(member));
        self.out.len() - 1
    }

    /// Keep a member with a shape unless a kept one overrides it, in place of
    /// the kept ones it overrides (JLS 8.4.8, 9.4.1).
    ///
    /// The owner's own member overrides each of its shape, a class's method
    /// each of the classes above, and a concrete one of a class each of an
    /// interface, wherever the interface is. Beside these, a method overrides
    /// the methods of its own supertypes alone, so abstract methods of
    /// unrelated supertypes stay together.
    fn keep_unless_overridden(
        &mut self,
        ctx: &ClosureContext<'_, 'db>,
        tid: TypeId<'db>,
        ns: MemberNamespace,
        shape: Shape,
        declared: &Inherited<'db>,
    ) {
        let reaches = |sub, sup| reaches_supertype(ctx.db, ctx.from_file, sub, sup);
        let overridden = |claim: &ShapeClaim<'db>| {
            claim.own
                || claim.kept.iter().any(|kept| {
                    let class_wins = if declared.by_class {
                        kept.by_class
                    } else {
                        kept.by_concrete_class
                    };
                    let same = self.out.get(kept.position) == Some(&Some(declared.member));
                    if class_wins || same {
                        kept.owner == tid || !reaches(tid, kept.owner)
                    } else {
                        kept.owner != tid && reaches(kept.owner, tid)
                    }
                })
        };
        let mut keys = vec![
            (ns, shape.clone(), declared.kotlin),
            (ns, shape.clone(), !declared.kotlin),
        ];
        let mixed_language = ctx.language.is_kotlin() && ns == MemberNamespace::Method;
        if mixed_language
            && let Some(mixed) = self.mixed.get(&(shape.mixed_key(), !declared.kotlin))
        {
            keys.extend(
                mixed
                    .iter()
                    .filter(|claimed| {
                        *claimed != &shape
                            && if declared.kotlin {
                                shape.matches_java(claimed)
                            } else {
                                claimed.matches_java(&shape)
                            }
                    })
                    .map(|claimed| (ns, claimed.clone(), !declared.kotlin)),
            );
        }
        if keys
            .iter()
            .filter_map(|key| self.claims.get(key))
            .any(overridden)
        {
            return;
        }
        // A property of the name that has no shape, a Java field, hides it.
        if ns == MemberNamespace::Value
            && self.seen_below[ns.idx()]
            && !self
                .claims
                .contains_key(&(ns, shape.clone(), declared.kotlin))
            && !self
                .claims
                .contains_key(&(ns, shape.clone(), !declared.kotlin))
        {
            return;
        }
        let mut position = None;
        for key in keys {
            let Some(claim) = self.claims.get_mut(&key) else {
                continue;
            };
            claim.kept.retain(|kept| {
                let overrides = (declared.by_concrete_class && !kept.by_class)
                    || (kept.owner != tid && reaches(tid, kept.owner));
                if overrides && let Some(slot) = self.out.get_mut(kept.position) {
                    *slot = None;
                    position.get_or_insert(kept.position);
                }
                !overrides
            });
            if !claim.own && claim.kept.is_empty() {
                self.claims.remove(&key);
                if mixed_language {
                    let mixed_key = (key.1.mixed_key(), key.2);
                    if let Some(bucket) = self.mixed.get_mut(&mixed_key) {
                        bucket.remove(&key.1);
                        if bucket.is_empty() {
                            self.mixed.remove(&mixed_key);
                        }
                    }
                }
            }
        }
        if mixed_language {
            self.mixed
                .entry((shape.mixed_key(), declared.kotlin))
                .or_default()
                .insert(shape.clone());
        }
        let claim = self.claims.entry((ns, shape, declared.kotlin)).or_default();
        self.seen_in_level[ns.idx()] = true;
        let position = match position {
            Some(position) => position,
            None => {
                self.out.push(None);
                self.out.len() - 1
            }
        };
        if let Some(slot) = self.out.get_mut(position) {
            *slot = Some(declared.member);
        }
        claim.kept.push(Kept {
            position,
            owner: tid,
            by_class: declared.by_class,
            by_concrete_class: declared.by_concrete_class,
        });
    }
}

/// The inheritance conditions of a member's path from the receiving type
/// (JLS 8.2, 8.4.8, 9.2). Completion and individual name lookup use the
/// same decision.
pub struct InheritancePath {
    /// The language reading the member.
    pub language: Language,
    /// Whether the receiving type is an interface.
    pub root_is_interface: bool,
    /// Whether the member's declaring type is an interface.
    pub declaring_is_interface: bool,
    /// Whether every type along the path shares the declaring package.
    pub same_package: bool,
    /// Whether the lookup excludes inaccessible private members.
    pub enforce_visibility: bool,
}

impl InheritancePath {
    /// Whether a member with these declaration flags is inherited.
    pub fn allows(
        &self,
        visibility: vlie_item_tree::Visibility,
        modifiers: vlie_item_tree::Modifiers,
        is_method: bool,
    ) -> bool {
        use vlie_item_tree::Visibility;
        let is_static = modifiers.contains(vlie_item_tree::Modifiers::STATIC);
        let interface_static_method = is_method && is_static && self.declaring_is_interface;
        let non_public_object_member = self.root_is_interface
            && !self.declaring_is_interface
            && (visibility != Visibility::Public || is_static);
        let inaccessible = match visibility {
            Visibility::Private => self.enforce_visibility,
            // kotlinc reads a Java member by the package of the file alone.
            Visibility::PackagePrivate => {
                self.enforce_visibility && self.language == Language::Java && !self.same_package
            }
            _ => false,
        };
        !interface_static_method && !non_public_object_member && !inaccessible
    }
}

/// Classes reachable from `root` through paths staying in its package.
/// The individual member closure carries this fact along each path;
/// completion needs the set for all names.
pub fn same_package_supertypes<'db>(
    db: &'db dyn Db,
    from: FileId,
    root: TypeId<'db>,
) -> FxHashSet<TypeId<'db>> {
    let package = package_of(db, root);
    let mut pending = vec![root];
    let mut seen = FxHashSet::default();
    while let Some(class) = pending.pop() {
        if package.is_some() && package_of(db, class) == package && seen.insert(class) {
            pending.extend(supertypes_of(db, from, class));
        }
    }
    seen
}

/// Whether the owner inherits a member with `flags` that `visit` declares.
fn is_inherited_member(
    ctx: &ClosureContext<'_, '_>,
    visit: &Visit<'_>,
    tid_is_interface: bool,
    (visibility, modifiers, is_method): MemberFlags,
) -> bool {
    InheritancePath {
        language: ctx.language,
        root_is_interface: ctx.owner_is_interface,
        declaring_is_interface: tid_is_interface,
        same_package: visit.package.is_some(),
        enforce_visibility: ctx.enforce_visibility,
    }
    .allows(visibility, modifiers, is_method)
}

/// A member with a shape that a supertype declares.
struct Inherited<'db> {
    member: ClosureMember<'db>,
    by_class: bool,
    by_concrete_class: bool,
    kotlin: bool,
}

/// What a closure walk has claimed of one [`Shape`].
#[derive(Default)]
struct ShapeClaim<'db> {
    /// The owner of the closure declares it.
    own: bool,
    kept: SmallVec<[Kept<'db>; 1]>,
}

/// An inherited member in the answer.
struct Kept<'db> {
    position: usize,
    owner: TypeId<'db>,
    by_class: bool,
    by_concrete_class: bool,
}

/// The member namespaces a bare name can occupy (JLS 6.5.6.1 plus Kotlin
/// extension properties).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum MemberNamespace {
    Method,
    Value,
    ExtensionProperty,
}

impl MemberNamespace {
    fn idx(self) -> usize {
        match self {
            MemberNamespace::Method => 0,
            MemberNamespace::Value => 1,
            MemberNamespace::ExtensionProperty => 2,
        }
    }
}

/// Visible member candidates declared directly on a class, each with its
/// [`MemberShape`]. A property a Kotlin file reads has the empty shape, since
/// one overrides another by its name.
type VisibleMembers<'db> = SmallVec<[(MemberNamespace, MemberShape, ClosureMember<'db>); 1]>;

/// The visible members `owner` declares, and whether it declares a field of
/// the name the field scope allows, whatever its access (JLS 8.3).
fn visible_members_of<'db>(
    ctx: &ClosureContext<'_, 'db>,
    owner: TypeId<'db>,
    subst: &Substitution<'db>,
) -> (VisibleMembers<'db>, bool) {
    let db = ctx.db;
    let mut found = SmallVec::new();
    let mut declares_field = false;
    let property_shape = || ctx.language.is_kotlin().then(Shape::default);
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        for (i, m) in members.iter().enumerate() {
            let Ok(member_index) = u32::try_from(i) else {
                break;
            };
            if member_name(m) != Some(ctx.name) {
                continue;
            }
            let shape = || {
                member_signature_by_index(db, ctx.from_file, owner, member_index, ctx.keys, subst)
            };
            let (in_scope, ns, shape) = match m {
                vlie_item_tree::MemberItem::Method(_) => (true, MemberNamespace::Method, shape()),
                vlie_item_tree::MemberItem::Property(p) => {
                    let in_scope = ctx
                        .field_scope
                        .allows_property(vlie_declaration_types::DeclKind::Class, p.modifiers);
                    if p.receiver_type.is_some() {
                        (in_scope, MemberNamespace::ExtensionProperty, shape())
                    } else {
                        (in_scope, MemberNamespace::Value, property_shape())
                    }
                }
                vlie_item_tree::MemberItem::Field(f) => {
                    let in_scope = ctx.field_scope.allows_field(f.modifiers);
                    declares_field |= in_scope;
                    (in_scope, MemberNamespace::Value, None)
                }
                _ => (
                    ctx.field_scope != ClosureFieldScope::InstanceOnly,
                    MemberNamespace::Value,
                    None,
                ),
            };
            if in_scope {
                found.push((
                    ns,
                    shape,
                    ClosureMember {
                        owner,
                        member_index,
                    },
                ));
            }
        }
        return (found, declares_field);
    }
    for part in vlie_declaration_index::source_facade_parts(db, owner) {
        let decl = vlie_declaration_index::type_decl_from(db, ctx.from_file, part);
        let decl_kind = decl.kind(db);
        for m in decl
            .members_named_in(db, ctx.language, &Name::new(ctx.name))
            .iter()
        {
            if !ctx.field_scope.allows_member(decl_kind, m) {
                continue;
            }
            declares_field |=
                matches!(m.kind, vlie_declaration_types::MemberDeclKind::Field { .. });
            if ctx.enforce_visibility
                && !visible_by_origin(db, part, m.visibility, ctx.from_file, ctx.from_package)
            {
                continue;
            }
            let shape = || member_signature(db, ctx.from_file, part, m, ctx.keys, subst);
            let (ns, shape) = match m.kind {
                vlie_declaration_types::MemberDeclKind::Method { .. } => {
                    (MemberNamespace::Method, shape())
                }
                vlie_declaration_types::MemberDeclKind::Property {
                    receiver_type_index: Some(_),
                    ..
                } => (MemberNamespace::ExtensionProperty, shape()),
                vlie_declaration_types::MemberDeclKind::Property { .. } => {
                    (MemberNamespace::Value, property_shape())
                }
                _ => (MemberNamespace::Value, None),
            };
            found.push((
                ns,
                shape,
                ClosureMember {
                    owner: part,
                    member_index: m.member_index,
                },
            ));
        }
    }
    (found, declares_field)
}
