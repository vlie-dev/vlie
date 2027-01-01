// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file traversal state shared by syntax checks.

use std::cell::RefCell;

use rustc_hash::FxHashSet;
use vlie_core::{JavaFeature, JavaVersion, KotlinVersion, KotlincChange, TargetVersions};
use vlie_syntax_kind::SyntaxKind;

use crate::parser::SyntaxNode;

/// Extract the identifier name of a Java labeled statement or jump target.
pub fn java_label_name(node: &SyntaxNode) -> Option<smol_str::SmolStr> {
    let scope = node
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF))
        .unwrap_or_else(|| node.clone());
    scope.children_with_tokens().find_map(|e| {
        let token = e.into_token()?;
        if token.kind() == SyntaxKind::IDENT {
            Some(smol_str::SmolStr::new(token.text()))
        } else {
            None
        }
    })
}

/// The statements a Java jump inside one method, lambda or class body can
/// reach, innermost last, and whether `return` is allowed there.
#[derive(Clone, Debug, Default)]
struct JavaJumpFrame {
    targets: Vec<JumpTarget>,
    return_allowed: bool,
    class_boundary: bool,
}

/// A statement enclosing a Java jump that the jump may target or must not
/// cross (JLS 14.15, 14.16, 14.17).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JumpTarget {
    /// A `for`, enhanced `for`, `while` or `do` statement.
    Loop,
    /// A `switch` statement.
    SwitchStatement,
    /// A `switch` expression, which no `break`, `continue` or `return`
    /// may leave.
    SwitchExpression,
    /// A labeled statement, with its label and whether the statement it
    /// labels is a loop.
    Labeled {
        label: smol_str::SmolStr,
        is_loop: bool,
    },
}

fn is_java_loop(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::FOR_STMT
            | SyntaxKind::FOR_EACH_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::DO_WHILE_STMT
    )
}

/// The jump target a labeled statement makes, or `None` when recovery left
/// it without a label. Only a label written directly on a loop labels a
/// loop: in `A: B: for (...)`, `A` labels the statement `B: for (...)`.
fn labeled_target(node: &SyntaxNode) -> Option<JumpTarget> {
    let label = java_label_name(node)?;
    let is_loop = node
        .children()
        .find(|c| c.kind() != SyntaxKind::NAME)
        .is_some_and(|inner| is_java_loop(inner.kind()));
    Some(JumpTarget::Labeled { label, is_loop })
}

/// Whether the Kotlin lambda `node` is an argument of a call, inside the
/// parentheses or after them, and not what is called.
fn is_call_argument(node: &SyntaxNode) -> bool {
    let mut argument = node.clone();
    while let Some(parent) = argument.parent() {
        match parent.kind() {
            SyntaxKind::KT_ANNOTATED_EXPR | SyntaxKind::KT_LABELED_EXPR => argument = parent,
            SyntaxKind::KT_VALUE_ARG => return true,
            SyntaxKind::KT_CALL_EXPR => {
                return parent.children().next().as_ref() != Some(&argument);
            }
            _ => return false,
        }
    }
    false
}

#[derive(Copy, Clone, Debug, Default)]
struct KotlinJumpFrame {
    return_allowed: bool,
    /// Whether the frame is a parameter's, whose default value a lambda in it
    /// belongs to.
    parameter: bool,
}

#[derive(Copy, Clone, Debug, Default)]
struct KotlinDeclFrame {
    const_scope_valid: bool,
    abstract_or_interface_scope: Option<bool>,
    init_block_allowed: bool,
}

/// A traversal stack whose root exists independently of nested frames.
struct FrameStack<T> {
    root: T,
    nested: Vec<T>,
}

impl<T> FrameStack<T> {
    fn new(root: T) -> Self {
        Self {
            root,
            nested: Vec::new(),
        }
    }

    fn push(&mut self, frame: T) {
        self.nested.push(frame);
    }

    fn pop(&mut self) {
        self.nested.pop();
    }

    fn current(&self) -> &T {
        if let Some(frame) = self.nested.last() {
            frame
        } else {
            &self.root
        }
    }

    fn current_mut(&mut self) -> &mut T {
        if let Some(frame) = self.nested.last_mut() {
            frame
        } else {
            &mut self.root
        }
    }

    fn innermost_first(&self) -> impl Iterator<Item = &T> {
        self.nested.iter().rev().chain(std::iter::once(&self.root))
    }
}

/// Stack-derived ancestor summaries for the current traversal position.
pub struct SyntaxContext {
    java_jump_stack: FrameStack<JavaJumpFrame>,
    java_type_stack: Vec<SyntaxKind>,
    kotlin_jump_stack: FrameStack<KotlinJumpFrame>,
    kotlin_decl_stack: FrameStack<KotlinDeclFrame>,
    target_versions: TargetVersions,
    // One context belongs to one traversal on one thread. The borrow
    // ends inside record_java_feature.
    reported_java_features: RefCell<FxHashSet<JavaFeature>>,
}

impl SyntaxContext {
    pub fn new(target_versions: TargetVersions) -> Self {
        Self {
            java_jump_stack: FrameStack::new(JavaJumpFrame::default()),
            java_type_stack: Vec::new(),
            kotlin_jump_stack: FrameStack::new(KotlinJumpFrame::default()),
            kotlin_decl_stack: FrameStack::new(KotlinDeclFrame {
                const_scope_valid: true,
                abstract_or_interface_scope: Some(false),
                ..KotlinDeclFrame::default()
            }),
            target_versions,
            reported_java_features: RefCell::default(),
        }
    }

    /// Target Java version checks should gate against (see
    /// `project/specs/SPC-0180-target-language-versions.md`).
    pub fn java_version(&self) -> JavaVersion {
        self.target_versions.java
    }

    /// Whether the module enables Java preview features.
    pub fn java_preview(&self) -> bool {
        self.target_versions.java_preview
    }

    /// The target versions checks gate against, `-XDforcePreview` included.
    pub fn target_versions(&self) -> &vlie_core::TargetVersions {
        &self.target_versions
    }

    /// Records a rejected Java feature once in this file's traversal.
    pub fn record_java_feature(&self, feature: JavaFeature) -> bool {
        self.reported_java_features.borrow_mut().insert(feature)
    }

    /// Target Kotlin version checks should gate against.
    pub fn kotlin_version(&self) -> KotlinVersion {
        self.target_versions.kotlin
    }

    pub(super) fn enter(&mut self, node: &SyntaxNode) -> TraversalFrame {
        let mut frame = TraversalFrame::default();
        match node.kind() {
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL => {
                self.java_type_stack.push(node.kind());
                frame.pushed_java_type = true;
            }
            // Anonymous class bodies (new Foo() { ... }) act as a type boundary:
            // members inside them must not be diagnosed as annotation/record members.
            SyntaxKind::CLASS_BODY
                if node.parent().is_some_and(|p| {
                    matches!(p.kind(), SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT)
                }) =>
            {
                self.java_type_stack.push(SyntaxKind::CLASS_DECL);
                frame.pushed_java_type = true;
            }
            _ => {}
        }

        frame.java_jump = match node.kind() {
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::LAMBDA_EXPR => {
                self.java_jump_stack.push(JavaJumpFrame {
                    return_allowed: true,
                    ..JavaJumpFrame::default()
                });
                JavaJumpAction::Pushed
            }
            // A class body starts afresh: no jump leaves it, and its
            // initializers allow no `return`.
            _ if frame.pushed_java_type => {
                self.java_jump_stack.push(JavaJumpFrame {
                    class_boundary: true,
                    ..JavaJumpFrame::default()
                });
                JavaJumpAction::Pushed
            }
            kind => {
                let target = match kind {
                    _ if is_java_loop(kind) => Some(JumpTarget::Loop),
                    SyntaxKind::SWITCH_STMT => Some(JumpTarget::SwitchStatement),
                    // Groups whose `switch` is missing (`ERROR`) still take
                    // the `break` that ends them.
                    SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE
                        if node.parent().is_some_and(|p| p.kind() == SyntaxKind::ERROR) =>
                    {
                        Some(JumpTarget::SwitchStatement)
                    }
                    SyntaxKind::SWITCH_EXPR => Some(JumpTarget::SwitchExpression),
                    SyntaxKind::LABELED_STMT => labeled_target(node),
                    _ => None,
                };
                match target {
                    Some(target) => {
                        self.current_java_jump_mut().targets.push(target);
                        JavaJumpAction::Target
                    }
                    None => JavaJumpAction::None,
                }
            }
        };

        frame.kotlin_jump = match node.kind() {
            SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
                self.kotlin_jump_stack.push(KotlinJumpFrame {
                    return_allowed: true,
                    ..KotlinJumpFrame::default()
                });
                KotlinJumpAction::Pushed
            }
            // No `return` leaves a class body or a parameter's default value.
            SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_OBJECT_LITERAL => {
                self.kotlin_jump_stack.push(KotlinJumpFrame::default());
                KotlinJumpAction::Pushed
            }
            SyntaxKind::KT_PARAM | SyntaxKind::KT_CLASS_PARAM => {
                self.kotlin_jump_stack.push(KotlinJumpFrame {
                    parameter: true,
                    ..KotlinJumpFrame::default()
                });
                KotlinJumpAction::Pushed
            }
            // An older compiler doesn't check a lambda it may inline. The
            // syntax can't tell whether the called function is `inline`.
            SyntaxKind::KT_LAMBDA_EXPR
                if self.current_kotlin_jump().parameter
                    && is_call_argument(node)
                    && !self
                        .target_versions
                        .kotlinc_has(KotlincChange::ReturnInInlinedDefault) =>
            {
                self.kotlin_jump_stack.push(KotlinJumpFrame {
                    return_allowed: true,
                    ..KotlinJumpFrame::default()
                });
                KotlinJumpAction::Pushed
            }
            _ => KotlinJumpAction::None,
        };

        match node.kind() {
            SyntaxKind::KT_CLASS_DECL => {
                let is_interface = kotlin_has_token(node, SyntaxKind::KT_INTERFACE_KW);
                let is_abstract = kotlin_has_modifier(node, "abstract");
                // Enum classes allow abstract members (entries must override them)
                let is_enum = kotlin_has_modifier(node, "enum");
                // Sealed classes are implicitly abstract
                let is_sealed = kotlin_has_modifier(node, "sealed");
                self.kotlin_decl_stack.push(KotlinDeclFrame {
                    const_scope_valid: false,
                    abstract_or_interface_scope: Some(
                        is_interface || is_abstract || is_enum || is_sealed,
                    ),
                    init_block_allowed: !is_interface,
                });
                frame.pushed_kotlin_decl = true;
            }
            SyntaxKind::KT_OBJECT_DECL => {
                self.kotlin_decl_stack.push(KotlinDeclFrame {
                    const_scope_valid: true,
                    abstract_or_interface_scope: Some(false),
                    init_block_allowed: true,
                });
                frame.pushed_kotlin_decl = true;
            }
            SyntaxKind::KT_OBJECT_LITERAL => {
                self.kotlin_decl_stack.push(KotlinDeclFrame {
                    const_scope_valid: false,
                    abstract_or_interface_scope: Some(false),
                    init_block_allowed: true,
                });
                frame.pushed_kotlin_decl = true;
            }
            SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_LAMBDA_EXPR
            | SyntaxKind::KT_BLOCK => {
                self.kotlin_decl_stack.push(KotlinDeclFrame::default());
                frame.pushed_kotlin_decl = true;
            }
            _ => {}
        }
        frame
    }

    pub(super) fn exit(&mut self, frame: TraversalFrame) {
        match frame.kotlin_jump {
            KotlinJumpAction::None => {}
            KotlinJumpAction::Pushed => {
                self.kotlin_jump_stack.pop();
            }
        }
        if frame.pushed_kotlin_decl {
            self.kotlin_decl_stack.pop();
        }
        match frame.java_jump {
            JavaJumpAction::None => {}
            JavaJumpAction::Pushed => {
                self.java_jump_stack.pop();
            }
            JavaJumpAction::Target => {
                self.current_java_jump_mut().targets.pop();
            }
        }
        if frame.pushed_java_type {
            self.java_type_stack.pop();
        }
    }

    fn current_java_jump(&self) -> &JavaJumpFrame {
        self.java_jump_stack.current()
    }

    fn current_java_jump_mut(&mut self) -> &mut JavaJumpFrame {
        self.java_jump_stack.current_mut()
    }

    fn current_kotlin_jump(&self) -> &KotlinJumpFrame {
        self.kotlin_jump_stack.current()
    }

    /// The statements a Java jump at this position may target or must not
    /// cross, innermost first, up to the enclosing method, lambda or class
    /// body.
    pub fn java_jump_targets(&self) -> impl Iterator<Item = &JumpTarget> {
        self.current_java_jump().targets.iter().rev()
    }

    /// JLS 14.7: declaration conflicts continue through lambda frames,
    /// stopping at a class boundary. The current label is already pushed.
    pub fn java_duplicate_label(&self, name: &str) -> bool {
        for (index, frame) in self.java_jump_stack.innermost_first().enumerate() {
            if frame.targets.iter().rev().skip(usize::from(index == 0)).any(|target| {
                matches!(target, JumpTarget::Labeled { label, .. } if label.as_str() == name)
            }) {
                return true;
            }
            if frame.class_boundary {
                break;
            }
        }
        false
    }

    pub fn java_has_switch_expression(&self) -> bool {
        self.java_jump_targets()
            .any(|t| *t == JumpTarget::SwitchExpression)
    }

    pub fn java_return_allowed(&self) -> bool {
        self.current_java_jump().return_allowed
    }

    pub fn java_enclosing_type(&self) -> Option<SyntaxKind> {
        self.java_type_stack.last().copied()
    }

    pub fn kotlin_return_allowed(&self) -> bool {
        self.current_kotlin_jump().return_allowed
    }

    fn current_kotlin_decl(&self) -> &KotlinDeclFrame {
        self.kotlin_decl_stack.current()
    }

    pub fn kotlin_const_scope_valid(&self) -> bool {
        self.current_kotlin_decl().const_scope_valid
    }

    pub fn kotlin_abstract_or_interface_scope(&self) -> bool {
        self.kotlin_decl_stack
            .innermost_first()
            .find_map(|frame| frame.abstract_or_interface_scope)
            .unwrap_or(false)
    }

    pub fn kotlin_init_block_allowed(&self) -> bool {
        self.current_kotlin_decl().init_block_allowed
    }
}

#[derive(Copy, Clone, Debug, Default)]
pub(super) struct TraversalFrame {
    java_jump: JavaJumpAction,
    kotlin_jump: KotlinJumpAction,
    pushed_java_type: bool,
    pushed_kotlin_decl: bool,
}

#[derive(Copy, Clone, Debug, Default)]
enum JavaJumpAction {
    #[default]
    None,
    Pushed,
    Target,
}

#[derive(Copy, Clone, Debug, Default)]
enum KotlinJumpAction {
    #[default]
    None,
    Pushed,
}

fn kotlin_has_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens().any(|element| {
        element
            .into_token()
            .map(|token| token.kind() == kind)
            .unwrap_or(false)
    })
}

fn kotlin_has_modifier(node: &SyntaxNode, keyword: &str) -> bool {
    node.children()
        .filter(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|modifier_list| {
            modifier_list.children_with_tokens().any(|element| {
                element
                    .into_token()
                    .map(|token| token.kind() == SyntaxKind::IDENT && token.text() == keyword)
                    .unwrap_or(false)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::FrameStack;

    #[test]
    fn syntax_validator_frame_stack_preserves_root() {
        let mut stack = FrameStack::new(1);
        *stack.current_mut() = 2;
        stack.push(3);
        stack.push(4);
        assert_eq!(
            stack.innermost_first().copied().collect::<Vec<_>>(),
            [4, 3, 2]
        );
        stack.pop();
        assert_eq!(*stack.current(), 3);
        stack.pop();
        stack.pop();
        assert_eq!(*stack.current(), 2);
    }
}
