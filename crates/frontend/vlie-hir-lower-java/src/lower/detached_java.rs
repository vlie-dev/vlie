// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Java expression that no file holds yet, such as an argument that a
//! refactoring is about to write, lowered in the scope of a declaration.

use std::sync::Arc;

use vlie_parse_queries::SyntaxNode;

use super::{DetachedBody, LoweringCtx, lower_java};
use crate::{BodySites, FunctionLoc};

/// Lower the Java expression `value`, a node of a tree of its own, as the
/// whole body of the declared function `func`: its names mean what they mean
/// in the class of `func`, whose parameters and locals aren't in scope.
pub fn lower_detached_java_expression<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    value: &SyntaxNode,
) -> DetachedBody<'db> {
    let mut ctx = LoweringCtx::new(db, func);
    let lowered = lower_java::expr::lower_expr(&mut ctx, value);
    let body = ctx.finish(Box::new([]), Some(lowered));
    let root = value.ancestors().last().unwrap_or_else(|| value.clone());
    let java = lower_java::sites::record(
        &body.body,
        &body.source_map,
        &root,
        rowan::TextSize::default(),
    );
    DetachedBody {
        body: Arc::new(body),
        sites: Arc::new(BodySites {
            java,
            ..BodySites::default()
        }),
    }
}
