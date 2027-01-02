// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member gathering for member completion (REQ-8773): the declared and
//! inherited members of a receiver's class that the cursor can reach.

mod signature;

use std::cell::{LazyCell, OnceCell};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{MemberItem, Modifiers, Name, TypeRef, Visibility};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, SourceFile, TypeId, WellKnownType};

use crate::access::{Access, is_body_class};
use crate::implementation::member_supertypes;
use crate::navigation::{def_target, type_decl};
use crate::render::{parameters, type_ref_text};
use crate::symbol::SymbolId;

use self::signature::{Signature, WrittenParam};
use super::expected::{score_declared, score_member};
use super::items::parameter_texts;
use super::{CompletionItem, CompletionKind, member_item, method_snippet};

/// Where member completion reads the members of one receiver: the
/// completing file and the receiver's class, every member being read as a
/// member of it.
struct Site<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    receiver: TypeId<'db>,
    kotlin: bool,
    imports: OnceCell<Arc<FileImportMap<'db>>>,
}

impl<'db> Site<'db> {
    /// The signature of the method at `index` of `declarer`, a member of
    /// the receiver's class.
    fn signature(&self, declarer: TypeId<'db>, index: u32) -> Signature<'db> {
        let imports = self
            .imports
            .get_or_init(|| vlie_name_resolution::file_import_map(self.db, self.file));
        let resolved = vlie_inference_bodies::member_parameters(
            self.db,
            imports,
            self.receiver,
            declarer,
            index,
        )
        .map(|read| read.types);
        let (params, mut method_variables): (Vec<TypeRef>, Vec<Name>) =
            if is_body_class(self.db, declarer) {
                match vlie_hir_queries::local_or_anon_members(self.db, declarer)
                    .as_deref()
                    .and_then(|items| items.get(index as usize))
                {
                    Some(MemberItem::Method(f)) => (
                        f.params.iter().map(|p| p.type_ref.clone()).collect(),
                        f.type_params.iter().map(|p| p.name.clone()).collect(),
                    ),
                    _ => (Vec::new(), Vec::new()),
                }
            } else {
                let view = crate::navigation::view_of(self.db, self.file);
                let params = parameters(self.db, view, MemberId::new(declarer, index))
                    .into_iter()
                    .map(|(_, ty)| ty)
                    .collect();
                (params, Vec::new())
            };
        let mut class_variables = Vec::new();
        if !is_body_class(self.db, declarer) {
            let view = crate::navigation::view_of(self.db, self.file);
            class_variables.extend(
                type_decl(self.db, view, declarer)
                    .type_params(self.db)
                    .iter()
                    .map(|p| p.name.clone()),
            );
            if let Some(method_params) =
                vlie_inference_bodies::method_type_param_names(self.db, view, declarer, index)
            {
                method_variables.extend(method_params.into_iter().map(Name::new));
            }
        }
        Signature {
            resolved,
            written: params
                .iter()
                .map(|ty| WrittenParam::of(ty, &class_variables, &method_variables, self.kotlin))
                .collect(),
        }
    }
}

/// One method `members` has taken: where it is declared, and its
/// signature once a later method of the same name asks for it.
struct TakenMethod<'db> {
    declarer: TypeId<'db>,
    index: u32,
    signature: Option<Signature<'db>>,
}

/// The candidates `members` has taken, by what makes a member the same one
/// a subtype redeclares: a method by its name and signature, so that
/// `put(int)` and `put(long)` are two members and an override is one, and
/// any other member by its name. A method's signature is read only when a
/// second method of its name comes, since most names have one method.
#[derive(Default)]
struct Taken<'db> {
    values: FxHashSet<SmolStr>,
    methods: FxHashMap<SmolStr, Vec<TakenMethod<'db>>>,
}

impl<'db> Taken<'db> {
    /// Records the field, property or enum constant `label`, and says
    /// whether it is new.
    fn insert_value(&mut self, label: &SmolStr) -> bool {
        self.values.insert(label.clone())
    }

    /// Records the method `label` at `index` of `declarer`, and says
    /// whether it is new rather than an override of one already taken.
    fn insert_method(
        &mut self,
        site: &Site<'db>,
        label: &SmolStr,
        declarer: TypeId<'db>,
        index: u32,
    ) -> bool {
        let seen = self.methods.entry(label.clone()).or_default();
        let signature = if seen.is_empty() {
            None
        } else {
            let mine = site.signature(declarer, index);
            for earlier in seen.iter_mut() {
                let theirs = earlier
                    .signature
                    .get_or_insert_with(|| site.signature(earlier.declarer, earlier.index));
                if mine.redeclares(theirs, site.db) {
                    return false;
                }
            }
            Some(mine)
        };
        seen.push(TakenMethod {
            declarer,
            index,
            signature,
        });
        true
    }
}

/// The members of `owner` and its supertypes a receiver can reach from the
/// cursor at `at`: the static ones after a type, the instance ones after a
/// value, both for a method reference (`statics` is `None`).
pub(super) fn members<'db>(
    request: &super::Site<'db>,
    owner: TypeId<'db>,
    statics: Option<bool>,
) -> Vec<CompletionItem> {
    let access = &request.access;
    let (db, file, view) = (access.db, access.file, access.view);
    let kotlin = file.language(db) != Language::Java;
    let site = Site {
        db,
        file,
        receiver: owner,
        kotlin,
        imports: OnceCell::new(),
    };
    let mut out = Vec::new();
    let singleton = kotlin
        && matches!(
            type_decl(db, view, owner).kind(db),
            vlie_declaration_types::DeclKind::Object
                | vlie_declaration_types::DeclKind::CompanionObject
        );
    let mut taken = Taken::default();
    for (depth, tid) in std::iter::once(owner)
        .chain(member_supertypes(db, view, owner))
        .enumerate()
    {
        let base = if depth == 0 { 40 } else { 35 };
        // One lookup of the declaration answers for all its private members.
        let private = LazyCell::new(|| access.reaches_private(tid));
        let reaches = |visibility| visibility != Visibility::Private || *private;
        if is_body_class(db, tid) {
            let Some(items) = vlie_hir_queries::local_or_anon_members(db, tid) else {
                continue;
            };
            for (index, item) in (0u32..).zip(items.iter()) {
                let Some((mut completed, visibility)) =
                    local_or_anon_member_item(access, tid, index, item, statics, kotlin)
                else {
                    continue;
                };
                let new = reaches(visibility)
                    && if completed.kind == CompletionKind::Method {
                        taken.insert_method(&site, &completed.label, tid, index)
                    } else {
                        taken.insert_value(&completed.label)
                    };
                if new {
                    completed.score += base;
                    score_declared(request, &mut completed, MemberId::new(tid, index), item);
                    out.push(completed);
                }
            }
            continue;
        }
        let object =
            tid.is(db, WellKnownType::JavaLangObject) || tid.is(db, WellKnownType::KotlinAny);
        let decl = type_decl(db, view, tid);
        for member in decl.members(db).iter() {
            if matches!(member.kind, MemberDeclKind::Constructor { .. })
                || !reaches(member.visibility)
                || (member.visibility != Visibility::Private && !access.member(owner, tid, member))
            {
                continue;
            }
            let is_static = member.modifiers.contains(Modifiers::STATIC)
                || matches!(member.kind, MemberDeclKind::EnumConstant);
            if let Some(want_static) = statics
                && (want_static && !singleton) != is_static
            {
                continue;
            }
            let id = MemberId::new(tid, member.member_index);
            let Some(mut item) = member_item(db, view, id, kotlin) else {
                continue;
            };
            let new = if item.kind == CompletionKind::Method {
                taken.insert_method(&site, &item.label, tid, member.member_index)
            } else {
                taken.insert_value(&item.label)
            };
            if !new {
                continue;
            }
            item.score += base;
            score_member(request, &mut item, id);
            if object {
                item.score -= 30;
            }
            out.push(item);
        }
    }
    out
}

/// Completion item and declared visibility of one member of a local or
/// anonymous class (`vlie_hir_queries::local_or_anon_members`), which `vlie-declaration-index`'s
/// `type_decl` cannot index directly because `vlie-declaration-index` sits below
/// `vlie-hir-queries`.
fn local_or_anon_member_item<'db>(
    access: &Access<'db>,
    owner: TypeId<'db>,
    index: u32,
    member: &MemberItem,
    statics: Option<bool>,
    kotlin: bool,
) -> Option<(CompletionItem, Visibility)> {
    let db = access.db;
    let id = MemberId::new(owner, index);
    let (label, kind, detail, snippet, deprecated, is_static, symbol, visibility) = match member {
        MemberItem::Method(f) => {
            let params: Vec<(Option<String>, TypeRef)> = f
                .params
                .iter()
                .map(|p| (Some(p.name.as_str().to_owned()), p.type_ref.clone()))
                .collect();
            let shown = parameter_texts(db, access.view, id, &params, kotlin);
            let snippet = method_snippet(f.name.as_str(), &params, kotlin);
            let returns = f.return_type.as_ref().map(|t| type_ref_text(t, kotlin));
            let detail = match returns {
                Some(r) if kotlin => format!("({}): {r}", shown.join(", ")),
                Some(r) => format!("{r} ({})", shown.join(", ")),
                None => format!("({})", shown.join(", ")),
            };
            (
                SmolStr::new(f.name.as_str()),
                CompletionKind::Method,
                Some(detail),
                Some(snippet),
                f.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
                f.modifiers.contains(Modifiers::STATIC),
                DefKind::Function(id),
                f.visibility,
            )
        }
        MemberItem::Field(f) => (
            SmolStr::new(f.name.as_str()),
            CompletionKind::Field,
            Some(type_ref_text(&f.type_ref, kotlin)),
            None,
            f.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            f.modifiers.contains(Modifiers::STATIC),
            DefKind::Field(id),
            f.visibility,
        ),
        MemberItem::Property(p) => (
            SmolStr::new(p.name.as_str()),
            CompletionKind::Property,
            p.type_ref.as_ref().map(|t| type_ref_text(t, kotlin)),
            None,
            p.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            p.modifiers.contains(Modifiers::STATIC),
            DefKind::Property(id),
            p.visibility,
        ),
        MemberItem::EnumConstant(c) => (
            SmolStr::new(c.name.as_str()),
            CompletionKind::EnumMember,
            None,
            None,
            c.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            true,
            DefKind::Field(id),
            Visibility::Public,
        ),
        MemberItem::Constructor(_)
        | MemberItem::Initializer(_)
        | MemberItem::Nested(_)
        | MemberItem::TypeAlias(_) => {
            return None;
        }
    };
    if statics.is_some_and(|want_static| want_static != is_static) {
        return None;
    }
    Some((
        CompletionItem {
            label,
            kind,
            detail,
            snippet,
            import: None,
            insert: None,
            deprecated,
            target: def_target(db, &symbol),
            symbol: SymbolId::of(db, &symbol),
            remove: None,
            stub: None,
            score: 0,
        },
        visibility,
    ))
}
