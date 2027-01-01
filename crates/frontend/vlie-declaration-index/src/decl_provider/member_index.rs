// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Indexed member lookup tables for [`super::TypeDecl`], separating Java and
//! Kotlin member views.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use vlie_item_tree::item_tree::Name;

use vlie_declaration_types::types::synthetic_enum_entries_decl;
use super::{MemberDecl, MemberDeclKind};

/// How Kotlin code looks up a member compared to its JVM name.
pub(super) enum KotlinLookupName<'a> {
    /// Same as the member's JVM name.
    Same,
    /// Callable in Kotlin only under this name (`@JvmName`, value-class
    /// mangling, or internal `$module` suffix), never under its JVM name.
    Renamed(&'a str),
    /// JVM-only artifact (`PropertyPart` getter/setter/backing field or
    /// `$default` bridge) that Kotlin code cannot reference by name.
    Hidden,
}

/// A declaration's members with their lookups, so a member found by its
/// index or its name costs one lookup, not a pass over every member. Both
/// lookups hold positions into `all`, so no member is stored twice.
#[derive(Debug)]
pub(super) struct MemberIndex {
    pub(super) all: Arc<[MemberDecl]>,
    pub(super) by_index: FxHashMap<u32, u32>,
    pub(super) by_name: FxHashMap<Name, smallvec::SmallVec<[u32; 1]>>,
    /// Java lookup of names whose Kotlin declaration set includes metadata-only members.
    pub(super) by_java_name: FxHashMap<Name, smallvec::SmallVec<[u32; 1]>>,
    /// The members visible to Kotlin under each name where Kotlin's view
    /// differs from `by_name`: renamed functions (`@JvmName`, value-class
    /// mangling, internal `$module`), excluded JVM property accessors and
    /// backing fields (`PropertyPart`), `$default` bridges, and JVM fields
    /// on classes with decoded Kotlin metadata. An empty
    /// entry means Kotlin sees no member under that JVM name.
    pub(super) by_kotlin_name: FxHashMap<Name, smallvec::SmallVec<[u32; 1]>>,
    /// Kotlin-only lookup slice for Java enum synthetic `entries` (plus any
    /// declared methods also named `entries`), kept out of `all` and `by_name`
    /// so Java callers never see it.
    pub(super) kotlin_entries: Box<[MemberDecl]>,
    pub(super) kotlin_entries_positions: Box<[u32]>,
}

impl MemberIndex {
    /// The index of `all`, where `kotlin_name` classifies each member's
    /// Kotlin lookup name relative to its JVM name. `hide_kotlin_fields`
    /// excludes JVM fields on classes with decoded Kotlin metadata.
    pub(super) fn of<'a>(
        all: Arc<[MemberDecl]>,
        hide_kotlin_fields: bool,
        add_kotlin_enum_entries: bool,
        kotlin_name: impl Fn(u32, &Name) -> KotlinLookupName<'a>,
        kotlin_only: impl Fn(u32) -> bool,
    ) -> Self {
        let mut by_index = FxHashMap::default();
        let mut by_name: FxHashMap<Name, smallvec::SmallVec<[u32; 1]>> = Default::default();
        for (position, member) in all.iter().enumerate() {
            by_index.insert(member.member_index, position as u32);
            by_name
                .entry(member.name.clone())
                .or_default()
                .push(position as u32);
        }
        let kotlin_lookup = |member: &MemberDecl| {
            if hide_kotlin_fields && matches!(member.kind, MemberDeclKind::Field { .. }) {
                KotlinLookupName::Hidden
            } else {
                kotlin_name(member.member_index, &member.name)
            }
        };
        let mut affected = FxHashSet::default();
        for member in all.iter() {
            match kotlin_lookup(member) {
                KotlinLookupName::Same => {}
                KotlinLookupName::Hidden => {
                    affected.insert(member.name.clone());
                }
                KotlinLookupName::Renamed(name) => {
                    affected.insert(member.name.clone());
                    affected.insert(Name::new(name));
                }
            }
        }
        let mut by_kotlin_name: FxHashMap<Name, smallvec::SmallVec<[u32; 1]>> = Default::default();
        if !affected.is_empty() {
            for name in affected {
                by_kotlin_name.insert(name, smallvec::SmallVec::new());
            }
            for (position, member) in all.iter().enumerate() {
                match kotlin_lookup(member) {
                    KotlinLookupName::Same => {
                        if let Some(positions) = by_kotlin_name.get_mut(&member.name) {
                            positions.push(position as u32);
                        }
                    }
                    KotlinLookupName::Renamed(name) => {
                        if let Some(positions) = by_kotlin_name.get_mut(&Name::new(name)) {
                            positions.push(position as u32);
                        }
                    }
                    KotlinLookupName::Hidden => {}
                }
            }
        }
        let (kotlin_entries, kotlin_entries_positions) = if add_kotlin_enum_entries {
            let mut entries = vec![synthetic_enum_entries_decl()];
            entries.extend(
                all.iter()
                    .filter(|m| {
                        m.name.as_str() == "entries"
                            && matches!(m.kind, MemberDeclKind::Method { .. })
                    })
                    .cloned(),
            );
            let positions: Box<[u32]> = (0..entries.len() as u32).collect();
            (entries.into_boxed_slice(), positions)
        } else {
            (Box::default(), Box::default())
        };
        let by_java_name = by_name
            .iter()
            .filter(|(_, positions)| {
                positions
                    .iter()
                    .any(|&p| kotlin_only(all[p as usize].member_index))
            })
            .map(|(name, positions)| {
                (
                    name.clone(),
                    positions
                        .iter()
                        .copied()
                        .filter(|&p| !kotlin_only(all[p as usize].member_index))
                        .collect(),
                )
            })
            .collect();
        Self {
            all,
            by_kotlin_name,
            by_index,
            by_name,
            kotlin_entries,
            kotlin_entries_positions,
            by_java_name,
        }
    }
}

/// The members of one declaration that share a name, in declaration order.
#[derive(Copy, Clone, Debug)]
pub struct MembersNamed<'a> {
    pub(super) all: &'a [MemberDecl],
    pub(super) positions: &'a [u32],
}

impl<'a> MembersNamed<'a> {
    /// The members, in declaration order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &'a MemberDecl> + ExactSizeIterator {
        let all = self.all;
        self.positions.iter().map(move |&p| &all[p as usize])
    }

    /// How many members share the name.
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    /// Whether no member has the name.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// The first member declared with the name.
    pub fn first(&self) -> Option<&'a MemberDecl> {
        self.iter().next()
    }
}
