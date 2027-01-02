// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves member types through the receiver and its instantiated supertypes.

use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_inference_member_attribution::member_access_and_type_resolution::local_or_anon_member_type;
use vlie_inference_type_attribution::member_type_projection::top_level_fn_return_type;
use vlie_inference_type_lookup::body_scope_type_lookup::resolve_member_type_ref;

/// Member type from index.
pub fn member_type_from_index<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> InferTy<'db> {
    use vlie_item_tree::MemberItem;
    // Method returns go through the owner-aware candidate reader so generic
    // method type parameters shadow the declaring class's across source,
    // bytecode, and local/anonymous owners (JLS 6.4.1).
    if let Some(ret) =
        crate::candidate_constraints::declared_method_return(ctx, owner, member_index)
    {
        return InferTy::Resolved(ret);
    }
    let owner_fqn = owner.fqn(ctx.db);
    let file_id = match owner.origin(ctx.db) {
        DeclOrigin::Source(f) => f,
        // A local or anonymous class has no declaration a `DeclProvider`
        // serves; its member at the index name resolution gave is read off
        // its own declaration, in the file that declares it, which is the
        // calling body's (JLS 6.3).
        _ if vlie_hir_queries::is_local_or_anonymous(ctx.db, owner) => {
            return local_or_anon_member_type(ctx, owner, member_index);
        }
        _ => {
            // A class file's non-method member (field or property) typed by
            // one of its class's type variables names that variable, as a
            // source member's does.
            let decl = ctx.type_decl(owner);
            let kotlin = ctx.view.source_view() == vlie_declaration_index::SourceView::Declared;
            let ty = kotlin
                .then(|| decl.kotlin_return_type(member_index))
                .flatten()
                .or_else(|| decl.member_type_ref(ctx.db, member_index));
            return match ty {
                Some(type_ref) => {
                    let resolved =
                        vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner_for_reader(
                            ctx.db,
                            ctx.fim(),
                            &type_ref,
                            Some(owner),
                            ctx.file,
                        );
                    let canonical = vlie_inference_context::context::canonicalize_type_in_view(
                        ctx.db, ctx.view, resolved,
                    );
                    InferTy::Resolved(vlie_type_nullability_java::enhance_java_field_type(
                        ctx.nullability_scope(),
                        owner,
                        member_index,
                        canonical,
                    ))
                }
                None => ctx.error_ty(),
            };
        }
    };
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return ctx.error_ty();
    };
    let tree = ctx.declarations(sf);
    // The member's own declared type must resolve against *its* file's
    // imports, not the calling site's — a type imported (or, for a nested
    // type, only reachable) in the declaring file alone would otherwise
    // resolve to `Type::Error` from the caller's side, as a candidate's
    // parameter types are read in their declaring file.
    let owner_fim = vlie_name_resolution::file_import_map(ctx.db, sf);
    // A member of a Kotlin source file's facade is a top-level declaration
    // (ADR-0453).
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        return match tree.items.get(member_index as usize) {
            Some(vlie_item_tree::Item::Property(p)) => InferTy::Resolved(
                match vlie_inference_member_attribution::property_cycles::read_type_ref(
                    ctx, None, file_id, p,
                ) {
                    Some(tr) => Some(resolve_member_type_ref(ctx, owner, &owner_fim, tr)),
                    None => {
                        vlie_inference_type_lookup::property_type_inference::inferred_property_type(
                            ctx,
                            sf,
                            &vlie_hir_queries::ItemLoc::top_level(member_index),
                            0,
                            p,
                        )
                    }
                }
                .unwrap_or_else(|| Type::new_error(ctx.db)),
            ),
            Some(vlie_item_tree::Item::Function(_)) => {
                top_level_fn_return_type(ctx, file_id, member_index)
            }
            _ => ctx.error_ty(),
        };
    }
    let Some(loc) = vlie_declaration_index::locate_class_path(tree, &owner_fqn.class_path) else {
        return ctx.error_ty();
    };
    let Some(cls) = vlie_declaration_index::navigate_class_item(tree, &loc) else {
        return ctx.error_ty();
    };
    if member_index == vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX {
        let decl = ctx.type_decl(owner);
        return match decl.member_type_ref(ctx.db, member_index) {
            Some(type_ref) => {
                let resolved =
                    vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner_for_reader(
                        ctx.db,
                        ctx.fim(),
                        &type_ref,
                        Some(owner),
                        ctx.file,
                    );
                InferTy::Resolved(vlie_inference_context::context::canonicalize_type_in_view(
                    ctx.db, ctx.view, resolved,
                ))
            }
            None => ctx.error_ty(),
        };
    }
    if cls.members.len() <= member_index as usize {
        return ctx.error_ty();
    }
    let member = &cls.members[member_index as usize];
    match member {
        MemberItem::Field(f) => {
            let resolved =
                vlie_inference_receiver_lookup::property_declarations::omitted_member_type(
                    ctx,
                    owner,
                    member_index,
                    &f.type_ref,
                )
                .unwrap_or_else(|| resolve_member_type_ref(ctx, owner, &owner_fim, &f.type_ref));
            InferTy::Resolved(vlie_type_nullability_java::enhance_java_field_type(
                ctx.nullability_scope(),
                owner,
                member_index,
                resolved,
            ))
        }
        MemberItem::Property(p) => {
            let ty = match vlie_inference_member_attribution::property_cycles::read_type_ref(
                ctx,
                Some(owner),
                file_id,
                p,
            ) {
                Some(tr) => Some(resolve_member_type_ref(ctx, owner, &owner_fim, tr)),
                None => {
                    vlie_inference_type_lookup::property_type_inference::inferred_property_type(
                        ctx,
                        sf,
                        &loc,
                        member_index,
                        p,
                    )
                }
            };
            InferTy::Resolved(ty.unwrap_or_else(|| Type::new_error(ctx.db)))
        }
        // An enum constant is a `public static final` field of its enum's own
        // type (JLS 8.9.3), with a class body or without one.
        MemberItem::EnumConstant(_) => InferTy::Resolved(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )),
        _ => ctx.error_ty(),
    }
}
