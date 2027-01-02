// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free generated typed Java AST wrappers and builders.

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

impl ClassType {
    /// Type arguments attached to the final name segment of this type.
    /// In `Outer<T>.Inner`, `T` belongs to the qualifying segment.
    pub fn referenced_type_arguments(&self) -> Option<TypeArgList> {
        let last_name = self.name_refs().last()?;
        self.syntax()
            .children()
            .skip_while(|child| child != last_name.syntax())
            .skip(1)
            .find_map(TypeArgList::cast)
    }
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
            None => true,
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
