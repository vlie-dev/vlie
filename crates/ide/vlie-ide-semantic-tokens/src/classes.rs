// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class of a resolved symbol and what its declaration says about it
//! (SPC-0320).

use vlie_item_tree::{Annotation, Modifiers};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::DefKind;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile};

use super::{TokenType, locals, modifier};
use vlie_ide_symbol_queries::navigation::type_decl;

/// The class of a resolved symbol, with the modifiers its declaration
/// carries, a library member's in the copy `view` reads, whose members its
/// index counts.
pub(super) fn def_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    root: &SyntaxNode,
) -> Option<(TokenType, u32)> {
    match symbol {
        DefKind::Type(tid) => {
            let decl = type_decl(db, view, *tid);
            let modifiers = decl.modifiers(db);
            let mut bits = library_bit(&tid.origin(db), &tid.fqn(db).package);
            if modifiers.contains(Modifiers::ABSTRACT) || modifiers.is_sealed() {
                bits |= modifier::ABSTRACT;
            }
            bits |= deprecated_bit(&decl.annotations(db));
            let kind = match decl.kind(db) {
                DeclKind::Interface | DeclKind::FunInterface => TokenType::Interface,
                DeclKind::Enum => TokenType::Enum,
                DeclKind::AnnotationDecl => TokenType::Decorator,
                DeclKind::Object | DeclKind::CompanionObject => {
                    bits |= modifier::STATIC;
                    TokenType::Class
                }
                DeclKind::Class | DeclKind::Record | DeclKind::ValueClass | DeclKind::Error => {
                    TokenType::Class
                }
            };
            Some((kind, bits))
        }
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            let decl = type_decl(db, view, member.owner);
            let found = decl.member(db, member.index)?;
            let mut bits = library_bit(&member.owner.origin(db), &member.owner.fqn(db).package);
            if found.modifiers.contains(Modifiers::STATIC)
                || matches!(decl.kind(db), DeclKind::CompanionObject | DeclKind::Object)
            {
                bits |= modifier::STATIC;
            }
            if found.modifiers.contains(Modifiers::ABSTRACT) {
                bits |= modifier::ABSTRACT;
            }
            bits |= deprecated_bit(&found.annotations);
            let kind = match found.kind {
                MemberDeclKind::Method {
                    receiver_type_index,
                    ..
                } => {
                    if found.modifiers.contains(Modifiers::SUSPEND) {
                        bits |= modifier::ASYNC;
                    }
                    if receiver_type_index.is_some() {
                        bits |= modifier::EXTENSION;
                    }
                    if decl.is_kotlin_file_facade(db) {
                        TokenType::Function
                    } else {
                        TokenType::Method
                    }
                }
                // Constructing a class uses the class too.
                MemberDeclKind::Constructor { .. } => {
                    bits |= deprecated_bit(&decl.annotations(db));
                    TokenType::Class
                }
                MemberDeclKind::EnumConstant => {
                    bits |= modifier::READONLY | modifier::STATIC;
                    TokenType::EnumMember
                }
                MemberDeclKind::Field { is_const, .. } => {
                    if is_const || found.modifiers.contains(Modifiers::FINAL) {
                        bits |= modifier::READONLY;
                    }
                    TokenType::Property
                }
                MemberDeclKind::Property {
                    is_var,
                    receiver_type_index,
                    ..
                } => {
                    bits |= if is_var {
                        modifier::MUTABLE
                    } else {
                        modifier::READONLY
                    };
                    if receiver_type_index.is_some() {
                        bits |= modifier::EXTENSION;
                    }
                    TokenType::Property
                }
            };
            Some((kind, bits))
        }
        DefKind::Local {
            body_owner,
            binding,
        } => locals::class(db, *body_owner, *binding, root),
        DefKind::TypeAlias(_) => Some((TokenType::Type, 0)),
        DefKind::TypeParam { .. } => Some((TokenType::TypeParameter, 0)),
        DefKind::Package(_) => Some((TokenType::Namespace, 0)),
    }
}

/// Typealias uses inherit the deprecation of the type to which they expand.
pub(super) fn alias_modifiers<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    loc: vlie_declaration_index::TypeAliasLoc<'db>,
) -> u32 {
    let Some(tid) = vlie_ide_symbol_queries::navigation::alias_class(db, file, loc) else {
        return 0;
    };
    let view = vlie_ide_symbol_queries::navigation::symbol_view(db, file);
    deprecated_bit(&type_decl(db, view, tid).annotations(db))
}

/// The `deprecated` bit for a declaration annotated `@Deprecated`.
fn deprecated_bit(annotations: &[Annotation]) -> u32 {
    if annotations.iter().any(|a| a.simple_name_is("Deprecated")) {
        modifier::DEPRECATED
    } else {
        0
    }
}

/// The `defaultLibrary` bit for a declaration of the JDK or the Kotlin
/// standard library, which a class file in `java.`, `javax.` or `kotlin.`
/// declares.
fn library_bit(origin: &DeclOrigin, package: &str) -> u32 {
    let library = !matches!(origin, DeclOrigin::Source(_))
        && ["java.", "javax.", "kotlin."]
            .iter()
            .any(|p| package.starts_with(p) || package == p.trim_end_matches('.'));
    if library {
        modifier::DEFAULT_LIBRARY
    } else {
        0
    }
}
