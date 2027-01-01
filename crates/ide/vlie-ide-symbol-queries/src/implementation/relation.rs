// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members of one class that are related to a member of another one: that
//! override it, are overridden by it, or would be under another name.

use super::properties::PropertyMatcher;
use super::signatures::{ClassReader, Match};
use super::*;

/// A member that overrides another one or is overridden by it.
#[derive(Clone, Copy)]
pub struct Related<'db> {
    pub member: DefKind<'db>,
    /// Whether every type that decides it resolves. Navigation shows a member
    /// that may be related. An edit that follows the relation has to refuse.
    pub certain: bool,
}

/// Where the class of a related member is, seen from that of the compared one.
#[derive(Clone, Copy)]
pub(super) enum Direction<'db> {
    Above,
    Below,
    /// In no such relation: this class is a subtype of both.
    Beside(TypeId<'db>),
}

/// What a member has to be for one below it to stand in its place.
#[derive(Clone, Copy)]
pub(super) enum Relation {
    /// The one below overrides or implements the one above (JLS 8.4.8.1):
    /// neither is static or private.
    Overrides,
    /// The class of the one below inherits the one above, which the one below
    /// overrides or hides (JLS 8.4.8). A pair the language refuses, such as a
    /// private method below a public one, is one too.
    Replaces,
}

impl Relation {
    /// Whether the modifiers of the two let `class`, which declares or inherits
    /// `sub`, have it in place of `sup`.
    fn admits<'db>(
        self,
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        class: TypeId<'db>,
        sub: MemberId<'db>,
        sup: MemberId<'db>,
    ) -> bool {
        match self {
            Relation::Overrides => instance_member(db, view, sup) && instance_member(db, view, sub),
            Relation::Replaces => {
                inherited_by(db, view, sup, class)
                    && (sub.owner == class || inherited_by(db, view, sub, class))
            }
        }
    }

    /// Whether a member that compares as `found` with one above it is in this
    /// relation to it, and if so, whether that is certain.
    fn holds(self, found: Match) -> Option<bool> {
        match (self, found) {
            (_, Match::Overrides) | (Relation::Replaces, Match::Clashes) => Some(true),
            (_, Match::Unknown) => Some(false),
            (Relation::Overrides, Match::Clashes) | (_, Match::Overloads) => None,
        }
    }
}

/// A member that those of related classes are compared with, under the name it
/// has or one it would take.
pub(super) struct Compared<'db> {
    pub(super) symbol: DefKind<'db>,
    pub(super) name: smol_str::SmolStr,
    pub(super) relation: Relation,
}

impl<'db> Compared<'db> {
    /// `symbol` as it is declared, for the members it overrides and those that
    /// override it.
    pub(super) fn declared(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        symbol: DefKind<'db>,
    ) -> Option<Self> {
        Some(Self {
            symbol,
            name: crate::navigation::def_name(db, view, &symbol)?,
            relation: Relation::Overrides,
        })
    }

    /// Whether `class` declares a member whose name lets it be related.
    pub(super) fn may_relate_to(
        &self,
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        class: TypeId<'db>,
    ) -> bool {
        // An accessor and its property have different names.
        !matches!(self.symbol, DefKind::Function(_))
            || !crate::spelling::kotlin_properties(&self.name).is_empty()
            || !matching_methods(db, view, class, &self.name).is_empty()
    }
}

/// Members of a related class connected to `compared` by its relation.
pub(super) fn related_members<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    compared: &Compared<'db>,
    direction: Direction<'db>,
) -> Vec<Related<'db>> {
    let Compared {
        symbol,
        ref name,
        relation,
    } = *compared;
    let (DefKind::Function(member) | DefKind::Property(member)) = symbol else {
        return Vec::new();
    };
    let interface = |class| type_decl(db, view, class).kind(db).is_interface_like();
    // The class that has both members, and which of them stands for the other
    // there: of two inherited ones, that of a class implements that of an
    // interface.
    let (class, below) = match direction {
        Direction::Below => (owner, true),
        Direction::Above => (member.owner, false),
        Direction::Beside(class) => (class, interface(member.owner) && !interface(owner)),
    };
    let ordered = |other| {
        if below {
            (other, member)
        } else {
            (member, other)
        }
    };
    let reader = ClassReader::new(db, view, class);
    let mut found = Vec::new();
    if let DefKind::Function(method) = symbol {
        found.extend(
            matching_methods(db, view, owner, name)
                .into_iter()
                .filter_map(|other| {
                    let (sub, sup) = ordered(other);
                    let certain = relation
                        .admits(db, view, class, sub, sup)
                        .then(|| relation.holds(reader.methods(sub, sup)))??;
                    Some(Related {
                        member: DefKind::Function(other),
                        certain,
                    })
                }),
        );
        if crate::spelling::declared_in_kotlin(db, method.owner)
            || crate::spelling::kotlin_properties(name).is_empty()
        {
            return found;
        }
    }
    let candidates: Vec<_> = if let Some(items) = vlie_hir_queries::local_or_anon_members(db, owner)
    {
        items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let member = MemberId::new(owner, u32::try_from(i).ok()?);
                match item {
                    MemberItem::Property(_) => Some(DefKind::Property(member)),
                    MemberItem::Method(_) => Some(DefKind::Function(member)),
                    _ => None,
                }
            })
            .collect()
    } else {
        type_decl(db, view, owner)
            .members(db)
            .iter()
            .map(|m| crate::symbol::member_symbol(owner, m))
            .collect()
    };
    let matcher = PropertyMatcher::new(&reader, symbol, name);
    found.extend(candidates.into_iter().filter_map(|candidate| {
        let (DefKind::Function(other) | DefKind::Property(other)) = candidate else {
            return None;
        };
        let certain = relation.holds(matcher.matches(candidate))?;
        let (sub, sup) = ordered(other);
        relation
            .admits(db, view, class, sub, sup)
            .then_some(Related {
                member: candidate,
                certain,
            })
    }));
    found
}

/// Whether `class`, a subtype of the class of `member`, inherits it (JLS
/// 8.4.8): it isn't private, static in an interface, or of package access in
/// another package.
fn inherited_by<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
    class: TypeId<'db>,
) -> bool {
    let owner = member.owner;
    let reaches = |visibility| match visibility {
        Visibility::Private => false,
        Visibility::PackagePrivate => owner.fqn(db).package == class.fqn(db).package,
        _ => true,
    };
    match crate::navigation::body_member_item(db, member) {
        Some(MemberItem::Method(m)) => reaches(m.visibility),
        Some(MemberItem::Property(p)) => reaches(p.visibility),
        Some(_) => false,
        None => type_decl(db, view, owner)
            .member(db, member.index)
            .is_some_and(|m| {
                reaches(m.visibility) && vlie_name_resolution::is_inherited_by(db, class, owner, &m)
            }),
    }
}

/// Whether `member` is neither static nor private, so that it can override or
/// be overridden (JLS 8.4.8.1).
pub(super) fn instance_member(
    db: &dyn Db,
    view: vlie_declaration_index::ClassViewKey<'_>,
    member: MemberId<'_>,
) -> bool {
    let (visibility, modifiers) =
        if let Some(item) = crate::navigation::body_member_item(db, member) {
            match item {
                MemberItem::Method(m) => (m.visibility, m.modifiers),
                MemberItem::Property(p) => (p.visibility, p.modifiers),
                _ => return false,
            }
        } else {
            let Some(m) = type_decl(db, view, member.owner).member(db, member.index) else {
                return false;
            };
            (m.visibility, m.modifiers)
        };
    visibility != Visibility::Private && !modifiers.contains(Modifiers::STATIC)
}

/// The methods `owner` declares with the name `name`.
pub(super) fn matching_methods<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Vec<MemberId<'db>> {
    if let Some(items) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let MemberItem::Method(m) = item else {
                    return None;
                };
                (m.name.as_str() == name).then(|| MemberId::new(owner, i as u32))
            })
            .collect();
    }
    type_decl(db, view, owner)
        .members_by_name(db, &vlie_item_tree::Name::new(name))
        .iter()
        .filter(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

pub(super) fn member_name<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<smol_str::SmolStr> {
    crate::navigation::def_name(db, view, &DefKind::Function(member))
}
