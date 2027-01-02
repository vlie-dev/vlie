// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The tokens of a file's declarations: all it shows other files, so every
//! block body is left out.

use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

/// Visit the kind and text of each token of `file`'s declarations, out of
/// the ones the declaration hash covers, so files of equal hash refer to
/// the same names. The package directive, the imports and the name each
/// declaration gives itself refer to nothing and are left out. A local of a
/// Kotlin expression that declares no function or class isn't told from a use,
/// so its name is visited too.
pub fn for_each_declaration_token(
    db: &dyn Db,
    file: SourceFile,
    mut visit: impl FnMut(SyntaxKind, &str),
) {
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    let refers_to_nothing = |kind| {
        matches!(
            kind,
            SyntaxKind::PACKAGE_DECL
                | SyntaxKind::KT_PACKAGE_DIRECTIVE
                | SyntaxKind::IMPORT_DECL
                | SyntaxKind::IMPORT_MODULE_DECL
                | SyntaxKind::KT_IMPORT_DIRECTIVE
                | SyntaxKind::NAME
                | SyntaxKind::KT_NAME
        )
    };
    let root = SyntaxNode::new_root(parse.green().clone());
    walk_declarations(&root, refers_to_nothing, |part| {
        if let DeclarationPart::Token(token) = part
            && !token.kind().is_trivia()
        {
            visit(token.kind(), token.text());
        }
    });
}

/// A part of a file's declarations.
pub enum DeclarationPart<'t> {
    /// The start of a node outside every body, or of an expanded stub's
    /// fragment.
    Enter(&'t SyntaxNode),
    /// The end of a node, one [`DeclarationPart::Enter`] didn't announce
    /// included.
    Leave(&'t SyntaxNode),
    /// A block body, in place of all it holds.
    Body,
    /// A token outside every body, trivia included.
    Token(&'t SyntaxToken),
}

/// Visit the declarations under `root`, the root of a diet tree, in source
/// order, without the nodes of a kind `left_out` accepts. A Kotlin stub that
/// can hold declarations is parsed on its own, so the bodies inside it are
/// told from the rest.
pub fn walk_declarations(
    root: &SyntaxNode,
    left_out: impl Fn(SyntaxKind) -> bool,
    mut visit: impl FnMut(DeclarationPart<'_>),
) {
    let mut walk = root.preorder_with_tokens();
    let mut pending = Vec::new();
    loop {
        let Some(event) = walk.next() else {
            let Some(previous) = pending.pop() else {
                break;
            };
            walk = previous;
            continue;
        };
        let element = match event {
            rowan::WalkEvent::Enter(element) => element,
            rowan::WalkEvent::Leave(element) => {
                if let rowan::NodeOrToken::Node(node) = &element {
                    visit(DeclarationPart::Leave(node));
                }
                continue;
            }
        };
        match element {
            rowan::NodeOrToken::Node(node) => {
                if left_out(node.kind()) {
                    walk.skip_subtree();
                } else if is_body(&node) {
                    visit(DeclarationPart::Body);
                    walk.skip_subtree();
                } else if let Some(fragment) =
                    vlie_parse_queries::parser::expand_kotlin_declaration_stub(&node)
                {
                    walk.skip_subtree();
                    pending.push(walk);
                    walk = fragment.preorder_with_tokens();
                } else {
                    visit(DeclarationPart::Enter(&node));
                }
            }
            rowan::NodeOrToken::Token(token) => visit(DeclarationPart::Token(&token)),
        }
    }
}

/// Whether `node` is the block body of a method, constructor or
/// initializer, which no other file can see into.
fn is_body(node: &SyntaxNode) -> bool {
    if !matches!(
        node.kind(),
        SyntaxKind::BLOCK | SyntaxKind::BLOCK_STUB | SyntaxKind::KT_BLOCK
    ) {
        return false;
    }
    node.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            SyntaxKind::METHOD_DECL
                | SyntaxKind::CONSTRUCTOR_DECL
                | SyntaxKind::INITIALIZER_BLOCK
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_INIT_BLOCK
                | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
        )
    })
}
