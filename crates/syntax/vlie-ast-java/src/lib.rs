// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free generated typed Java AST wrappers and builders.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every concrete and alternate wrapper casts exactly its declared kinds. | property over generated input | REQ-8056 | `tests/crates/vlie-ast-java-tests/tests/it/casts.rs::casts_accept_exactly_their_declared_kinds` |
//! | Generated accessors omit missing and error-wrapped children. | error path | REQ-1804 | `tests/crates/vlie-ast-java-tests/tests/it/accessors.rs::every_generated_accessor_accepts_missing_and_error_wrapped_children` |
//! | Typed roots and fragment parsers return the expected node kinds. | pure data structure or algorithm | — | `tests/crates/vlie-ast-java-tests/tests/it/typed_java_ast.rs::java_parse_entry_points_return_source_file` |
//! | Record components belong to their own header. | pure data structure or algorithm | — | `tests/crates/vlie-ast-java-tests/tests/it/typed_java_ast.rs::record_components_belong_to_their_own_header` |
//! | Method result recognition includes annotated void. | pure data structure or algorithm | — | `tests/crates/vlie-ast-java-tests/tests/it/typed_java_ast.rs::method_result_distinguishes_annotated_void_and_value_types` |
//! | Annotation owners distinguish declaration and type positions. | pure data structure or algorithm | — | `tests/crates/vlie-ast-java-tests/tests/it/annotations.rs::modifier_annotations_distinguish_declaration_and_type_positions` |
//! | Annotation lookup reads each head once. | pure data structure or algorithm | — | `tests/crates/vlie-ast-java-tests/tests/it/annotations.rs::the_children_of_a_node_are_read_once_for_all_its_annotations` |
//! | Constructor calls are recognized with qualifiers and type arguments. | pure data structure or algorithm | — | `tests/crates/vlie-ast-java-tests/tests/it/typed_java_ast.rs::a_constructor_invocation_takes_a_qualifier_and_type_arguments` |
//! | Builders preserve green trees for primitive and wildcard types. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make.rs::primitive_keywords_and_wildcard_bounds_round_trip` |
//! | Operand grouping preserves precedence and token boundaries. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make.rs::operand_contexts` |
//! | Type slots revalidate names against the selected Java release. | error path | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make.rs::type_slots_revalidate_ordinary_identifiers` |
//! | All modifier keywords retain their source spelling and order. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make.rs::every_modifier_retains_keyword_and_order` |
//! | Unary signs and delimited operands retain their tree. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make.rs::unary_token_boundaries_and_delimited_expressions_preserve_operands` |
//! | Missing method results do not imply void. | error path | — | `tests/crates/vlie-ast-java-tests/tests/it/typed_java_ast.rs::recovered_method_without_result_is_not_void` |
//! | Postfix selectors preserve the increment or decrement operand. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make/boundaries.rs::postfix_increment_and_decrement_need_grouping_before_selectors` |
//! | Constructor names obey type-name restrictions. | error path | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make/boundaries.rs::generic_constructor_validates_its_name_and_preserves_bounds` |
//! | Detached and bound annotations have no declaration modifier owner. | error path | — | `tests/crates/vlie-ast-java-tests/tests/it/annotations.rs::detached_annotations_and_type_bounds_do_not_modify_declarations` |
//! | Mixed infix operators preserve both operand slots. | property over generated input | REQ-8359 | `tests/crates/vlie-ast-java-tests/tests/it/java_make/boundaries.rs::mixed_infix_precedences_preserve_both_operand_slots` |
//! | Constructor lookup uses the first direct invocation. | pure data structure or algorithm | — | `tests/crates/vlie-ast-java-tests/tests/it/typed_java_ast.rs::constructor_invocation_statement_selects_only_direct_calls` |

mod annotations;
pub mod generated;
pub mod make;

pub use annotations::{AnnotatedDeclarations, modifier_annotations};
pub use generated::*;

use vlie_syntax::parser::{AstNode, Parse, ParseMode, SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

/// Parse an ordinary Java compilation unit into a typed [`Parse<SourceFile>`].
pub fn parse_java(source: &str, mode: ParseMode) -> Parse<SourceFile> {
    vlie_parser_java::parse_java_as(source, mode)
}

/// Parse a Java source file named `path` into a typed [`Parse<SourceFile>`].
pub fn parse_java_at(path: &str, source: &str, mode: ParseMode) -> Parse<SourceFile> {
    vlie_parser_java::parse_java_at_as(path, source, mode)
}

/// Parse a Java `module-info.java` file into a typed [`Parse<SourceFile>`].
pub fn parse_java_module(source: &str) -> Parse<SourceFile> {
    vlie_parser_java::parse_java_module_as(source)
}

/// Parse a Java type reference into a typed [`Parse<SourceFile>`].
pub fn parse_java_type(source: &str) -> Parse<SourceFile> {
    vlie_parser_java::parse_java_type_as(source)
}

/// Parse Java type parameters into a typed [`Parse<SourceFile>`].
pub fn parse_java_type_params(source: &str) -> Parse<SourceFile> {
    vlie_parser_java::parse_java_type_params_as(source)
}

/// Parse a Java expression into a typed [`Parse<SourceFile>`].
pub fn parse_java_expr(source: &str) -> Parse<SourceFile> {
    vlie_parser_java::parse_java_expr_as(source)
}

impl RecordDecl {
    /// The components the record's own header declares, in order. A record
    /// declared in this record's body has components of its own, which these
    /// are not.
    pub fn components(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        self.param_list().into_iter().flat_map(|list| {
            list.syntax()
                .children()
                .filter(|c| c.kind() == SyntaxKind::RECORD_COMPONENT)
        })
    }
}

impl MethodDecl {
    /// Whether the method's result is `void`, written bare as in `void m()`
    /// or after annotations as in `<T> @A void m()`, where the tree wraps the
    /// keyword in a `PrimitiveType` with the annotations.
    pub fn returns_void(&self) -> bool {
        match self.type_() {
            None => self.void_token().is_some(),
            Some(Type::PrimitiveType(primitive)) => primitive.void_token().is_some(),
            Some(_) => false,
        }
    }
}

impl CallExpr {
    /// The `this` or `super` keyword when this call is an explicit constructor
    /// invocation (JLS 8.8.7.1): `this(...)`, `super(...)`, `Primary.super(...)`,
    /// or one of them with explicit type arguments, `<T>this(...)` or
    /// `Primary.<T>super(...)`.
    ///
    /// A method call through `this` or `super` with explicit type arguments,
    /// `this.<T>m()`, also starts with the keyword, but continues with `.`, the
    /// type arguments and the method's name, so a call that names a method is
    /// never a constructor invocation.
    pub fn constructor_invocation_keyword(&self) -> Option<SyntaxToken> {
        let keyword_in = |node: &SyntaxNode| {
            node.children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| matches!(token.kind(), SyntaxKind::THIS_KW | SyntaxKind::SUPER_KW))
        };
        // After type arguments the keyword stands in the call itself, where a
        // method call has its name.
        if let Some(keyword) = keyword_in(self.syntax()) {
            return Some(keyword);
        }
        let names_method = self.syntax().children_with_tokens().any(|element| {
            matches!(
                element.kind(),
                SyntaxKind::DOT | SyntaxKind::NAME_REF | SyntaxKind::NAME_EXPR
            )
        });
        self.syntax()
            .children()
            .find(|callee| {
                matches!(
                    callee.kind(),
                    SyntaxKind::THIS_EXPR | SyntaxKind::SUPER_EXPR
                )
            })
            .filter(|_| !names_method)
            .and_then(|callee| keyword_in(&callee))
    }
}

impl ExprStmt {
    /// The call this statement consists of when it is an explicit constructor
    /// invocation statement (JLS 8.8.7.1), such as `this(1);` or
    /// `outer.super();`.
    pub fn constructor_invocation(&self) -> Option<CallExpr> {
        self.syntax()
            .children()
            .find_map(CallExpr::cast)
            .filter(|call| call.constructor_invocation_keyword().is_some())
    }
}

impl Block {
    /// The explicit constructor invocation statement of this block read as a
    /// constructor body: the first of its own statements that is one
    /// (JLS 8.8.7). Statements before it are the constructor's prologue,
    /// which Java 25 allows, and an invocation nested in another statement is
    /// not the body's, because one stands only as a statement of the body.
    pub fn explicit_constructor_invocation(&self) -> Option<ExprStmt> {
        self.syntax()
            .children()
            .filter_map(ExprStmt::cast)
            .find(|stmt| stmt.constructor_invocation().is_some())
    }
}
