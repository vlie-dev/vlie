// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-level (member) delegated-property operator-convention resolution —
//! `K16007` `KDelegatedPropertyMemberOperatorMissing`, `K16016` and `K16017`, the
//! member-property generalization of [`super::delegate`]'s local-delegate check
//! (`K16006`, `K16014`, `K16015`).
//!
//! `vlie_hir::function_body` of a `FunctionLoc::class_init` address lowers a
//! Kotlin class's property declarations and `init` blocks into a real
//! `BodyWithSourceMap` —
//! the same HIR body shape as a function body, with the primary-constructor
//! parameters as the body's params — but nothing had ever run the
//! expression-typing walk over it before this card. Running the *full* walk
//! (`walk::walk_body`) over that body would type-check and validate every
//! member initializer in the class against every inference-walk diagnostic at
//! once, a broad, previously-unvetted change with real risk of surfacing
//! unrelated false positives across the whole corpus. Instead, this module
//! types **only** the delegate subexpression of each `by <expr>` member
//! property, via [`super::expr::infer_expr`] scoped to that one `ExprId`, and
//! then runs the same `getValue`/`setValue`/`provideDelegate` contract check
//! [`super::delegate::check_delegate_contract`] already applies to local
//! delegates. No other member initializer, and no other inference-walk
//! diagnostic, is ever evaluated by this pass.
//!
//! Scope notes:
//! - Only direct members of **top-level** classes are covered — nested-class
//!   members are not yet enumerated by [`vlie_hir::file_functions`] either
//!   (tracked by #202), and this pass inherits the same limitation.
//! - The primary-constructor parameters are bound to fresh, unconstrained
//!   inference variables rather than their declared types: this check only
//!   needs the delegate expression's *own* resolved type (to look up
//!   `getValue`/`setValue`/`provideDelegate` on it), not the params'
//!   individual types, so guessing them would add risk for no benefit.
//! - A delegate expression referencing an *earlier property* of the same
//!   class (`val a = 1; val b by Delegate(a)`) is out of scope: this pass
//!   does not bind sibling property bindings, so `a` resolves as unknown and
//!   the soundness bottom (`OperatorLookup`'s unresolved-type case) applies —
//!   under-reporting, never a false positive. General member-property type
//!   inference (typing every property's own declared/inferred type so it is
//!   visible to the rest of the body) remains out of scope for this card.

use std::sync::Arc;

use vlie_common::Diagnostic;
use vlie_def::{Item, queries::item_tree};
use vlie_hir::{Expr, FunctionLoc, ItemLoc, Stmt, function_body};
use vlie_resolve::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile};

use crate::context::InferenceContext;

use super::delegate::{DelegateContractKinds, check_delegate_contract};
use super::expr::infer_expr;
use super::flow::infer_pat;

/// `K16007` diagnostics for every class-level delegated property in `file`.
pub(crate) fn member_delegate_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    if !matches!(
        file_import_map(db, file).language,
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) {
        return Vec::new();
    }

    let tree = item_tree(db, file);
    let file_id = file.file_id(db);
    let fim = file_import_map(db, file);
    let mut out = Vec::new();

    for (top_idx, item) in tree.items.iter().enumerate() {
        if !matches!(item, Item::Class(_)) {
            continue;
        }
        let func = FunctionLoc::class_init(db, file_id, ItemLoc::top_level(top_idx as u32));
        let bwsm = function_body(db, func);
        let Some(body_expr) = bwsm.body.body_expr else {
            continue;
        };
        let Expr::Block { stmts, .. } = &bwsm.body.exprs[body_expr] else {
            continue;
        };

        for &stmt_id in stmts.iter() {
            let Stmt::Let {
                delegate: Some(delegate_expr),
                is_mutable,
                ..
            } = bwsm.body.stmts[stmt_id]
            else {
                continue;
            };

            let mut ctx = InferenceContext::new(db, func, Arc::clone(&bwsm), Arc::clone(&fim));
            // Bind the primary-constructor params to fresh, unconstrained vars
            // (see module docs) so a delegate expression referencing one
            // (`by Delegate(n)`) still resolves its own receiver type.
            for &pat_id in bwsm.body.params.iter() {
                let var = ctx.table.fresh_var();
                infer_pat(&mut ctx, pat_id, var);
            }
            infer_expr(&mut ctx, delegate_expr);
            check_delegate_contract(
                &mut ctx,
                delegate_expr,
                is_mutable,
                DelegateContractKinds::MEMBER,
            );
            out.append(&mut ctx.in_progress.diagnostics);
        }
    }

    out
}
