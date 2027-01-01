// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a call has to keep when the method it calls gets another access or
//! another name: it still reaches the method, and nothing nearer takes the
//! new name from it.

use rowan::TextSize;
use smol_str::format_smolstr;
use vlie_item_tree::Visibility;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::significant_range;
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::*;

use super::clash::ResolvedSignature;
use super::declaration::effective_member_access;
use super::family::{FamilyMember, member_constructor_item, member_function_item};
use super::options::AccessModifier;
use crate::access::Access;
use crate::implementation::{all_supertypes, class_of};
use crate::navigation::symbol_at;
use crate::refactor::change_signature::{Refusal, conflicts};

/// Checks that the code at `offset` can use the changed member with its new
/// access (JLS 6.6). `call` is the call there, if one is written.
///
/// # Errors
/// Returns [`Refusal::InvalidAccess`] when it can't.
pub(super) fn check_caller_access<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    root: &SyntaxNode,
    offset: TextSize,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
    call: Option<&SyntaxNode>,
) -> Result<(), Refusal> {
    let Some(requested) = sig.access else {
        return Ok(());
    };
    if requested >= sig.old_access {
        return Ok(());
    }
    let member = symbol_at(db, file, offset)
        .and_then(|symbol| family.iter().find(|m| m.symbol == symbol))
        .or_else(|| family.first())
        .ok_or(Refusal::InvalidAccess)?;
    let (declared, is_static) = if member.is_constructor {
        let item = member_constructor_item(db, member.member).ok_or(Refusal::SyntaxError)?;
        (item.visibility, false)
    } else {
        let item = member_function_item(db, member.member).ok_or(Refusal::SyntaxError)?;
        let is_static = item.modifiers.contains(vlie_item_tree::Modifiers::STATIC);
        (item.visibility, is_static)
    };
    let current = AccessModifier::from_visibility(declared);
    let visibility = match effective_member_access(member, current, requested) {
        AccessModifier::Public => return Ok(()),
        AccessModifier::Protected => Visibility::Protected,
        AccessModifier::Package => Visibility::PackagePrivate,
        AccessModifier::Private => Visibility::Private,
    };
    let access = Access::at(db, file, root, offset);
    // Outside its package `new C()` can't use a protected constructor, only
    // a subclass's `super(...)` or an anonymous class can (JLS 6.6.2.2).
    let creates = call.is_some_and(|call| {
        matches!(call.kind(), NEW_EXPR | KT_CALL_EXPR)
            && !call.children().any(|c| c.kind() == CLASS_BODY)
    });
    if member.is_constructor && visibility == Visibility::Protected {
        let package = crate::navigation::file_package(db, file);
        return if !creates || package == member.owner.fqn(db).package {
            Ok(())
        } else {
            Err(Refusal::InvalidAccess)
        };
    }
    let receiver = call
        .filter(|_| !is_static && !member.is_constructor)
        .and_then(|call| match receiver(call) {
            Receiver::Expression(receiver) => Some(receiver),
            Receiver::None | Receiver::Super => None,
        })
        .and_then(|receiver| {
            let range = significant_range(root, receiver.text_range());
            crate::expression_types::expression_type(db, file, range)
        })
        .and_then(|ty| class_of(db, ty));
    if access.visible(member.owner, visibility, receiver) {
        Ok(())
    } else {
        Err(Refusal::InvalidAccess)
    }
}

/// What a call or method reference is made on.
pub(super) enum Receiver {
    /// Nothing: the method stands by its simple name, or the call is one of a
    /// constructor.
    None,
    /// `super`, of the class itself or of another, which gives the method of
    /// the supertype and none that overrides it.
    Super,
    Expression(SyntaxNode),
}

/// The receiver of `site`, a Java or Kotlin call or method reference.
pub(super) fn receiver(site: &SyntaxNode) -> Receiver {
    // Kotlin puts `x.f<A>` in a node of its own before the arguments.
    let callee = site.first_child().filter(|c| {
        c.kind() == KT_CALL_EXPR && c.children().all(|part| part.kind() != KT_VALUE_ARG_LIST)
    });
    let Some(first) = callee.as_ref().unwrap_or(site).first_child() else {
        return Receiver::None;
    };
    // `x.<A>f()` has the receiver itself beside the type arguments and the
    // name, and `<A>super()` calls a constructor.
    let named = site.kind() == CALL_EXPR && site.children().any(|c| c.kind() == NAME_REF);
    let found = match first.kind() {
        _ if named || matches!(site.kind(), METHOD_REF_EXPR | KT_CALLABLE_REF) => Some(first),
        FIELD_ACCESS_EXPR | KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR => first.first_child(),
        _ => None,
    };
    match found {
        Some(found) if matches!(found.kind(), SUPER_EXPR | KT_SUPER_EXPR) => Receiver::Super,
        Some(found) => Receiver::Expression(found),
        None => Receiver::None,
    }
}

/// Checks that a call by simple name still finds the renamed method. The
/// innermost class with a method of the name is the one that Java searches
/// (JLS 15.12.1), and a static import comes after every class.
///
/// # Errors
/// Returns [`Refusal::InvalidOption`] when a nearer class has the new name.
pub(super) fn check_not_shadowed<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    call: &SyntaxNode,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    let by_name = matches!(receiver(call), Receiver::None);
    if !sig.name_changed || sig.is_constructor || !by_name {
        return Ok(());
    }
    let start = significant_range(root, call.text_range()).start();
    let access = Access::at(db, file, root, start);
    for &class in &access.classes {
        let mut searched = std::iter::once(class).chain(all_supertypes(db, access.view, class));
        if searched.any(|class| family.iter().any(|member| member.owner == class)) {
            return Ok(());
        }
        let taken = std::iter::once(class)
            .chain(all_supertypes(db, access.view, class))
            .any(|class| !conflicts::methods(db, access.view, class, &sig.new_name).is_empty());
        if taken {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "`name`: a call by simple name would mean the `{}` of a nearer class; choose \
                 another name",
                sig.new_name
            )));
        }
    }
    Ok(())
}
