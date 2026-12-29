// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member-closure traversal over a type's supertype hierarchy.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_def::{FieldScope as ClosureFieldScope, Name};
use vlie_salsa::{Db, DeclOrigin, FileId, Language, TypeId};

use crate::types::ResolvedName;

use super::enclosing::member_name;
use super::member_shape::{
    MemberShape, ParamKeys, Shape, Substitution, erase_supertype_arg, member_arity,
    member_signature,
};
use super::shared::{self, is_visible};
use super::visibility::{decl_source_file, visible_by_origin};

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
    members_over_type_closure_impl(db, owner, name, from_file, true)
}

/// Like [`members_over_type_closure`], without filtering candidates by
/// visibility, for resolve-then-flag access diagnostics.
pub fn members_over_type_closure_any<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_over_type_closure_impl(db, owner, name, from_file, false)
}

/// Whether a subtype of `owner` inherits `member`: every member except a
/// static method of an interface, which belongs to that interface alone
/// (JLS 8.4.8, 9.4.1).
pub fn is_inherited<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member: &vlie_def::MemberDecl,
) -> bool {
    !(matches!(member.kind, vlie_def::MemberDeclKind::Method { .. })
        && member.modifiers.contains(vlie_def::Modifiers::STATIC)
        && vlie_def::type_decl(db, owner).kind(db).is_interface_like())
}

/// Whether `subtype` inherits `member` declared on its supertype `owner`
/// (JLS 8.4.8, 9.2, 9.4.1): excludes static methods of an interface, and when
/// `subtype` is an interface (`Interface` or `AnnotationDecl`) excludes
/// non-`public` or `static` members of class supertypes.
pub fn is_inherited_by<'db>(
    db: &'db dyn Db,
    subtype: TypeId<'db>,
    owner: TypeId<'db>,
    member: &vlie_def::MemberDecl,
) -> bool {
    if !is_inherited(db, owner, member) {
        return false;
    }
    let subtype_is_interface = is_interface_type(db, subtype);
    if subtype_is_interface {
        let owner_is_interface = is_interface_type(db, owner);
        if !owner_is_interface
            && (member.visibility != vlie_def::Visibility::Public
                || member.modifiers.contains(vlie_def::Modifiers::STATIC))
        {
            return false;
        }
    }
    true
}

/// Whether `tid` is an interface or annotation declaration, including local
/// interfaces declared inside a body.
fn is_interface_type<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return vlie_hir::local_class_item(db, tid).is_some_and(|class| {
            matches!(
                class.kind,
                vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl
            )
        });
    }
    matches!(
        vlie_def::type_decl(db, tid).kind(db),
        vlie_def::DeclKind::Interface
            | vlie_def::DeclKind::FunInterface
            | vlie_def::DeclKind::AnnotationDecl
    )
}

/// Visibility, modifiers, and method flag of member `member_index` on `tid`
/// for closure inheritance checks, handling both `type_decl` and body-local
/// declarations uniformly.
fn closure_member_flags<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<(vlie_def::Visibility, vlie_def::Modifiers, bool)> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = vlie_hir::local_or_anon_members(db, tid)?;
        return match members.get(member_index as usize)? {
            vlie_def::MemberItem::Method(f) => Some((f.visibility, f.modifiers, true)),
            vlie_def::MemberItem::Field(f) => Some((f.visibility, f.modifiers, false)),
            vlie_def::MemberItem::Property(p) => Some((p.visibility, p.modifiers, false)),
            vlie_def::MemberItem::EnumConstant(_) => Some((
                vlie_def::Visibility::Public,
                vlie_def::Modifiers::STATIC | vlie_def::Modifiers::FINAL,
                false,
            )),
            vlie_def::MemberItem::Nested(c) => Some((c.visibility, c.modifiers, false)),
            _ => None,
        };
    }
    let m = vlie_def::type_decl_from(db, from_file, tid).member(db, member_index)?;
    let is_method = matches!(m.kind, vlie_def::MemberDeclKind::Method { .. });
    Some((m.visibility, m.modifiers, is_method))
}

/// [`members_over_type_closure`], filtered by access only when
/// `enforce_visibility` is set.
pub(crate) fn members_over_type_closure_impl<'db>(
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
pub(super) fn members_over_type_closure_instance<'db>(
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
pub(super) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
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
    let name = key.name(db).as_str();
    let from_file = key.from_file(db);
    let from_package = db
        .lookup_file(from_file)
        .map(|sf| shared::package_to_string(&vlie_def::queries::file_header(db, sf).package))
        .unwrap_or_default();
    let from_package = from_package.as_str();
    let enforce_visibility = key.enforce_visibility(db);
    let field_scope = key.field_scope(db);
    let keys = match key.keys(db) {
        ParamKeys::Written if matches!(owner.origin(db), DeclOrigin::Bytecode) => {
            ParamKeys::ClassFile
        }
        keys => keys,
    };
    let root_subst = Substitution::default();
    let own = visible_members_of(
        db,
        owner,
        name,
        from_file,
        from_package,
        enforce_visibility,
        keys,
        field_scope,
        &root_subst,
    );

    let mut out: SmallVec<[Option<ClosureMember<'db>>; 1]> = SmallVec::new();
    let mut claims: FxHashMap<Shape, ShapeClaim<'db>> = FxHashMap::default();
    let mut any_seen: [bool; 3] = [false, false, false];
    let owner_is_interface = is_interface_type(db, owner);
    for (ns, sig, resolved) in own {
        any_seen[ns.idx()] = true;
        if let Some(shape) = sig {
            let claim = claims.entry(shape).or_default();
            if ns == MemberNamespace::Method && !owner_is_interface {
                claim.by_class = true;
                if closure_member_flags(db, from_file, owner, resolved.member_index).is_some_and(
                    |(_, modifiers, _)| {
                        !modifiers.contains(vlie_def::Modifiers::ABSTRACT)
                            && !modifiers.contains(vlie_def::Modifiers::STATIC)
                    },
                ) {
                    claim.by_concrete_class = true;
                }
            }
            claim.seen[ns.idx()] = true;
        }
        out.push(Some(resolved));
    }

    // `visited` maps each walked type to whether its fields were hidden then;
    // a type first reached on a hiding path is walked again for fields alone
    // when a non-hiding path reaches it later (JLS 8.3).
    let mut visited: FxHashMap<TypeId<'db>, bool> = FxHashMap::default();
    visited.insert(owner, false);
    let is_java = db
        .lookup_file(from_file)
        .is_some_and(|sf| sf.language(db) == Language::Java);
    let hiding = enforce_visibility;
    let owner_hides = hiding && declares_field_named(db, from_file, owner, name, field_scope);
    let mut frontier: Vec<(TypeId<'db>, Substitution, bool)> =
        supertype_edges_of(db, from_file, owner, keys, &root_subst)
            .into_iter()
            .map(|(tid, subst)| (tid, subst, owner_hides))
            .collect();
    let mut level: usize = 0;
    while !frontier.is_empty() {
        let mut level_new: Vec<(MemberNamespace, MemberShape, ClosureMember<'db>, bool, bool)> =
            Vec::new();
        let mut next: Vec<(TypeId<'db>, Substitution, bool)> = Vec::new();
        for (tid, subst, fields_hidden) in frontier {
            let fields_only = match visited.get(&tid) {
                None => false,
                Some(true) if !fields_hidden => true,
                Some(_) => continue,
            };
            visited.insert(tid, fields_hidden);
            let tid_is_interface = is_interface_type(db, tid);
            let hides_supertypes = fields_hidden
                || (hiding && declares_field_named(db, from_file, tid, name, field_scope));
            for (ns, sig, r) in visible_members_of(
                db,
                tid,
                name,
                from_file,
                from_package,
                enforce_visibility,
                keys,
                field_scope,
                &subst,
            ) {
                let walked = match ns {
                    MemberNamespace::Value => {
                        !fields_hidden
                            || (!is_java
                                && is_kotlin_property_member(
                                    db,
                                    from_file,
                                    r.owner,
                                    r.member_index,
                                ))
                    }
                    MemberNamespace::ExtensionProperty => !fields_hidden || !is_java,
                    MemberNamespace::Method => !fields_only,
                };
                if !walked {
                    continue;
                }
                let mut is_concrete_class_method = false;
                if let Some((visibility, modifiers, is_method)) =
                    closure_member_flags(db, from_file, tid, r.member_index)
                {
                    let interface_static_method = is_method
                        && modifiers.contains(vlie_def::Modifiers::STATIC)
                        && tid_is_interface;
                    let non_public_object_member = owner_is_interface
                        && !tid_is_interface
                        && (visibility != vlie_def::Visibility::Public
                            || modifiers.contains(vlie_def::Modifiers::STATIC));
                    if interface_static_method
                        || non_public_object_member
                        || (enforce_visibility && visibility == vlie_def::Visibility::Private)
                    {
                        continue;
                    }
                    if ns == MemberNamespace::Method && !tid_is_interface {
                        // JLS 8.4.8.3: only a `public` concrete superclass
                        // method can override a `public` interface method.
                        is_concrete_class_method = visibility == vlie_def::Visibility::Public
                            && !modifiers.contains(vlie_def::Modifiers::ABSTRACT)
                            && !modifiers.contains(vlie_def::Modifiers::STATIC);
                    }
                }
                let claim = sig.as_ref().and_then(|shape| claims.get(shape));
                if ns == MemberNamespace::Method
                    && tid_is_interface
                    && claim.is_some_and(|c| c.by_concrete_class)
                {
                    continue;
                }
                let beside_unrelated = ns == MemberNamespace::Method
                    && tid_is_interface
                    && claim.is_some_and(|c| {
                        !c.by_class
                            && !c.interface_entries.is_empty()
                            && c.interface_entries.iter().all(|&(_, earlier)| {
                                earlier != tid
                                    && !reaches_supertype(db, from_file, earlier, tid)
                                    && !reaches_supertype(db, from_file, tid, earlier)
                            })
                    });
                let shadowed = match &sig {
                    _ if is_java && hiding && ns == MemberNamespace::Value => {
                        out.iter().flatten().any(|seen| seen == &r)
                    }
                    Some(_) => claim.is_some_and(|c| c.seen[ns.idx()]) && !beside_unrelated,
                    None => any_seen[ns.idx()],
                };
                if !shadowed {
                    level_new.push((ns, sig, r, tid_is_interface, is_concrete_class_method));
                } else if ns == MemberNamespace::Method
                    && !owner_is_interface
                    && is_concrete_class_method
                    && sig.is_some()
                    && !claim.is_some_and(|c| c.by_class)
                {
                    // A concrete superclass method overrides any shallower
                    // interface method of the same shape (JLS 8.4.8).
                    level_new.push((ns, sig, r, false, true));
                } else if ns == MemberNamespace::Method
                    && let Some(shape) = &sig
                    && let Some(claim) = claims.get_mut(shape)
                    && let Some((position, earlier)) = claim.claimed_by
                    && earlier != tid
                    && out.get(position).is_some_and(Option::is_some)
                    && reaches_supertype(db, from_file, tid, earlier)
                {
                    if let Some(slot) = out.get_mut(position) {
                        *slot = Some(r);
                    }
                    claim.claimed_by = Some((position, tid));
                    for (_, claimer) in &mut claim.interface_entries {
                        if *claimer == earlier {
                            *claimer = tid;
                        }
                    }
                }
            }
            next.extend(
                supertype_edges_of(db, from_file, tid, keys, &subst)
                    .into_iter()
                    .map(|(next_tid, next_subst)| (next_tid, next_subst, hides_supertypes)),
            );
        }
        level = level.saturating_add(1);
        for (ns, sig, _, tid_is_interface, is_concrete_class_method) in &level_new {
            if *ns == MemberNamespace::Method
                && !*tid_is_interface
                && let Some(shape) = sig
            {
                let mark = |claim: &mut ShapeClaim<'db>,
                            out: &mut SmallVec<[Option<ClosureMember<'db>>; 1]>| {
                    claim.by_class = true;
                    if *is_concrete_class_method {
                        claim.by_concrete_class = true;
                        claim.concrete_class_level = Some(level);
                        for (pos, _) in std::mem::take(&mut claim.interface_entries) {
                            if let Some(slot) = out.get_mut(pos) {
                                *slot = None;
                            }
                        }
                    }
                };
                match claims.get_mut(shape) {
                    Some(claim) => mark(claim, &mut out),
                    None => mark(claims.entry(shape.clone()).or_default(), &mut out),
                }
            }
        }
        for (ns, sig, r, tid_is_interface, _) in level_new {
            if ns == MemberNamespace::Method
                && tid_is_interface
                && let Some(shape) = &sig
                && claims
                    .get(shape)
                    .is_some_and(|c| c.concrete_class_level == Some(level))
            {
                continue;
            }
            any_seen[ns.idx()] = true;
            let pos = out.len();
            if let Some(shape) = sig {
                let claim = claims.entry(shape).or_default();
                if ns == MemberNamespace::Method {
                    claim.claimed_by = Some((pos, r.owner));
                    if tid_is_interface {
                        claim.interface_entries.push((pos, r.owner));
                    }
                }
                claim.seen[ns.idx()] = true;
            }
            out.push(Some(r));
        }
        frontier = next;
    }
    out.into_iter().flatten().collect()
}

/// What a closure walk has claimed of one [`Shape`].
#[derive(Default)]
struct ShapeClaim<'db> {
    seen: [bool; 3],
    claimed_by: Option<(usize, TypeId<'db>)>,
    by_class: bool,
    by_concrete_class: bool,
    concrete_class_level: Option<usize>,
    interface_entries: Vec<(usize, TypeId<'db>)>,
}

/// Whether `sup` is a proper supertype of `sub`, through the supertype
/// clauses as `from` reads them.
fn reaches_supertype<'db>(db: &'db dyn Db, from: FileId, sub: TypeId<'db>, sup: TypeId<'db>) -> bool {
    let mut seen = FxHashSet::default();
    let mut stack = vec![sub];
    while let Some(t) = stack.pop() {
        for s in supertypes_of(db, from, t) {
            if s == sup {
                return true;
            }
            if seen.insert(s) && seen.len() < MAX_SUPERTYPE_WALK {
                stack.push(s);
            }
        }
    }
    false
}

/// A bound on the types `reaches_supertype` walks, far beyond any real
/// hierarchy.
const MAX_SUPERTYPE_WALK: usize = 4096;

/// Whether `tid` declares a field named `name`, whatever its access.
fn declares_field_named<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    tid: TypeId<'db>,
    name: &str,
    field_scope: ClosureFieldScope,
) -> bool {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return vlie_hir::local_or_anon_members(db, tid).is_some_and(|members| {
            members.iter().any(|m| match m {
                vlie_def::MemberItem::Field(f) => {
                    f.name.as_str() == name && field_scope.allows_field(f.modifiers)
                }
                _ => false,
            })
        });
    }
    let language = db
        .lookup_file(from_file)
        .map_or(Language::Java, |file| file.language(db));
    vlie_def::source_facade_parts(db, tid)
        .into_iter()
        .any(|part| {
            vlie_def::type_decl_from(db, from_file, part)
                .members_named_in(db, language, &Name::new(name))
                .iter()
                .any(|m| {
                    matches!(m.kind, vlie_def::MemberDeclKind::Field { .. })
                        && field_scope.allows_field(m.modifiers)
                })
        })
}

/// Whether `member_index` of `owner` is a Kotlin property (as opposed to a
/// Java field or enum constant).
fn is_kotlin_property_member<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return vlie_hir::local_or_anon_members(db, owner).is_some_and(|members| {
            matches!(
                members.get(member_index as usize),
                Some(vlie_def::MemberItem::Property(_))
            )
        });
    }
    vlie_def::type_decl_from(db, from_file, owner)
        .member(db, member_index)
        .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::Property { .. }))
}

/// The member namespaces a bare name can occupy (JLS 6.5.6.1 plus Kotlin
/// extension properties).
#[derive(Clone, Copy, PartialEq, Eq)]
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

/// Direct supertypes (superclass and interfaces) of `tid`, as the compilation
/// of `from` reads it: for a Kotlin reader, a mapped Java class has its Kotlin
/// class first ([`crate::kotlin_side`]), whose members it inherits.
pub(super) fn supertypes_of<'db>(db: &'db dyn Db, from: FileId, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return crate::hierarchy::resolved_direct_supertypes(db, tid).into_vec();
    }
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let supertypes = crate::direct_supertypes_in(db, view, tid);
    let mut v: Vec<_> = crate::kotlin_side(db, view, tid).into_iter().collect();
    v.extend(supertypes.interfaces.iter().copied());
    v.extend(supertypes.superclass);
    v
}

/// Direct supertypes of `tid`, paired with the composed [`Substitution`] valid
/// for erasing members declared directly on each supertype (JLS 8.4.2).
fn supertype_edges_of<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Vec<(TypeId<'db>, Substitution)> {
    let decl = vlie_def::type_decl_from(db, from, tid);
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let kotlin_side = crate::kotlin_side(db, view, tid);
    supertypes_of(db, from, tid)
        .into_iter()
        .map(|next| {
            if kotlin_side == Some(next) {
                return (next, subst.clone());
            }
            let mut next_subst = Substitution::default();
            for (i, arg) in decl.supertype_type_args(db, next).iter().enumerate() {
                if let (Ok(idx), Some(key)) =
                    (u16::try_from(i), erase_supertype_arg(db, arg, keys, subst))
                {
                    next_subst.insert(idx, key);
                }
            }
            (next, next_subst)
        })
        .collect()
}

/// Visible member candidates declared directly on `owner`, paired with their
/// [`MemberShape`].
#[expect(
    clippy::too_many_arguments,
    reason = "internal closure helper threading lookup context"
)]
fn visible_members_of<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: vlie_common::FileId,
    from_package: &str,
    enforce_visibility: bool,
    keys: ParamKeys,
    field_scope: ClosureFieldScope,
    subst: &Substitution,
) -> SmallVec<[(MemberNamespace, MemberShape, ClosureMember<'db>); 1]> {
    let mut found = SmallVec::new();
    if matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        if let Some(members) = vlie_hir::local_or_anon_members(db, owner) {
            for (i, m) in members.iter().enumerate() {
                if member_name(m) != Some(name) {
                    continue;
                }
                let in_scope = match m {
                    vlie_def::MemberItem::Field(f) => field_scope.allows_field(f.modifiers),
                    vlie_def::MemberItem::Property(p) => {
                        field_scope.allows_property(vlie_def::DeclKind::Class, p.modifiers)
                    }
                    _ => true,
                };
                if !in_scope {
                    continue;
                }
                let Ok(member_index) = u32::try_from(i) else {
                    continue;
                };
                let ns = match m {
                    vlie_def::MemberItem::Method(_) => MemberNamespace::Method,
                    vlie_def::MemberItem::Property(p) if p.receiver_type.is_some() => {
                        MemberNamespace::ExtensionProperty
                    }
                    _ => MemberNamespace::Value,
                };
                let shape = match ns {
                    MemberNamespace::Method | MemberNamespace::ExtensionProperty => {
                        member_arity(db, from_file, owner, member_index, keys, subst)
                    }
                    MemberNamespace::Value => None,
                };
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
        return found;
    }
    let language = db
        .lookup_file(from_file)
        .map_or(Language::Java, |file| file.language(db));
    for part in vlie_def::source_facade_parts(db, owner) {
        let decl = vlie_def::type_decl_from(db, from_file, part);
        let part_fqn = part.fqn(db);
        let part_file = decl_source_file(db, part);
        found.extend(
            decl.members_named_in(db, language, &Name::new(name))
                .iter()
                .filter(|m| {
                    if !field_scope.allows_member(decl.kind(db), m) {
                        return false;
                    }
                    !enforce_visibility
                        || match part_file {
                            Some(of) => is_visible(
                                db,
                                m.visibility,
                                of,
                                &part_fqn.package,
                                from_file,
                                from_package,
                            ),
                            None => {
                                visible_by_origin(db, part, m.visibility, from_file, from_package)
                            }
                        }
                })
                .map(|m| {
                    let ns = match m.kind {
                        vlie_def::MemberDeclKind::Method { .. } => MemberNamespace::Method,
                        vlie_def::MemberDeclKind::Property {
                            receiver_type_index: Some(_),
                            ..
                        } => MemberNamespace::ExtensionProperty,
                        _ => MemberNamespace::Value,
                    };
                    (
                        ns,
                        member_signature(db, from_file, part, m, keys, subst),
                        ClosureMember {
                            owner: part,
                            member_index: m.member_index,
                        },
                    )
                }),
        );
    }
    found
}
