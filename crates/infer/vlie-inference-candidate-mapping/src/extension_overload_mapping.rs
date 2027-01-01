// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maps extension overloads that accept the given receiver and its type arguments.

use vlie_hir_queries::{FunctionLoc, MemberId};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, DeclOrigin};
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::receiver_reachability::Reached;

/// The function a source file declares as `name`, with that file.
use vlie_inference_candidate_preparation::extension_candidate::declared_candidate;
use vlie_inference_receiver_lookup::extension_declarations::ExtensionKind;

/// An extension a call through a receiver can select, with what the receiver
/// says about its type parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionOverload<'db> {
    /// The extension, a member of a file's facade or of a class.
    pub member: MemberId<'db>,
    /// The argument the receiver decides for each of its type parameters.
    pub receiver_type_args: Box<[Option<Type<'db>>]>,
}

/// Which of the top-level `extensions` a value of type `receiver` can call
/// from the body of `func`, one answer for each, in their order: each by its
/// declared receiver type, type parameters, bounds and nullability, as a call
/// solves them. A receiver that can be null fits only an extension whose
/// receiver admits `null`.
pub fn extensions_accepting<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    receiver: Type<'db>,
    extensions: &[(MemberId<'db>, ExtensionKind)],
) -> Vec<bool> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return vec![false; extensions.len()];
    };
    let body = vlie_hir_queries::function_body(db, func);
    let ctx = InferenceContext::new(
        db,
        func,
        body,
        vlie_name_resolution::file_import_map(db, file),
    );
    extensions
        .iter()
        .map(|&(member, kind)| {
            let name = ResolvedName::Member {
                owner: member.owner,
                member_index: member.index,
            };
            let candidate = match kind {
                ExtensionKind::Function => {
                    Candidate::extension_function(&ctx, &name, Site::Declared)
                }
                ExtensionKind::Property => Candidate::extension_property(&ctx, &name, None),
            };
            candidate.is_some_and(|candidate| {
                vlie_inference_overload_applicability::delegate_receiver_solving::receiver_solution(
                    &ctx, &candidate, receiver,
                )
                .is_some()
            })
        })
        .collect()
}

/// `member` as an overload of a call on `receiver`, `None` when it is no
/// extension that takes the receiver.
pub fn overload<'db>(
    ctx: &InferenceContext<'db>,
    member: MemberId<'db>,
    receiver: Type<'db>,
) -> Option<ExtensionOverload<'db>> {
    let name = match member.owner.origin(ctx.db) {
        // A source file's facade numbers its members as the file's items.
        DeclOrigin::Source(file) if ctx.type_decl(member.owner).is_kotlin_file_facade(ctx.db) => {
            ResolvedName::TopLevelFn {
                file,
                item_index: member.index,
            }
        }
        _ => ResolvedName::Member {
            owner: member.owner,
            member_index: member.index,
        },
    };
    Some(ExtensionOverload {
        member,
        receiver_type_args: receiver_type_args(ctx, &name, receiver)?,
    })
}

/// The argument a receiver of type `receiver` decides for each type parameter
/// of the extension `name`, `None` when it is no extension that takes the
/// receiver. One whose receiver type can't be told takes any.
pub fn receiver_type_args<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    receiver: Type<'db>,
) -> Option<Box<[Option<Type<'db>>]>> {
    let candidate = declared_candidate(ctx, name, Site::Declared)?;
    let (formal, own) = (candidate.extended?, candidate.type_params);
    let type_args = if formal.has_error(ctx.db) {
        own.iter()
            .flat_map(|own| own.names.iter())
            .map(|_| None)
            .collect()
    } else {
        vlie_inference_overload_applicability::delegate_receiver_solving::solve_receiver(
            ctx,
            formal,
            own.as_ref(),
            receiver,
        )?
        .into_iter()
        .map(|(ty, informed)| informed.then_some(ty))
        .collect()
    };
    Some(type_args)
}

/// Whether the extension function `name`, found for the class of `receiver`,
/// takes a value of that type: null where the value may be null, and a value
/// of no class type, which name lookup finds every extension for.
pub fn takes_value<'db>(
    ctx: &InferenceContext<'db>,
    name: &Reached<'db>,
    receiver: Type<'db>,
) -> bool {
    if matches!(receiver.kind(ctx.db), TypeKind::Applied { .. })
        && receiver.nullability(ctx.db) != Nullability::Nullable
    {
        return true;
    }
    match Candidate::extension_function(ctx, name, name.site(ctx)) {
        Some(function) => {
            vlie_inference_overload_applicability::delegate_receiver_solving::receiver_solution(
                ctx, &function, receiver,
            )
            .is_some()
        }
        None => receiver_type_args(ctx, name, receiver).is_some(),
    }
}
