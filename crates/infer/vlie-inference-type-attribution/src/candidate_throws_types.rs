// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines the thrown types of an invocation candidate.

use vlie_salsa::{DeclOrigin, TypeId};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::member_parameters::{DeclaredSignature, declared_signature};

/// The receiver of a call through an expression or a type, as the class
/// whose member is looked up sees it.
use vlie_inference_receiver_lookup::candidate_signatures::thrown_names;

/// The indices of `class_params`, the type parameters of `class`, that a
/// member's `throws` clause names, when `class` reaches this compilation as a
/// class file; none for a class the compilation reads from source, its own or
/// one on its source path, and none in Kotlin, which has no `throws` bound.
///
/// JLS 18.1.3 gives the `throws` bound only to a type parameter of the
/// invoked method, so a diamond's class parameter never takes it. javac
/// follows that for a source declaration (`MemberEnter` marks a variable the
/// method itself declares), but its class reader marks every variable a
/// member's signature throws, the class's included. A diamond of a class
/// from a jar or another module then infers `RuntimeException` where the
/// same source in one compilation infers `Exception`.
pub fn class_file_thrown_params<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    class_params: &[vlie_declaration_types::TypeParamDecl],
) -> Vec<u16> {
    // A thrown type variable is a subtype of `Throwable` (JLS 8.4.6), so it
    // has a bound, which most class parameters don't.
    if !vlie_inference_context::utils::is_java(ctx)
        || class_params.iter().all(|p| p.bounds.is_empty())
    {
        return Vec::new();
    }
    let class_file = match class.origin(ctx.db) {
        DeclOrigin::Bytecode => true,
        DeclOrigin::Source(file) => {
            !vlie_declaration_index::reads_from_source(ctx.db, ctx.file, file)
        }
        _ => false,
    };
    if !class_file {
        return Vec::new();
    }
    let mut thrown = vec![false; class_params.len()];
    let mut remaining = class_params.len();
    for member in ctx.type_decl(class).members(ctx.db).iter() {
        if !matches!(
            member.kind,
            vlie_declaration_types::MemberDeclKind::Method { .. }
                | vlie_declaration_types::MemberDeclKind::Constructor { .. }
        ) {
            continue;
        }
        let Some(signature) = declared_signature(ctx.db, ctx.view, class, member.member_index)
        else {
            continue;
        };
        for name in thrown_names(&signature) {
            // A type parameter of the member shadows the class's (JLS 6.4.1).
            if signature.type_params.iter().any(|(own, _)| own == name) {
                continue;
            }
            if let Some(index) = class_params.iter().position(|p| p.name.as_str() == name)
                && !thrown[index]
            {
                thrown[index] = true;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
        if remaining == 0 {
            break;
        }
    }
    thrown
        .into_iter()
        .enumerate()
        .filter_map(|(i, t)| t.then(|| u16::try_from(i).ok()).flatten())
        .collect()
}

/// The indices of the type parameters of `signature` its `throws` clause
/// names (JLS 18.1.3), a source file writing the bare name and a class file
/// a type variable.
pub fn throws_type_params(signature: &DeclaredSignature) -> Vec<u16> {
    let named: Vec<&str> = thrown_names(signature).collect();
    signature
        .type_params
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| named.contains(&name.as_str()))
        .filter_map(|(i, _)| u16::try_from(i).ok())
        .collect()
}
