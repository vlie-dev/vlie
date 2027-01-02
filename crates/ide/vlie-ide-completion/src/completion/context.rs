// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which candidates the syntax around the cursor asks for (SPC-0300).

use rowan::TextSize;
use vlie_core::Language;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Type;

use super::callables;
use super::receiver::{
    Receiver, Value, named_type, receiver_before, receiver_class, receiver_value, type_qualifier,
};

/// Where the cursor is.
pub(super) enum Context<'db> {
    /// After `receiver.` or `receiver?.`, or after `Type.` for statics and
    /// member types.
    Members {
        /// The receiver's class, which a type parameter or a function type
        /// has none of.
        owner: Option<TypeId<'db>>,
        statics: bool,
        value: Option<Value<'db>>,
    },
    /// After `Type.` where only a type can go: in a type, or after `new`.
    MemberTypes { owner: TypeId<'db> },
    /// After `array.`, in Java.
    ArrayMembers,
    /// After `value.` where the value's type is unknown, which nothing can
    /// follow that completion could name (REQ-9330), or after the last name
    /// of an import.
    Untyped,
    /// After `receiver::`, with the value extensions are read for.
    MethodReference {
        owner: Option<TypeId<'db>>,
        value: Option<Value<'db>>,
    },
    /// After a Kotlin `::` with no qualifier.
    CallableReference,
    /// After `@`.
    Annotation,
    /// After `package.` outside an import. `types` where only a type can go.
    Package { qualifier: String, types: bool },
    /// In an import, after the qualifier written so far.
    Import { qualifier: String },
    /// Where only a type can go.
    Type,
    /// Anywhere else.
    Name,
}

/// Where the cursor is, as far as the syntax tree alone tells, from the
/// token `before` typed last.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Position {
    /// In an import directive, where only types and packages go (REQ-1353).
    Import,
    /// After `.`, `?.` or `::`, where the qualifier decides what follows.
    Qualified,
    /// After `@`.
    Annotation,
    /// Where only a type can go.
    Type,
    /// Anywhere else.
    Name,
}

pub(super) fn position(before: Option<&SyntaxToken>, at: TextSize) -> Position {
    let Some(before) = before else {
        return Position::Name;
    };
    if import_at(before, at).is_some() {
        return Position::Import;
    }
    match before.text() {
        "." | "?." | "::" => Position::Qualified,
        "@" => Position::Annotation,
        "new" | "extends" | "implements" | "throws" | "instanceof" | "is" | "as" | "as?" => {
            Position::Type
        }
        ":" if before.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::KT_PARAM
                    | SyntaxKind::KT_PROPERTY_DECL
                    | SyntaxKind::KT_FUN_DECL
                    | SyntaxKind::KT_CLASS_DECL
                    | SyntaxKind::KT_OBJECT_DECL
                    | SyntaxKind::KT_SUPER_TYPE_LIST
            )
        }) =>
        {
            Position::Type
        }
        _ => Position::Name,
    }
}

/// The import directive that a cursor at `at`, after the token `before`, is
/// in. One ends with its `;` or, in Kotlin, at the end of its line, unless
/// its path is still open there.
fn import_at(before: &SyntaxToken, at: TextSize) -> Option<SyntaxNode> {
    let import = before.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
        )
    })?;
    let ended = match before.text() {
        ";" => true,
        "." | "import" => false,
        _ => import.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE && line_ends(before, at),
    };
    (!ended).then_some(import)
}

/// What an import offers after the token `before` of its directive: the
/// packages and types under the path written so far, and nothing once the
/// path has its last name.
fn import_context<'db>(import: &SyntaxNode, before: &SyntaxToken) -> Context<'db> {
    if !matches!(before.text(), "." | "import" | "static") {
        return Context::Untyped;
    }
    let qualifier: Vec<SyntaxToken> = crate::navigation::name_segments(import)
        .into_iter()
        .filter(|t| t.text_range().end() <= before.text_range().end())
        .collect();
    Context::Import {
        qualifier: dotted_name(&qualifier),
    }
}

/// The qualified name that `segments` spell, without the backticks Kotlin
/// writes some of them in.
pub(super) fn dotted_name(segments: &[SyntaxToken]) -> String {
    let names: Vec<&str> = segments
        .iter()
        .map(|t| vlie_parse_queries::identifier_name(t.text()))
        .collect();
    names.join(".")
}

/// Whether a line ends between the token `before` and `at`, where Kotlin
/// ends a statement.
pub(super) fn line_ends(before: &SyntaxToken, at: TextSize) -> bool {
    std::iter::successors(before.next_token(), SyntaxToken::next_token)
        .take_while(|t| t.text_range().start() < at)
        .any(|t| t.kind() == SyntaxKind::NEWLINE)
}

/// What the cursor at `at`, after the token `before`, asks for.
pub(super) fn context<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    before: Option<&SyntaxToken>,
    at: TextSize,
) -> Context<'db> {
    let Some(before) = before else {
        return Context::Name;
    };
    match position(Some(before), at) {
        Position::Import => {
            import_at(before, at).map_or(Context::Name, |import| import_context(&import, before))
        }
        Position::Qualified => qualified_context(db, file, before),
        Position::Annotation => Context::Annotation,
        Position::Type => Context::Type,
        Position::Name => Context::Name,
    }
}

/// What the `.`, `?.` or `::` token `before` asks for after its qualifier.
fn qualified_context<'db>(db: &'db dyn Db, file: SourceFile, before: &SyntaxToken) -> Context<'db> {
    if let Some(qualifier) = type_qualifier(before) {
        // `java.util.` in a type position is a package qualifier.
        return match named_type(db, file, &qualifier) {
            Some(owner) => Context::MemberTypes { owner },
            None => Context::Package {
                qualifier: dotted_name(&qualifier),
                types: true,
            },
        };
    }
    let kotlin = file.language(db) != Language::Java;
    let Some(receiver) = receiver_before(before) else {
        return if kotlin && callables::unqualified_reference(before) {
            Context::CallableReference
        } else {
            Context::Untyped
        };
    };
    let value = |owner| {
        let mut value = receiver_value(db, file, &receiver, owner)?;
        if before.text() == "?."
            && value.ty.nullability(db) == vlie_type_model::Nullability::Nullable
        {
            value.ty = Type::new(
                db,
                value.ty.kind(db).clone(),
                vlie_type_model::Nullability::NotNull,
            );
        }
        Some(value)
    };
    let of_value = |owner| {
        if before.text() == "::" {
            Context::MethodReference {
                owner,
                value: value(owner),
            }
        } else {
            Context::Members {
                owner,
                statics: false,
                value: value(owner),
            }
        }
    };
    match (receiver_class(db, file, &receiver, kotlin), before.text()) {
        (None, _) => Context::Untyped,
        (Some(Receiver::Package), _) => Context::Package {
            qualifier: dotted_name(&crate::navigation::name_segments(&receiver)),
            types: false,
        },
        (Some(Receiver::Array), "::") => {
            vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").map_or(
                Context::Untyped,
                |owner| Context::MethodReference {
                    owner: Some(owner),
                    value: None,
                },
            )
        }
        (Some(Receiver::Array), _) => Context::ArrayMembers,
        (Some(Receiver::Type(owner)), "::") => Context::MethodReference {
            owner: Some(owner),
            value: value(Some(owner)),
        },
        (Some(Receiver::Type(owner)), _) => Context::Members {
            owner: Some(owner),
            statics: true,
            value: value(Some(owner)),
        },
        (Some(Receiver::Value(owner)), _) => of_value(Some(owner)),
        (Some(Receiver::Classless), _) => of_value(None),
    }
}

/// Whether the cursor, after the token `before`, starts a statement: right
/// after a block's or a Kotlin lambda's `{`, a case label, the arrow of a
/// `when` entry or of a lambda, a statement header's `)`, `else` or `do`, or
/// after a statement of a block that ends there, with `;` or `}` in Java and
/// with a line break in Kotlin.
pub(super) fn statement_start(before: Option<&SyntaxToken>, at: TextSize) -> bool {
    let Some(before) = before else {
        return false;
    };
    let holds_statements = |n: &SyntaxNode| {
        matches!(
            n.kind(),
            SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK | SyntaxKind::SWITCH_CASE
        )
    };
    let parent = before.parent();
    let opens = match before.text() {
        "{" | ":" => {
            parent.is_some_and(|p| holds_statements(&p) || p.kind() == SyntaxKind::KT_LAMBDA_EXPR)
        }
        "->" => parent.is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::SWITCH_RULE | SyntaxKind::KT_WHEN_ENTRY | SyntaxKind::KT_LAMBDA_EXPR
            )
        }),
        ")" => parent.is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::IF_STMT
                    | SyntaxKind::WHILE_STMT
                    | SyntaxKind::FOR_STMT
                    | SyntaxKind::FOR_EACH_STMT
                    | SyntaxKind::KT_IF_EXPR
                    | SyntaxKind::KT_WHILE_STMT
                    | SyntaxKind::KT_FOR_STMT
            )
        }),
        "else" | "do" => parent.is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::IF_STMT
                    | SyntaxKind::DO_WHILE_STMT
                    | SyntaxKind::KT_IF_EXPR
                    | SyntaxKind::KT_DO_WHILE_STMT
            )
        }),
        _ => false,
    };
    if opens {
        return true;
    }
    let end = before.text_range().end();
    let ends_statement = before
        .parent_ancestors()
        .take_while(|n| n.text_range().end() == end)
        .any(|n| n.parent().is_some_and(|p| holds_statements(&p)));
    if !ends_statement {
        return false;
    }
    if matches!(before.text(), ";" | "}") {
        return true;
    }
    line_ends(before, at)
}
