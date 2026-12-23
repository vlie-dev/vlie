// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K04002 `KInvisibleReference`: a `receiver.member` access resolves to a
//! member whose visibility forbids access at the use site.
//!
//! The access is found without expression inference, from a receiver whose
//! type is declared. Inference is read only to drop an access that is a call
//! another class's function answers: an extension, which stands in where the
//! receiver's own member isn't accessible.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_salsa::TypeId;

use crate::hir::HirFileCheck;
use crate::semantic::SemanticContext;
use crate::semantic::kotlin::visibility::{ReadDecision, read_decision, resolve_dot_member};

/// See the module documentation.
pub struct KotlinInvisibleReferenceCheck;

impl HirFileCheck for KotlinInvisibleReferenceCheck {
    fn name(&self) -> &'static str {
        "KotlinInvisibleReferenceCheck"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInvisibleReference]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        for node in cx
            .cst_root()
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::KT_DOT_EXPR)
        {
            let Some(hit) = resolve_dot_member(cx, &node) else {
                continue;
            };
            if let ReadDecision::Flag(cause) =
                read_decision(cx, &node, hit.owner, hit.member.visibility)
                && !call_reaches_another_class(cx, &node, hit.owner)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KInvisibleReference,
                    hit.name_token.text_range(),
                    [
                        hit.member_name.clone(),
                        SmolStr::new_static(cause),
                        hit.owner_name,
                    ],
                ));
            }
        }
    }
}

/// Whether `dot` is the callee of a call that inference resolved to a function
/// of a class other than `owner`: an extension, which answers a call where the
/// receiver's own member of the name isn't accessible.
fn call_reaches_another_class<'db>(
    cx: &SemanticContext<'db>,
    dot: &SyntaxNode,
    owner: TypeId<'db>,
) -> bool {
    let Some(call) = dot
        .parent()
        .filter(|parent| parent.kind() == SyntaxKind::KT_CALL_EXPR)
    else {
        return false;
    };
    let ptr = vlie_hir::CstPtr::new(call.text_range(), call.kind());
    cx.functions().into_iter().any(|func| {
        let body = vlie_hir::function_body(cx.db(), func);
        let Some(&call) = body.source_map.expr_map.get(&ptr) else {
            return false;
        };
        vlie_infer::inference(cx.db(), func)
            .call_resolutions
            .get(call)
            .is_some_and(|def| {
                matches!(def.kind, vlie_hir::DefKind::Function(member) if member.owner != owner)
            })
    })
}
