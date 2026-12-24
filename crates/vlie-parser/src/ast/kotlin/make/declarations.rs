// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::iter;

use vlie_common::SyntaxKind::{self, *};

use crate::ast::kotlin::{
    KtBlock, KtClassDecl, KtDeclaration, KtDestructuringComponent, KtExpr, KtFunDecl,
    KtModifierList, KtObjectDecl, KtParam, KtPropertyDecl, KtStatement, KtType, KtTypeParam,
    KtTypealiasDecl,
};
use crate::parser::kotlin::declarations::is_modifier_keyword;

use super::types::declaration_receiver;
use super::{Builder, Identifier, build};

/// The mutability keyword of a local or member binding.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Binding {
    /// An immutable binding.
    Val,
    /// A mutable binding.
    Var,
}

impl Binding {
    fn emit(self, out: &mut Builder) {
        match self {
            Self::Val => out.token(KT_VAL_KW, "val"),
            Self::Var => out.token(KT_VAR_KW, "var"),
        }
        out.space();
    }
}

/// Builds a local or member property with optional type and initializer.
#[must_use]
pub fn property(
    binding: Binding,
    name: &Identifier,
    type_: Option<&KtType>,
    initializer: Option<&KtExpr>,
) -> KtPropertyDecl {
    KtPropertyDecl {
        syntax: build(KT_PROPERTY_DECL, |out| {
            binding.emit(out);
            out.name(KT_NAME, name);
            if let Some(type_) = type_ {
                out.annotation(type_);
            }
            if let Some(initializer) = initializer {
                out.equals();
                out.child(initializer);
            }
        }),
    }
}

/// Builds a destructuring component with an optional type. An absent name
/// emits Kotlin's unquoted discard placeholder.
#[must_use]
pub fn destructuring_component(
    name: Option<&Identifier>,
    type_: Option<&KtType>,
) -> KtDestructuringComponent {
    KtDestructuringComponent {
        syntax: build(KT_DESTRUCTURING_COMPONENT, |out| {
            out.node(KT_NAME, |out| match name {
                Some(name) => out.ident(name),
                None => out.token(IDENT, "_"),
            });
            if let Some(type_) = type_ {
                out.annotation(type_);
            }
        }),
    }
}

/// Builds a local destructuring declaration with at least one component.
#[must_use]
pub fn destructuring_property(
    binding: Binding,
    first: &KtDestructuringComponent,
    rest: &[KtDestructuringComponent],
    initializer: &KtExpr,
) -> KtPropertyDecl {
    KtPropertyDecl {
        syntax: build(KT_PROPERTY_DECL, |out| {
            binding.emit(out);
            out.node(KT_DESTRUCTURING_DECL, |out| {
                out.token(L_PAREN, "(");
                out.separated(iter::once(first).chain(rest), (COMMA, ","), Builder::child);
                out.token(R_PAREN, ")");
            });
            out.equals();
            out.child(initializer);
        }),
    }
}

/// Builds a function parameter with an optional default expression.
#[must_use]
pub fn parameter(name: &Identifier, type_: &KtType, default: Option<&KtExpr>) -> KtParam {
    KtParam {
        syntax: build(KT_PARAM, |out| {
            out.name(KT_NAME, name);
            out.annotation(type_);
            if let Some(default) = default {
                out.equals();
                out.child(default);
            }
        }),
    }
}

/// Builds a declaration modifier list from recognized soft-keyword spellings.
/// Returns `None` for an empty list or a nonmodifier. Use a typed modifier
/// list from the source tree to carry over annotations.
#[must_use]
pub fn modifiers(keywords: &[&str]) -> Option<KtModifierList> {
    if keywords.is_empty() || !keywords.iter().all(|keyword| is_modifier_keyword(keyword)) {
        return None;
    }
    Some(KtModifierList {
        syntax: build(KT_MODIFIER_LIST, |out| {
            for (index, keyword) in keywords.iter().enumerate() {
                if index != 0 {
                    out.space();
                }
                out.token(IDENT, keyword);
            }
        }),
    })
}

/// Builds a type parameter with an optional upper bound.
#[must_use]
pub fn type_parameter(name: &Identifier, bound: Option<&KtType>) -> KtTypeParam {
    KtTypeParam {
        syntax: build(KT_TYPE_PARAM, |out| {
            if matches!(name.0.as_str(), "out" | "reified") {
                out.node(KT_NAME, |out| out.token(IDENT, &format!("`{}`", name.0)));
            } else {
                out.name(KT_NAME, name);
            }
            if let Some(bound) = bound {
                out.annotation(bound);
            }
        }),
    }
}

/// The body of a function declaration.
#[derive(Copy, Clone, Debug)]
pub enum FunctionBody<'a> {
    /// A brace-delimited function body.
    Block(&'a KtBlock),
    /// An expression introduced with `=`.
    Expression(&'a KtExpr),
    /// A signature in a context that permits omitted bodies.
    None,
}

/// The syntax of a named function declaration.
#[derive(Copy, Clone, Debug)]
pub struct Function<'a> {
    /// Declaration modifiers or annotations, if present.
    pub modifiers: Option<&'a KtModifierList>,
    /// The function's binding name.
    pub name: &'a Identifier,
    /// The type parameters preceding the function name or receiver.
    pub type_parameters: &'a [KtTypeParam],
    /// The extension receiver if present.
    pub receiver: Option<&'a KtType>,
    /// Value parameters in source order.
    pub parameters: &'a [KtParam],
    /// The explicit return type if present.
    pub return_type: Option<&'a KtType>,
    /// The declaration's body form.
    pub body: FunctionBody<'a>,
}

/// Builds a named function declaration with the selected signature and body.
#[must_use]
pub fn function(function: Function<'_>) -> KtFunDecl {
    KtFunDecl {
        syntax: build(KT_FUN_DECL, |out| {
            if let Some(modifiers) = function.modifiers {
                out.child(modifiers);
                out.space();
            }
            out.token(KT_FUN_KW, "fun");
            out.space();
            if !function.type_parameters.is_empty() {
                type_parameters(out, function.type_parameters);
                out.space();
            }
            if let Some(receiver) = function.receiver {
                declaration_receiver(out, receiver);
            }
            out.name(KT_NAME, function.name);
            out.node(KT_PARAM_LIST, |out| {
                out.token(L_PAREN, "(");
                out.comma_list(function.parameters);
                out.token(R_PAREN, ")");
            });
            if let Some(type_) = function.return_type {
                out.annotation(type_);
            }
            match function.body {
                FunctionBody::Block(block) => {
                    out.space();
                    out.child(block);
                }
                FunctionBody::Expression(expr) => {
                    out.equals();
                    out.child(expr);
                }
                FunctionBody::None => {}
            }
        }),
    }
}

/// Builds a block with explicit separators between reused statements.
#[must_use]
pub fn block(statements: &[KtStatement]) -> KtBlock {
    KtBlock {
        syntax: build(KT_BLOCK, |out| braces(out, statements)),
    }
}

/// Selects the keyword of a class-shaped declaration.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ClassKind {
    /// A class.
    Class,
    /// An interface, represented by the same CST kind as a class.
    Interface,
}

/// Builds a named class or interface and its body.
#[must_use]
pub fn class(kind: ClassKind, name: &Identifier, members: &[KtDeclaration]) -> KtClassDecl {
    let keyword = match kind {
        ClassKind::Class => (KT_CLASS_KW, "class"),
        ClassKind::Interface => (KT_INTERFACE_KW, "interface"),
    };
    KtClassDecl {
        syntax: build(KT_CLASS_DECL, |out| container(out, keyword, name, members)),
    }
}

/// Builds a named object declaration and its body.
#[must_use]
pub fn object(name: &Identifier, members: &[KtDeclaration]) -> KtObjectDecl {
    KtObjectDecl {
        syntax: build(KT_OBJECT_DECL, |out| {
            container(out, (KT_OBJECT_KW, "object"), name, members);
        }),
    }
}

/// Builds a type alias with optional type parameters.
#[must_use]
pub fn typealias(
    name: &Identifier,
    parameters: &[KtTypeParam],
    target: &KtType,
) -> KtTypealiasDecl {
    KtTypealiasDecl {
        syntax: build(KT_TYPEALIAS_DECL, |out| {
            out.token(KT_TYPEALIAS_KW, "typealias");
            out.space();
            out.name(KT_NAME, name);
            if !parameters.is_empty() {
                type_parameters(out, parameters);
            }
            out.equals();
            out.child(target);
        }),
    }
}

fn type_parameters(out: &mut Builder, parameters: &[KtTypeParam]) {
    out.node(KT_TYPE_PARAM_LIST, |out| {
        out.token(LT, "<");
        out.comma_list(parameters);
        out.token(GT, ">");
    });
}

fn container(
    out: &mut Builder,
    keyword: (SyntaxKind, &str),
    name: &Identifier,
    members: &[KtDeclaration],
) {
    out.token(keyword.0, keyword.1);
    out.space();
    out.name(KT_NAME, name);
    out.space();
    out.node(KT_CLASS_BODY, |out| braces(out, members));
}

fn braces<T: crate::parser::AstNode>(out: &mut Builder, items: &[T]) {
    out.token(L_BRACE, "{");
    if !items.is_empty() {
        out.space();
        out.separated(items, (SEMICOLON, ";"), Builder::child);
        out.space();
    }
    out.token(R_BRACE, "}");
}
