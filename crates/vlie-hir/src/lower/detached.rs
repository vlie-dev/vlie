// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bodies that no file holds yet, lowered in the scope of a declaration
//! that a file does hold.

use std::sync::Arc;

use vlie_parser::SyntaxNode;

use super::{LoweringCtx, entry, lower_kotlin};
use crate::{BodySites, BodyWithSourceMap, FunctionLoc};

/// A lowered body whose ids no query of its function shares, with the
/// syntax sites that inference reads of it. Its ranges are those of the tree
/// it was lowered from.
#[derive(Clone)]
pub struct DetachedBody<'db> {
    /// The body, its source map and its scopes.
    pub body: Arc<BodyWithSourceMap<'db>>,
    /// The sites of that body.
    pub sites: Arc<BodySites<'db>>,
}

/// Lower the Kotlin function `function`, the root of a tree of its own or a
/// child of one, as a body of the declared function `func`: its names mean
/// what they mean in `func`. `function` has a block for its body.
pub fn lower_detached_kotlin_function<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    function: &SyntaxNode,
) -> DetachedBody<'db> {
    let mut ctx = LoweringCtx::new(db, func);
    let (params, body) = entry::lower_kotlin_member(&mut ctx, function, false, None, || None);
    let body = ctx.finish(params, body);
    let root = function
        .ancestors()
        .last()
        .unwrap_or_else(|| function.clone());
    let kotlin = lower_kotlin::sites::record(
        &body.body,
        &body.source_map,
        &root,
        rowan::TextSize::default(),
    );
    DetachedBody {
        body: Arc::new(body),
        sites: Arc::new(BodySites {
            kotlin,
            ..BodySites::default()
        }),
    }
}
