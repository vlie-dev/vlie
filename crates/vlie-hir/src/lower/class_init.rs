// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class initialization ordering — the source-order sequence of a Kotlin class's
//! property declarations and `init` blocks.
//!
//! This is the structural input the (forthcoming) constructor control-flow graph
//! walks to decide which properties are definitely assigned before the primary
//! constructor returns (Cap 5). Property initializers and `init` blocks run in
//! declaration order, so the order captured here is load-bearing: a property read
//! from an `init` block is only safe if a preceding step assigned it. This is a
//! pure function of the class body's CST — no types, no name resolution.

use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

/// One step in a class's initialization sequence, in source order.
#[derive(Debug, Clone)]
pub enum ClassInitStep {
    /// A property declaration in the class body. `has_initializer` is true when
    /// the property supplies its own backing-field value — a direct `= expr` or a
    /// property delegate (`by …`) — so it is assigned at this point. A property
    /// without an initializer must instead be assigned by a later `init` block on
    /// every path (or is abstract / has no backing field).
    Property {
        decl: SyntaxNode,
        has_initializer: bool,
    },
    /// An `init { … }` block, whose statements run at this point in the sequence.
    InitBlock(SyntaxNode),
}

/// Collect the initialization steps of a Kotlin class body (`KT_CLASS_BODY`) in
/// source order: every property declaration and every `init` block, interleaved
/// as written. Non-initializing members (methods, nested classes, secondary
/// constructors) are skipped.
pub fn class_init_sequence(class_body: &SyntaxNode) -> Vec<ClassInitStep> {
    class_body
        .children()
        .filter_map(|child| match child.kind() {
            SyntaxKind::KT_PROPERTY_DECL => Some(ClassInitStep::Property {
                has_initializer: property_has_initializer(&child),
                decl: child,
            }),
            SyntaxKind::KT_INIT_BLOCK => Some(ClassInitStep::InitBlock(child)),
            _ => None,
        })
        .collect()
}

/// Whether a `KT_PROPERTY_DECL` supplies its own backing-field value: a direct
/// `= expr` initializer or a property delegate. Only *direct* children are
/// consulted, so an expression-body accessor's `=` (`val x get() = 1`, nested in
/// a `KT_GETTER`) is correctly not counted as a backing-field initializer.
fn property_has_initializer(decl: &SyntaxNode) -> bool {
    decl.children_with_tokens().any(|e| match e {
        rowan::NodeOrToken::Token(t) => t.kind() == SyntaxKind::EQ,
        rowan::NodeOrToken::Node(n) => n.kind() == SyntaxKind::KT_PROPERTY_DELEGATE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_parser::{AstNode, ParseMode, parse_kotlin};

    /// The `KT_CLASS_BODY` of the first class declaration in `src`.
    fn class_body(src: &str) -> SyntaxNode {
        let parse = parse_kotlin(src, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        root.descendants()
            .find(|n| n.kind() == SyntaxKind::KT_CLASS_BODY)
            .expect("class body")
    }

    /// A compact description of a step, for assertions.
    fn describe(step: &ClassInitStep) -> String {
        match step {
            ClassInitStep::Property {
                has_initializer, ..
            } => format!("prop:{has_initializer}"),
            ClassInitStep::InitBlock(_) => "init".to_string(),
        }
    }

    #[test]
    fn interleaved_properties_and_init_blocks_in_order() {
        let body =
            class_body("class C {\n  val a: Int = 1\n  init { }\n  val b: Int\n  init { }\n}");
        let steps: Vec<String> = class_init_sequence(&body).iter().map(describe).collect();
        assert_eq!(steps, ["prop:true", "init", "prop:false", "init"]);
    }

    #[test]
    fn delegated_property_counts_as_initialized() {
        let body = class_body("class C {\n  val a: Int by lazy { 1 }\n}");
        let steps = class_init_sequence(&body);
        assert!(matches!(
            steps.as_slice(),
            [ClassInitStep::Property {
                has_initializer: true,
                ..
            }]
        ));
    }

    #[test]
    fn expression_body_getter_is_not_an_initializer() {
        // `val x get() = 1` has no backing field; the accessor's `=` must not be
        // mistaken for a property initializer.
        let body = class_body("class C {\n  val x: Int get() = 1\n}");
        let steps = class_init_sequence(&body);
        assert!(matches!(
            steps.as_slice(),
            [ClassInitStep::Property {
                has_initializer: false,
                ..
            }]
        ));
    }

    #[test]
    fn methods_and_secondary_constructors_are_skipped() {
        let body = class_body("class C {\n  fun m() {}\n  val a: Int = 1\n  constructor()\n}");
        let steps: Vec<String> = class_init_sequence(&body).iter().map(describe).collect();
        assert_eq!(steps, ["prop:true"]);
    }
}
