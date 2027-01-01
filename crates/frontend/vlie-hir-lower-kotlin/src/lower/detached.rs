// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin member lowering and detached body lowering (bodies that no file
//! holds yet, lowered in the scope of a declaration that a file does hold).

use std::sync::Arc;

use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::{DetachedBody, LoweringCtx, lower_kotlin};
use crate::{BodySites, BodyWithSourceMap, ExprId, FunctionLoc, PatId};

/// Lower the Kotlin declaration `node`, a function, a property with a value,
/// a secondary constructor or an enum entry, which `class` declares when it
/// is a member. `class_node` finds the class's own declaration, whose primary
/// constructor's parameters a property's initializer sees.
pub fn lower_kotlin_member<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    has_expression_body: bool,
    class: Option<&vlie_item_tree::ClassItem>,
    class_node: impl FnOnce() -> Option<SyntaxNode>,
) -> (Box<[PatId<'db>]>, Option<ExprId<'db>>) {
    use lower_kotlin::members;
    ctx.context_params = lower_kotlin::lower_context_params(ctx, node);
    let class_name = class.and_then(|c| c.name.as_ref()).map(|n| n.as_str());
    match node.kind() {
        SyntaxKind::KT_PROPERTY_DECL => {
            let params = class_node()
                .map(|class| members::lower_primary_constructor_params(ctx, &class))
                .unwrap_or_default();
            // The constructor's own body evaluates its defaults.
            ctx.param_defaults.clear();
            (params, members::lower_property_value(ctx, node))
        }
        SyntaxKind::KT_ENUM_ENTRY => {
            let entry = members::lower_enum_entry(ctx, node, class_name.unwrap_or_default());
            (Box::new([]), Some(entry))
        }
        SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
            let params = lower_kotlin::lower_params(ctx, node);
            // Without a primary constructor the header names the superclass
            // as it names an interface, with no arguments.
            let superclass =
                class.and_then(|c| c.superclass.as_ref().or_else(|| c.interfaces.first()));
            let body = members::lower_secondary_constructor(ctx, node, class_name, superclass);
            (params, body)
        }
        _ => {
            let params = lower_kotlin::lower_params(ctx, node);
            let body = lower_kotlin::lower_function_body(ctx, node, has_expression_body);
            ctx.source_map.implicit_return_anchor =
                lower_kotlin::implicit_return_anchor(node, has_expression_body);
            (params, body)
        }
    }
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
    let (params, body) = lower_kotlin_member(&mut ctx, function, false, None, || None);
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

/// Lower a detached Kotlin parameter list in the scope of `func`, with the
/// last parameter's default expression as the body's root. The caller owns
/// the syntax nodes and this operation does not enter a tracked query.
pub fn lower_kotlin_default<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    parameters: impl IntoIterator<Item = SyntaxNode>,
) -> Option<BodyWithSourceMap<'db>> {
    let mut ctx = LoweringCtx::new(db, func);
    let params: Box<[_]> = parameters
        .into_iter()
        .map(|parameter| lower_kotlin::lower_param(&mut ctx, &parameter))
        .collect();
    let &(parameter, default) = ctx.param_defaults.last()?;
    if params.last() != Some(&parameter) {
        return None;
    }
    Some(ctx.finish(params, Some(default)))
}
