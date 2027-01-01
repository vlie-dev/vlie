// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the declaration and receiver type of an extension member.

use vlie_hir_queries::{FunctionLoc, MemberId};
use vlie_item_tree::Item;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::DeclOrigin;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The function a source file declares as `name`, with that file.
use vlie_inference_context::utils::source_function;

/// What a top-level extension declares.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExtensionKind {
    /// `fun T.name()`.
    Function,
    /// `val T.name`.
    Property,
}

/// The class the extension `name`, from source or a class file, declares as
/// its receiver; `None` for one that names no class.
pub fn receiver_class<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    let library = match *name {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => ctx
            .type_decl(owner)
            .kotlin_receiver_type(member_index)
            .map(|written| (owner, member_index, written)),
        _ => None,
    };
    let class = match library {
        Some((owner, member_index, written)) => {
            if let Some(resolved) =
                vlie_type_relations::member_parameters::resolve_kotlin_member_type_ref(
                    ctx.db,
                    ctx.fim(),
                    owner,
                    member_index,
                    &written,
                )
            {
                match resolved.kind(ctx.db) {
                    TypeKind::Applied { base, .. } => *base,
                    _ => return None,
                }
            } else {
                vlie_name_resolution::resolve_type_ref_to_id(ctx.db, ctx.fim(), &written)?
            }
        }
        None => {
            let (file, function) = source_function(ctx, name)?;
            let receiver = function.receiver_type.as_ref()?;
            let imports = vlie_name_resolution::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
            match *name {
                ResolvedName::Member { owner, .. }
                | ResolvedName::Extension {
                    receiver: owner, ..
                } if !ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) => {
                    let fqn = owner.fqn(ctx.db);
                    vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
                        ctx.db,
                        &imports,
                        receiver,
                        &fqn.class_path,
                    )?
                }
                _ => vlie_name_resolution::resolve_type_ref_to_id(ctx.db, &imports, receiver)?,
            }
        }
    };
    Some(vlie_type_hierarchy::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        class,
        Nullability::Unknown,
    ))
}

/// The declared type of a non-extension top-level Kotlin property, or `None`
/// when it cannot be read.
pub fn top_level_property_type<'db>(
    ctx: &InferenceContext<'db>,
    member: MemberId<'db>,
) -> Option<Type<'db>> {
    let db = ctx.db;
    match member.owner.origin(db) {
        DeclOrigin::Source(file) => {
            let src = db.lookup_file(file)?;
            let tree = ctx.declarations(src);
            let Item::Property(prop) = tree.items.get(member.index as usize)? else {
                return None;
            };
            if let Some(type_ref) = &prop.type_ref {
                let imports = vlie_name_resolution::file_import_map(db, src);
                return Some(vlie_inference_context::context::resolve_type_ref_impl(
                    db, &imports, type_ref,
                ));
            }
            let loc = FunctionLoc::of_member(
                db,
                file,
                vlie_declaration_types::ItemLoc::top_level(member.index),
                0,
            );
            vlie_inference_interface::body_inference_hooks::property_type_from_body(db, loc)
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(member.owner);
            let type_ref = decl
                .kotlin_return_type(member.index)
                .or_else(|| decl.member_type_ref(db, member.index))?;
            vlie_type_relations::member_parameters::resolve_kotlin_member_type_ref(
                db,
                ctx.fim(),
                member.owner,
                member.index,
                &type_ref,
            )
            .or_else(|| {
                Some(vlie_inference_context::context::resolve_type_ref_impl(
                    db,
                    ctx.fim(),
                    &type_ref,
                ))
            })
        }
        _ => None,
    }
}
