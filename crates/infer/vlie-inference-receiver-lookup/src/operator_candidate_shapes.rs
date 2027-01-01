// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Describes operator candidates and failed convention lookups.

use vlie_declaration_types::MemberDeclKind;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::CallCandidates;
use vlie_inference_context::state::Candidate;

/// What can take an operator call before its callback is typed.
#[derive(Default)]
pub struct Callable<'db> {
    /// The operator functions of the first level with one that takes it.
    pub operators: Option<CallCandidates<'db>>,
    /// The functions that lack only the modifier.
    pub plain: Option<CallCandidates<'db>>,
}

/// Hashable key for caching `Search::extension_candidate` per `Reached`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtensionCacheKey<'db> {
    Local(vlie_hir_queries::BindingId<'db>),
    Captured(
        vlie_hir_queries::FunctionLoc<'db>,
        vlie_hir_queries::BindingId<'db>,
    ),
    Member(TypeId<'db>, u32, Option<Type<'db>>),
    Extension(TypeId<'db>, u32, Option<Type<'db>>),
    TopLevelFn(vlie_core::FileId, u32),
}

/// The operator functions of a receiver that don't take a call's arguments.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Inapplicable {
    /// One member.
    OneMember,
    /// One extension.
    OneExtension,
    /// Several functions.
    Several,
}

/// What the members of a receiver's type say of a call none of them takes.
#[derive(Default)]
pub struct Missed<'db> {
    /// Whether one without the `operator` modifier takes it.
    pub plain: bool,
    /// One that would take it and that the body can't access.
    pub invisible: Option<ResolvedName<'db>>,
    /// The visible operator functions paired with whether argument mapping succeeded.
    pub members: Vec<(Candidate<'db>, bool)>,
}

/// Whether Kotlin code declares the method `member_index` of `owner`. A
/// Kotlin class file tells it by its metadata.
pub fn is_kotlin_function<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => ctx
            .db
            .lookup_file(file)
            .is_some_and(|file| file.language(ctx.db).is_kotlin()),
        DeclOrigin::Bytecode => ctx.type_decl(owner).kotlin_member(member_index).is_some(),
        // A body's own class, and the body is Kotlin.
        _ => true,
    }
}

/// Whether nothing is known of the type `ty`.
pub fn is_unknown<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    match ty {
        InferTy::Resolved(ty) => matches!(ty.kind(db), TypeKind::Error),
        InferTy::Var(_) => true,
        _ => false,
    }
}

/// The name of the method `member_index` of `owner` and the number of its
/// parameters.
pub fn method_shape<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<(smol_str::SmolStr, usize)> {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize)? {
            vlie_item_tree::MemberItem::Method(method) => {
                Some((method.name.as_str().into(), method.params.len()))
            }
            _ => None,
        };
    }
    let member = ctx.type_decl(owner).member(ctx.db, member_index)?;
    match &member.kind {
        MemberDeclKind::Method { params, .. } => Some((member.name.as_str().into(), params.len())),
        _ => None,
    }
}
