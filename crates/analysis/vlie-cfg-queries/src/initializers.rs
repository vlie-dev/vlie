// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Liveness across a Java class's initializers (JLS 8.6, 8.7, 14.22).
//!
//! javac's `Flow.AliveAnalyzer.visitClassDef` analyzes a class's static
//! initializers, its static field declarations and `static` blocks in source
//! order, then its instance initializers, and carries its liveness from each
//! to the next. A block that leaves it dead is one that can't complete
//! normally (`J20002`). The initializer after a dead one is unreachable
//! (`J20001`), after which javac takes the code as reachable again.

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, FunctionLoc, file_functions, function_body, is_initializer};
use vlie_inference_bodies::inference;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use crate::flow::expr_range;

/// The `J20001` and `J20002` diagnostics of the initializers of every class
/// of a Java `file`, classes declared inside bodies included.
pub(crate) fn java_initializer_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    // Whether liveness outlives each initializer block, by the range of the
    // block.
    let completes: FxHashMap<TextRange, bool> = file_functions(db, file)
        .into_iter()
        .filter(|&func| is_initializer(db, func))
        .filter_map(|func| block_completion(db, file, func))
        .collect();
    let mut out = Vec::new();
    // Only a block can leave liveness dead.
    if completes.values().all(|&completes| completes) {
        return out;
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let mut classes = FxHashSet::default();
    for block in root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::INITIALIZER_BLOCK)
    {
        if let Some(class) = block.parent()
            && classes.insert(class.text_range())
        {
            class_initializers(&class, &completes, &mut out);
        }
    }
    out
}

/// The range of the block of the initializer `func` and whether javac's
/// liveness outlives it, or `None` for a block that didn't parse, which is left
/// to complete.
fn block_completion<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    func: FunctionLoc<'db>,
) -> Option<(TextRange, bool)> {
    let bwsm = function_body(db, func);
    if bwsm
        .body
        .exprs
        .iter()
        .any(|(_, e)| matches!(e, Expr::Missing))
    {
        return None;
    }
    let range = expr_range(&bwsm.source_map, bwsm.body.body_expr?)?
        + vlie_hir_queries::body_base_offset(db, func);
    let infer = inference(db, func);
    let fim = vlie_name_resolution::file_import_map(db, file);
    let exhaustive = infer.java_exhaustive_switches().iter().copied().collect();
    let alive =
        vlie_name_resolution::completion::body_ends_alive(db, &fim, func, &bwsm, &exhaustive);
    Some((range, alive))
}

/// Walks the initializers of the class whose members `class` holds, in the
/// order javac analyzes them.
fn class_initializers(
    class: &SyntaxNode,
    completes: &FxHashMap<TextRange, bool>,
    out: &mut Vec<Diagnostic>,
) {
    let mut dead = false;
    for is_static in [true, false] {
        for member in class.children() {
            // javac declares one variable per declarator, so the first of a
            // field declaration is the one it reaches.
            let (range, block) = match member.kind() {
                SyntaxKind::FIELD_DECL if has_static_modifier(&member) == is_static => {
                    let Some(name) = first_declarator_name(&member) else {
                        continue;
                    };
                    (name, None)
                }
                SyntaxKind::INITIALIZER_BLOCK if has_static_keyword(&member) == is_static => (
                    member.text_range(),
                    member.children().find(|c| c.kind() == SyntaxKind::BLOCK),
                ),
                _ => continue,
            };
            let unreachable = std::mem::take(&mut dead);
            if unreachable {
                out.push(Diagnostic::new(DiagnosticKind::UnreachableStatement, range));
            }
            if let Some(block) = block
                && completes.get(&block.text_range()) == Some(&false)
            {
                dead = true;
                // javac keeps one diagnostic at a position, the first.
                if !unreachable {
                    out.push(Diagnostic::new(
                        DiagnosticKind::InitializerCannotCompleteNormally,
                        range,
                    ));
                }
            }
        }
    }
}

fn has_static_keyword(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::STATIC_KW)
}

fn has_static_modifier(field: &SyntaxNode) -> bool {
    field
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|modifiers| has_static_keyword(&modifiers))
}

fn first_declarator_name(field: &SyntaxNode) -> Option<TextRange> {
    field
        .children()
        .find(|c| c.kind() == SyntaxKind::DECLARATOR)?
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)?
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text_range())
}
