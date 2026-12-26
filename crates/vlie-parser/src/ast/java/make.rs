// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build typed Java CST fragments for structural edits. Reused children must
//! be valid in their destination grammar slots. New layout uses single spaces.

use std::num::NonZeroUsize;

use rowan::{GreenNodeBuilder, NodeOrToken, WalkEvent};
use vlie_common::SyntaxKind::*;
use vlie_common::{JavaVersion, SyntaxKind};

use crate::lexer::java::token_stream;
use crate::parser::java::expressions::{PREFIX_BP, infix_binding_power};
use crate::parser::{AstNode, SyntaxNode, VlieLang};

use super::*;

/// The grammar slot in which an identifier is used (JLS 3.8, 3.9).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NameContext {
    /// A binding or ordinary reference.
    Ordinary,
    /// A type identifier.
    Type,
    /// An unqualified method invocation.
    UnqualifiedMethod,
}

/// A checked source identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identifier {
    text: String,
    release: JavaVersion,
}

/// The spelling is invalid or reserved in the requested grammar slot.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct InvalidIdentifier;

impl std::fmt::Display for InvalidIdentifier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("invalid Java identifier")
    }
}

impl std::error::Error for InvalidIdentifier {}

impl Identifier {
    /// Checks the spelling against the lexer and the release's restrictions.
    /// Choose the context of the identifier's eventual use.
    ///
    /// # Errors
    /// Returns an error for invalid identifiers or reserved words.
    pub fn new(
        text: &str,
        release: JavaVersion,
        context: NameContext,
    ) -> Result<Self, InvalidIdentifier> {
        let mut chars = text.chars();
        if !chars
            .next()
            .is_some_and(crate::lexer::java::is_java_identifier_start)
            || !chars.all(crate::lexer::java::is_java_identifier_part)
            || (text == "_" && release >= JavaVersion(9))
            || (context == NameContext::Type && release.restricts_type_name(text))
            || (context == NameContext::UnqualifiedMethod
                && text == "yield"
                && release >= JavaVersion::V14)
        {
            return Err(InvalidIdentifier);
        }
        let lexed = token_stream(text);
        if lexed.tokens.len() != 1 || lexed.tokens[0].kind != IDENT || !lexed.diagnostics.is_empty()
        {
            return Err(InvalidIdentifier);
        }
        Ok(Self {
            text: text.to_owned(),
            release,
        })
    }

    fn check_type_name(&self) -> Result<(), InvalidIdentifier> {
        if self.release.restricts_type_name(&self.text) {
            return Err(InvalidIdentifier);
        }
        Ok(())
    }
}

struct Builder {
    green: GreenNodeBuilder<'static>,
    space: bool,
}

fn build(kind: SyntaxKind, contents: impl FnOnce(&mut Builder)) -> SyntaxNode {
    let mut out = Builder {
        green: GreenNodeBuilder::new(),
        space: false,
    };
    out.node(kind, contents);
    SyntaxNode::new_root(out.green.finish())
}

impl Builder {
    fn token(&mut self, kind: SyntaxKind, text: &str) {
        if std::mem::take(&mut self.space) {
            self.green.token(VlieLang::kind_to_raw(WHITESPACE), " ");
        }
        self.green.token(VlieLang::kind_to_raw(kind), text);
    }

    fn space(&mut self) {
        self.space = true;
    }

    fn node(&mut self, kind: SyntaxKind, contents: impl FnOnce(&mut Self)) {
        self.green.start_node(VlieLang::kind_to_raw(kind));
        contents(self);
        self.green.finish_node();
    }

    fn name(&mut self, kind: SyntaxKind, name: &Identifier) {
        self.node(kind, |out| out.token(IDENT, &name.text));
    }

    fn child(&mut self, child: &impl AstNode) {
        self.syntax(child.syntax());
    }

    fn syntax(&mut self, syntax: &SyntaxNode) {
        // TreeSink attaches trivia to the innermost open node at the token.
        let mut leading = true;
        for event in syntax.preorder_with_tokens() {
            match event {
                WalkEvent::Enter(NodeOrToken::Node(node)) => {
                    self.green.start_node(VlieLang::kind_to_raw(node.kind()));
                }
                WalkEvent::Leave(NodeOrToken::Node(_)) => self.green.finish_node(),
                WalkEvent::Enter(NodeOrToken::Token(token))
                    if !leading || !matches!(token.kind(), WHITESPACE | NEWLINE) =>
                {
                    leading = false;
                    self.token(token.kind(), token.text());
                }
                _ => {}
            }
        }
    }

    fn list<T>(&mut self, items: &[T], mut emit: impl FnMut(&mut Self, &T)) {
        for (index, item) in items.iter().enumerate() {
            if index != 0 {
                self.token(COMMA, ",");
                self.space();
            }
            emit(self, item);
        }
    }
}

/// Builds a binding name.
pub fn name(identifier: &Identifier) -> Name {
    Name {
        syntax: build(NAME, |out| out.token(IDENT, &identifier.text)),
    }
}

/// Builds an identifier reference.
pub fn name_ref(identifier: &Identifier) -> NameRef {
    NameRef {
        syntax: build(NAME_REF, |out| out.token(IDENT, &identifier.text)),
    }
}

/// Builds a name expression.
pub fn name_expr(identifier: &Identifier) -> NameExpr {
    NameExpr {
        syntax: build(NAME_EXPR, |out| out.name(NAME_REF, identifier)),
    }
}

/// Builds a dotted expression reference. Each suffix is a field access.
pub fn qualified_name(first: &Identifier, rest: &[Identifier]) -> Expr {
    if rest.is_empty() {
        return Expr::NameExpr(name_expr(first));
    }
    Expr::FieldAccessExpr(FieldAccessExpr {
        syntax: build(FIELD_ACCESS_EXPR, |out| {
            // Open the left-associated receiver chain before its first token.
            for _ in rest.iter().skip(1) {
                out.green
                    .start_node(VlieLang::kind_to_raw(FIELD_ACCESS_EXPR));
            }
            out.node(NAME_EXPR, |out| out.name(NAME_REF, first));
            for (index, segment) in rest.iter().enumerate() {
                out.token(DOT, ".");
                out.name(NAME_REF, segment);
                if index + 1 < rest.len() {
                    out.green.finish_node();
                }
            }
        }),
    })
}

/// A segment of a class type, with its own generic arguments.
#[derive(Copy, Clone, Debug)]
pub struct TypeSegment<'a> {
    /// Segment name.
    pub name: &'a Identifier,
    /// Type arguments (empty for an unparameterized segment).
    pub arguments: &'a [Type],
}

/// Builds an unparameterized class type. Use [`var_type`] for `var`,
/// which the parser represents with its own node kind.
///
/// # Errors
/// Returns an error if the spelling is reserved in the type slot or is `var`.
pub fn simple_type(identifier: &Identifier) -> Result<ClassType, InvalidIdentifier> {
    class_type(
        TypeSegment {
            name: identifier,
            arguments: &[],
        },
        &[],
    )
}

/// Builds a qualified or parameterized class type from one or more segments.
/// Leading unparameterized qualifiers can be package names.
///
/// # Errors
/// Returns an error if a type segment is reserved for its release or if the
/// first segment is `var`, which the parser reads as a distinct type node.
pub fn class_type(
    first: TypeSegment<'_>,
    rest: &[TypeSegment<'_>],
) -> Result<ClassType, InvalidIdentifier> {
    if first.name.text == "var" {
        return Err(InvalidIdentifier);
    }
    let segments = std::iter::once(first).chain(rest.iter().copied());
    let mut in_type = false;
    for (index, segment) in segments.clone().enumerate() {
        in_type |= !segment.arguments.is_empty() || index == rest.len();
        if in_type {
            segment.name.check_type_name()?;
        }
    }
    Ok(ClassType {
        syntax: build(CLASS_TYPE, |out| {
            for (index, segment) in segments.enumerate() {
                if index != 0 {
                    out.token(DOT, ".");
                }
                out.name(NAME_REF, segment.name);
                if !segment.arguments.is_empty() {
                    out.node(TYPE_ARG_LIST, |out| {
                        out.token(LT, "<");
                        out.list(segment.arguments, |out, arg| {
                            out.node(TYPE_ARG, |out| out.child(arg));
                        });
                        out.token(GT, ">");
                    });
                }
            }
        }),
    })
}

/// Builds an array type. The element must be a non-array element type.
pub fn array_type(element: &Type, dimensions: NonZeroUsize) -> ArrayType {
    ArrayType {
        syntax: build(ARRAY_TYPE, |out| {
            out.child(element);
            out.node(DIMENSIONS, |out| {
                for _ in 0..dimensions.get() {
                    out.token(L_BRACKET, "[");
                    out.token(R_BRACKET, "]");
                }
            });
        }),
    }
}

/// Wildcard bound in a type argument.
#[derive(Copy, Clone, Debug)]
pub enum Wildcard<'a> {
    /// Unbounded wildcard.
    Unbounded,
    /// Upper bound.
    Extends(&'a Type),
    /// Lower bound.
    Super(&'a Type),
}

/// Builds a wildcard type for a generic argument.
pub fn wildcard(bound: Wildcard<'_>) -> WildcardType {
    WildcardType {
        syntax: build(WILDCARD_TYPE, |out| {
            out.token(QUESTION, "?");
            let (kind, text, ty) = match bound {
                Wildcard::Unbounded => return,
                Wildcard::Extends(ty) => (EXTENDS_KW, "extends", ty),
                Wildcard::Super(ty) => (SUPER_KW, "super", ty),
            };
            out.space();
            out.token(kind, text);
            out.space();
            out.child(ty);
        }),
    }
}

/// A primitive Java value type.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Primitive {
    /// Boolean type.
    Boolean,
    /// Byte type.
    Byte,
    /// Short type.
    Short,
    /// Character type.
    Char,
    /// Integer type.
    Int,
    /// Long integer type.
    Long,
    /// Single precision type.
    Float,
    /// Double precision type.
    Double,
}

/// Builds a primitive value type.
pub fn primitive_type(primitive: Primitive) -> PrimitiveType {
    let (kind, text) = match primitive {
        Primitive::Boolean => (BOOLEAN_KW, "boolean"),
        Primitive::Byte => (BYTE_KW, "byte"),
        Primitive::Short => (SHORT_KW, "short"),
        Primitive::Char => (CHAR_KW, "char"),
        Primitive::Int => (INT_KW, "int"),
        Primitive::Long => (LONG_KW, "long"),
        Primitive::Float => (FLOAT_KW, "float"),
        Primitive::Double => (DOUBLE_KW, "double"),
    };
    PrimitiveType {
        syntax: build(PRIMITIVE_TYPE, |out| out.token(kind, text)),
    }
}

/// Builds an inferred local variable type.
pub fn var_type() -> VarType {
    VarType {
        syntax: build(VAR_TYPE, |out| out.token(IDENT, "var")),
    }
}

/// Groups an expression.
pub fn parenthesized(expr: &Expr) -> ParenExpr {
    ParenExpr {
        syntax: build(PAREN_EXPR, |out| {
            out.token(L_PAREN, "(");
            out.child(expr);
            out.token(R_PAREN, ")");
        }),
    }
}

/// The destination expression operand slot.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExpressionContext {
    /// Left operand of a Java infix operator.
    InfixLeft(SyntaxKind),
    /// Right operand of a Java infix operator.
    InfixRight(SyntaxKind),
    /// Unary operand, with its operator for token-boundary checks.
    Prefix(SyntaxKind),
    /// A cast operand, using the reference-cast grammar (JLS 15.16).
    /// A leading unary sign or pre-increment/decrement needs grouping.
    Cast,
    /// Receiver of a postfix operation.
    Postfix,
    /// Conditional middle branch or delimited expression.
    Delimited,
}

// An expression-bodied lambda at the right edge can absorb a following
// operator, including through an enclosing cast, conditional, binary or unary expression.
fn ends_in_lambda_body(expr: &Expr) -> bool {
    let mut node = expr.syntax().clone();
    loop {
        match node.kind() {
            LAMBDA_EXPR => return node.children().any(|child| Expr::can_cast(child.kind())),
            CAST_EXPR | TERNARY_EXPR | BINARY_EXPR | UNARY_EXPR => {
                let Some(child) = node
                    .children()
                    .last()
                    .filter(|child| Expr::can_cast(child.kind()))
                else {
                    return false;
                };
                node = child;
            }
            _ => return false,
        }
    }
}

/// Groups an operand when its precedence or associativity would change its tree.
pub fn parenthesize_if_needed(expr: &Expr, context: ExpressionContext) -> Expr {
    let binding = expr
        .syntax()
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find_map(|token| infix_binding_power(token.kind()));
    let (left, right) = match expr {
        Expr::LambdaExpr(_) | Expr::MethodRefExpr(_) => (0, 0),
        Expr::UnaryExpr(_) | Expr::CastExpr(_) => (PREFIX_BP, PREFIX_BP),
        Expr::BinaryExpr(_)
        | Expr::AssignExpr(_)
        | Expr::TernaryExpr(_)
        | Expr::InstanceofExpr(_) => binding.unwrap_or((0, 0)),
        _ => (u8::MAX, u8::MAX),
    };
    let first = expr
        .syntax()
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia())
        .map(|token| token.kind());
    let needs = match context {
        ExpressionContext::InfixLeft(op) => {
            infix_binding_power(op).is_some_and(|(l, _)| l >= right || ends_in_lambda_body(expr))
        }
        ExpressionContext::InfixRight(op) => {
            infix_binding_power(op).is_some_and(|(_, r)| {
                // Assignment and conditional else branches admit lambdas.
                left < r
                    && !(matches!(expr, Expr::LambdaExpr(_) | Expr::MethodRefExpr(_)) && r <= 3)
            })
        }
        ExpressionContext::Prefix(op) => {
            left < PREFIX_BP
                || matches!(
                    (op, first),
                    (PLUS | PLUS_PLUS, Some(PLUS | PLUS_PLUS))
                        | (MINUS | MINUS_MINUS, Some(MINUS | MINUS_MINUS))
                )
        }
        ExpressionContext::Cast => {
            // A reference cast takes UnaryExpressionNotPlusMinus or LambdaExpression.
            (left < PREFIX_BP && !matches!(expr, Expr::LambdaExpr(_) | Expr::MethodRefExpr(_)))
                || matches!(first, Some(PLUS | MINUS | PLUS_PLUS | MINUS_MINUS))
        }
        ExpressionContext::Postfix => {
            left <= PREFIX_BP || matches!(expr, Expr::NewArrayExpr(_) | Expr::SwitchExpr(_))
        }
        ExpressionContext::Delimited => false,
    };
    if needs {
        Expr::ParenExpr(parenthesized(expr))
    } else {
        expr.clone()
    }
}

/// A declaration modifier or annotation.
pub enum Modifier<'a> {
    /// Public access.
    Public,
    /// Protected access.
    Protected,
    /// Private access.
    Private,
    /// Static member.
    Static,
    /// Final declaration.
    Final,
    /// Abstract declaration.
    Abstract,
    /// Default interface method.
    Default,
    /// Native method.
    Native,
    /// Synchronized method.
    Synchronized,
    /// Strict floating point.
    Strictfp,
    /// Annotation modifier.
    Annotation(&'a Annotation),
}

fn modifiers(out: &mut Builder, modifiers: &[Modifier<'_>], required: bool) {
    if required || !modifiers.is_empty() {
        out.node(MODIFIER_LIST, |out| modifier_elements(out, modifiers));
        if !modifiers.is_empty() {
            out.space();
        }
    }
}

fn modifier_elements(out: &mut Builder, modifiers: &[Modifier<'_>]) {
    for (index, modifier) in modifiers.iter().enumerate() {
        if index > 0 {
            out.space();
        }
        let (kind, text) = match modifier {
            Modifier::Public => (PUBLIC_KW, "public"),
            Modifier::Protected => (PROTECTED_KW, "protected"),
            Modifier::Private => (PRIVATE_KW, "private"),
            Modifier::Static => (STATIC_KW, "static"),
            Modifier::Final => (FINAL_KW, "final"),
            Modifier::Abstract => (ABSTRACT_KW, "abstract"),
            Modifier::Default => (DEFAULT_KW, "default"),
            Modifier::Native => (NATIVE_KW, "native"),
            Modifier::Synchronized => (SYNCHRONIZED_KW, "synchronized"),
            Modifier::Strictfp => (STRICTFP_KW, "strictfp"),
            Modifier::Annotation(annotation) => {
                out.child(*annotation);
                continue;
            }
        };
        out.token(kind, text);
    }
}

/// Builds the modifier list of a declaration.
#[must_use]
pub fn modifier_list(mods: &[Modifier<'_>]) -> ModifierList {
    ModifierList {
        syntax: build(MODIFIER_LIST, |out| modifier_elements(out, mods)),
    }
}

/// Builds a single initialized local variable declaration.
pub fn local_variable(
    mods: &[Modifier<'_>],
    ty: &Type,
    identifier: &Identifier,
    initializer: &Expr,
) -> LocalVarDecl {
    LocalVarDecl {
        syntax: build(LOCAL_VAR_DECL, |out| {
            modifiers(out, mods, false);
            out.child(ty);
            out.space();
            out.node(DECLARATOR, |out| {
                out.name(NAME, identifier);
                out.space();
                out.token(EQ, "=");
                out.space();
                out.child(initializer);
            });
            out.token(SEMICOLON, ";");
        }),
    }
}

/// Builds a statement from a legal statement expression.
pub fn expression_statement(expr: &Expr) -> ExprStmt {
    ExprStmt {
        syntax: build(EXPR_STMT, |out| {
            out.child(expr);
            out.token(SEMICOLON, ";");
        }),
    }
}

/// Builds a return with an optional value.
pub fn return_statement(expr: Option<&Expr>) -> ReturnStmt {
    ReturnStmt {
        syntax: build(RETURN_STMT, |out| {
            out.token(RETURN_KW, "return");
            if let Some(expr) = expr {
                out.space();
                out.child(expr);
            }
            out.token(SEMICOLON, ";");
        }),
    }
}

/// Builds a block from its ordered statements.
pub fn block(statements: &[Stmt]) -> Block {
    Block {
        syntax: build(BLOCK, |out| {
            out.token(L_BRACE, "{");
            for stmt in statements {
                out.space();
                out.child(stmt);
            }
            if !statements.is_empty() {
                out.space();
            }
            out.token(R_BRACE, "}");
        }),
    }
}

/// Builds a formal parameter.
pub fn parameter(mods: &[Modifier<'_>], ty: &Type, identifier: &Identifier) -> Param {
    Param {
        syntax: build(PARAM, |out| {
            modifiers(out, mods, false);
            out.child(ty);
            out.space();
            out.name(NAME, identifier);
        }),
    }
}

/// Builds a variable-arity formal parameter (`T... name`).
pub fn vararg_parameter(mods: &[Modifier<'_>], ty: &Type, identifier: &Identifier) -> Param {
    Param {
        syntax: build(PARAM, |out| {
            modifiers(out, mods, false);
            out.child(ty);
            out.token(ELLIPSIS, "...");
            out.space();
            out.name(NAME, identifier);
        }),
    }
}

/// Builds a generic type parameter with optional intersection bounds.
///
/// # Errors
/// Returns an error if the name is reserved as a type identifier.
pub fn type_parameter(
    identifier: &Identifier,
    bounds: &[Type],
) -> Result<TypeParam, InvalidIdentifier> {
    identifier.check_type_name()?;
    Ok(TypeParam {
        syntax: build(TYPE_PARAM, |out| {
            out.name(NAME, identifier);
            if !bounds.is_empty() {
                out.space();
                out.node(TYPE_BOUND, |out| {
                    out.token(EXTENDS_KW, "extends");
                    for (index, bound) in bounds.iter().enumerate() {
                        out.space();
                        if index != 0 {
                            out.token(AMP, "&");
                            out.space();
                        }
                        out.child(bound);
                    }
                });
            }
        }),
    })
}

/// Builds an annotation element with an optional explicit key.
pub fn annotation_element(key: Option<&Identifier>, value: &Expr) -> AnnotationElem {
    AnnotationElem {
        syntax: build(ANNOTATION_ELEM, |out| {
            if let Some(key) = key {
                out.name(NAME_REF, key);
                out.space();
                out.token(EQ, "=");
                out.space();
            }
            out.child(value);
        }),
    }
}

/// A method result slot.
#[derive(Copy, Clone, Debug)]
pub enum MethodResult<'a> {
    /// The parser emits a direct void token.
    Void,
    /// A value result type.
    Type(&'a Type),
}

/// Syntactic fields of a method declaration.
pub struct Method<'a> {
    /// Declaration modifiers.
    pub modifiers: &'a [Modifier<'a>],
    /// Generic type parameters.
    pub type_parameters: &'a [TypeParam],
    /// Return type or void.
    pub result: MethodResult<'a>,
    /// Method name.
    pub name: &'a Identifier,
    /// Formal parameters.
    pub parameters: &'a [Param],
    /// Declared thrown types.
    pub throws: &'a [Type],
    /// Body, or none for an abstract/native signature.
    pub body: Option<&'a Block>,
}

/// Builds a method declaration.
pub fn method(fields: &Method<'_>) -> MethodDecl {
    MethodDecl {
        syntax: build(METHOD_DECL, |out| {
            modifiers(out, fields.modifiers, true);
            if !fields.type_parameters.is_empty() {
                out.node(TYPE_PARAM_LIST, |out| {
                    out.token(LT, "<");
                    out.list(fields.type_parameters, Builder::child);
                    out.token(GT, ">");
                });
                out.space();
            }
            match fields.result {
                MethodResult::Void => out.token(VOID_KW, "void"),
                MethodResult::Type(ty) => out.child(ty),
            }
            out.space();
            out.name(NAME, fields.name);
            out.node(PARAM_LIST, |out| {
                out.token(L_PAREN, "(");
                out.list(fields.parameters, Builder::child);
                out.token(R_PAREN, ")");
            });
            if !fields.throws.is_empty() {
                out.space();
                out.token(THROWS_KW, "throws");
                out.space();
                out.node(THROWS_LIST, |out| {
                    out.list(fields.throws, Builder::child);
                });
            }
            if let Some(body) = fields.body {
                out.space();
                out.child(body);
            } else {
                out.token(SEMICOLON, ";");
            }
        }),
    }
}

/// Syntactic fields of a constructor declaration.
pub struct Constructor<'a> {
    /// Declaration modifiers.
    pub modifiers: &'a [Modifier<'a>],
    /// Generic type parameters.
    pub type_parameters: &'a [TypeParam],
    /// Class name.
    pub name: &'a Identifier,
    /// Formal parameters.
    pub parameters: &'a [Param],
    /// Declared thrown types.
    pub throws: &'a [Type],
    /// Constructor body.
    pub body: &'a Block,
}

/// Builds a constructor declaration.
pub fn constructor(fields: &Constructor<'_>) -> ConstructorDecl {
    ConstructorDecl {
        syntax: build(CONSTRUCTOR_DECL, |out| {
            modifiers(out, fields.modifiers, true);
            if !fields.type_parameters.is_empty() {
                out.node(TYPE_PARAM_LIST, |out| {
                    out.token(LT, "<");
                    out.list(fields.type_parameters, Builder::child);
                    out.token(GT, ">");
                });
                out.space();
            }
            out.name(NAME, fields.name);
            out.node(PARAM_LIST, |out| {
                out.token(L_PAREN, "(");
                out.list(fields.parameters, Builder::child);
                out.token(R_PAREN, ")");
            });
            if !fields.throws.is_empty() {
                out.space();
                out.token(THROWS_KW, "throws");
                out.space();
                out.node(THROWS_LIST, |out| {
                    out.list(fields.throws, Builder::child);
                });
            }
            out.space();
            out.child(fields.body);
        }),
    }
}

/// Builds an annotation with a qualified name and optional element list.
pub fn annotation(
    first: &Identifier,
    rest: &[Identifier],
    elements: Option<&[AnnotationElem]>,
) -> Annotation {
    Annotation {
        syntax: build(ANNOTATION, |out| {
            out.token(AT, "@");
            out.name(NAME_REF, first);
            for segment in rest {
                out.token(DOT, ".");
                out.name(NAME_REF, segment);
            }
            if let Some(elements) = elements {
                out.token(L_PAREN, "(");
                out.list(elements, Builder::child);
                out.token(R_PAREN, ")");
            }
        }),
    }
}

/// A member permitted in an interface body.
pub enum InterfaceMember<'a> {
    /// A method declaration.
    Method(&'a MethodDecl),
    /// A constant declaration.
    Constant(&'a FieldDecl),
    /// A nested type declaration.
    Type(&'a Item),
}

/// Builds an interface with ordered members.
///
/// # Errors
/// Returns an error if the interface name is reserved as a type identifier.
pub fn interface(
    mods: &[Modifier<'_>],
    identifier: &Identifier,
    members: &[InterfaceMember<'_>],
) -> Result<InterfaceDecl, InvalidIdentifier> {
    identifier.check_type_name()?;
    Ok(InterfaceDecl {
        syntax: build(INTERFACE_DECL, |out| {
            modifiers(out, mods, true);
            out.token(INTERFACE_KW, "interface");
            out.space();
            out.name(NAME, identifier);
            out.space();
            out.node(CLASS_BODY, |out| {
                out.token(L_BRACE, "{");
                for member in members {
                    out.space();
                    match member {
                        InterfaceMember::Method(method) => out.child(*method),
                        InterfaceMember::Constant(field) => out.child(*field),
                        InterfaceMember::Type(item) => out.child(*item),
                    }
                }
                if !members.is_empty() {
                    out.space();
                }
                out.token(R_BRACE, "}");
            });
        }),
    })
}
