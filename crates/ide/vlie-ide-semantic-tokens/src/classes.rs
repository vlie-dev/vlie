// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class of a resolved symbol and what its declaration says about it
//! (SPC-0320).

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{Annotation, MemberItem, Modifiers};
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
            if let Some(local) = vlie_hir_queries::local_class_item(db, *tid) {
                return Some(class_token(
                    local.kind.into(),
                    local.modifiers,
                    &local.annotations,
                    0,
                ));
            }
            let decl = type_decl(db, view, *tid);
            let bits = library_bit(&tid.origin(db), &tid.fqn(db).package);
            Some(class_token(
                decl.kind(db),
                decl.modifiers(db),
                &decl.annotations(db),
                bits,
            ))
        }
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            if matches!(
                member.owner.origin_ref(db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            ) {
                return body_member_class(db, *member);
            }
            let decl = type_decl(db, view, member.owner);
            let found = decl.member(db, member.index)?;
            let mut bits = library_bit(&member.owner.origin(db), &member.owner.fqn(db).package);
            bits |= member_bits(found.modifiers, &found.annotations, decl.kind(db));
            let kind = match found.kind {
                MemberDeclKind::Method {
                    receiver_type_index,
                    ..
                } => {
                    bits |= function_bits(found.modifiers, receiver_type_index.is_some());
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
                    bits |= field_bits(found.modifiers, is_const);
                    TokenType::Property
                }
                MemberDeclKind::Property {
                    is_var,
                    receiver_type_index,
                    ..
                } => {
                    bits |= property_bits(is_var, receiver_type_index.is_some());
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

/// The same classification for a class declaration from the item tree or
/// from the declaration provider.
fn class_token(
    kind: DeclKind,
    modifiers: Modifiers,
    annotations: &[Annotation],
    mut bits: u32,
) -> (TokenType, u32) {
    if modifiers.contains(Modifiers::ABSTRACT) || modifiers.is_sealed() {
        bits |= modifier::ABSTRACT;
    }
    bits |= deprecated_bit(annotations);
    let kind = match kind {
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
    (kind, bits)
}

/// The member indices of a local or anonymous class count the declarations
/// in its HIR body, not the members of a file-level declaration provider.
fn body_member_class(db: &dyn Db, member: MemberId<'_>) -> Option<(TokenType, u32)> {
    let owner = vlie_hir_queries::local_class_item(db, member.owner);
    let owner_kind = owner
        .as_ref()
        .map_or(DeclKind::Class, |class| class.kind.into());
    let item = vlie_ide_symbol_queries::navigation::body_member_item(db, member)?;
    let (kind, modifiers, annotations, extra) = match &item {
        MemberItem::Method(function) => (
            TokenType::Method,
            function.modifiers,
            function.annotations.as_ref(),
            function_bits(function.modifiers, function.receiver_type.is_some()),
        ),
        MemberItem::Property(property) => (
            TokenType::Property,
            property.modifiers,
            property.annotations.as_ref(),
            property_bits(property.is_var, property.receiver_type.is_some()),
        ),
        MemberItem::Field(field) => (
            TokenType::Property,
            field.modifiers,
            field.annotations.as_ref(),
            field_bits(field.modifiers, field.modifiers.contains(Modifiers::CONST)),
        ),
        MemberItem::Constructor(constructor) => (
            TokenType::Class,
            constructor.modifiers,
            constructor.annotations.as_ref(),
            owner
                .as_ref()
                .map_or(0, |class| deprecated_bit(&class.annotations)),
        ),
        MemberItem::EnumConstant(constant) => (
            TokenType::EnumMember,
            Modifiers::STATIC,
            constant.annotations.as_ref(),
            modifier::READONLY,
        ),
        MemberItem::Initializer(_) | MemberItem::Nested(_) | MemberItem::TypeAlias(_) => {
            return None;
        }
    };
    Some((
        kind,
        extra | member_bits(modifiers, annotations, owner_kind),
    ))
}

fn member_bits(modifiers: Modifiers, annotations: &[Annotation], owner: DeclKind) -> u32 {
    let mut bits = deprecated_bit(annotations);
    if modifiers.contains(Modifiers::STATIC)
        || matches!(owner, DeclKind::CompanionObject | DeclKind::Object)
    {
        bits |= modifier::STATIC;
    }
    if modifiers.contains(Modifiers::ABSTRACT) {
        bits |= modifier::ABSTRACT;
    }
    bits
}

fn function_bits(modifiers: Modifiers, extension: bool) -> u32 {
    (if modifiers.contains(Modifiers::SUSPEND) {
        modifier::ASYNC
    } else {
        0
    }) | if extension { modifier::EXTENSION } else { 0 }
}

fn property_bits(is_var: bool, extension: bool) -> u32 {
    (if is_var {
        modifier::MUTABLE
    } else {
        modifier::READONLY
    }) | if extension { modifier::EXTENSION } else { 0 }
}

fn field_bits(modifiers: Modifiers, is_const: bool) -> u32 {
    if is_const || modifiers.contains(Modifiers::FINAL) {
        modifier::READONLY
    } else {
        0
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
