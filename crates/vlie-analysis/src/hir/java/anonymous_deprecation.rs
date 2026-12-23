// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J30001 `ForRemovalApiUse` and J30002 `DeprecatedApiUse` for the
//! superclass constructor an anonymous class's implicit constructor calls
//! (JLS 15.9.5.1), which its creation's overload resolution selects. javac
//! reports the use at the class body's `{` beside the creation's own at
//! `new`, and exempts a constructor of the outermost class the creation is
//! in.

use smol_str::format_smolstr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::Deprecation;
use vlie_salsa::DeclOrigin;

use crate::hir::HirFileCheck;
use crate::semantic::SemanticContext;
use crate::semantic::java::deprecation::{ident, is_type_declaration, qualified_name};
use crate::semantic::java::inheritance::anonymous_classes;

/// See the module documentation.
pub struct AnonymousConstructorDeprecationCheck;

impl HirFileCheck for AnonymousConstructorDeprecationCheck {
    fn name(&self) -> &'static str {
        "AnonymousConstructorDeprecationCheck"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ForRemovalApiUse,
            DiagnosticKind::DeprecatedApiUse,
        ]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let removal = cx.check_enabled(DiagnosticKind::ForRemovalApiUse);
        let ordinary = cx.check_enabled(DiagnosticKind::DeprecatedApiUse);
        if !removal && !ordinary {
            return;
        }
        let root = cx.cst_root();
        for anonymous in anonymous_classes(cx) {
            let body = vlie_hir::function_body(db, anonymous.declaring);
            let Some((creation, _)) = body.body.exprs.iter().find(|(_, e)| {
                matches!(e, vlie_hir::Expr::NewAnonymous { anonymous_type_id, .. }
                    if matches!(anonymous_type_id.origin(db),
                        DeclOrigin::Anonymous { anon_index, .. } if anon_index == anonymous.index))
            }) else {
                continue;
            };
            let inference = vlie_infer::inference(db, anonymous.declaring);
            let Some(vlie_hir::DefKind::Constructor(constructor)) = inference
                .constructor_resolution(creation)
                .map(|def| def.kind)
            else {
                continue;
            };
            let owner = constructor.owner;
            if !matches!(
                owner.origin(db),
                DeclOrigin::Source(_) | DeclOrigin::Bytecode
            ) {
                continue;
            }
            let kind = match cx
                .type_decl(owner)
                .member_deprecation(db, constructor.index)
            {
                Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
                Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
                _ => continue,
            };
            let outermost = |tid: vlie_salsa::TypeId<'_>| tid.fqn(db).class_path.first().cloned();
            let same_outermost = matches!(owner.origin(db), DeclOrigin::Source(f) if cx.declares(f))
                && root
                    .covering_element(anonymous.at)
                    .ancestors()
                    .filter(|a| is_type_declaration(a.kind()))
                    .last()
                    .and_then(|top| top.children().find(|c| c.kind() == SyntaxKind::NAME))
                    .and_then(|n| ident(&n))
                    .is_some_and(|top| Some(top) == outermost(owner));
            if same_outermost {
                continue;
            }
            let class = qualified_name(cx, owner);
            out.push(Diagnostic::with_args(
                kind,
                anonymous.at,
                [format_smolstr!("{class}()"), class],
            ));
        }
    }
}
