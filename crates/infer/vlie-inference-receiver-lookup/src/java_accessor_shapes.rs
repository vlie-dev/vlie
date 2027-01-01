// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recognizes Java getter and setter shapes exposed as Kotlin properties.

use vlie_salsa::TypeId;

use vlie_inference_context::context::InferenceContext;

/// Which getters make a property of a name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Getters {
    /// Each one, so that one the code can't access is reported where the code
    /// can access none.
    Any,
    /// The ones the code can access, where a field or property of the name
    /// is hidden from it and is what a hidden getter leaves to report.
    Accessible,
}

/// Maximum structural recursion depth for `same_type`.
pub const MAX_TYPE_DEPTH: usize = 64;

/// Whether `kotlin_type` declares a function named `name`, as Kotlin's
/// `Collection` declares `isEmpty()`.
pub fn declares_function(ctx: &InferenceContext<'_>, kotlin_type: TypeId<'_>, name: &str) -> bool {
    ctx.type_decl(kotlin_type)
        .members_named_in(
            ctx.db,
            vlie_core::Language::Kotlin,
            &vlie_item_tree::Name::new(name),
        )
        .iter()
        .any(|m| {
            matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Method { .. }
            )
        })
}

/// Whether `member` of `owner` is an instance method with `arity` parameters
/// and no type parameters of its own. The arity is the provider's, since a
/// classpath member's [`vlie_declaration_types::MemberDeclKind`] lists no parameters.
pub fn has_accessor_shape(
    ctx: &InferenceContext<'_>,
    owner: TypeId<'_>,
    member: &vlie_declaration_types::MemberDecl,
    arity: usize,
) -> bool {
    let vlie_declaration_types::MemberDeclKind::Method { params, .. } = &member.kind else {
        return false;
    };
    let decl = ctx.type_decl(owner);
    let declared = decl
        .member_param_count(ctx.db, member.member_index)
        .unwrap_or(params.len());
    declared == arity
        && !member.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        && !decl.member_declares_type_params(ctx.db, member.member_index)
}

/// The Kotlin side of `owner` when it is a mapped JVM type:
/// `kotlin.collections.Collection` for `java.util.Collection`.
pub fn kotlin_side_of_mapped<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let fqn = owner.fqn_ref(ctx.db);
    let pkg = fqn.package.as_str();
    if !pkg.starts_with("java.") {
        return None;
    }
    let mut buf = [0u8; 64];
    let mut len = 0usize;
    let mut push_bytes = |bytes: &[u8]| -> Option<()> {
        let end = len.checked_add(bytes.len())?;
        buf.get_mut(len..end)?.copy_from_slice(bytes);
        len = end;
        Some(())
    };
    push_bytes(pkg.as_bytes())?;
    for seg in fqn.class_path.iter() {
        push_bytes(b".")?;
        push_bytes(seg.as_bytes())?;
    }
    let jvm = std::str::from_utf8(buf.get(..len)?).ok()?;
    // The package is the leading lowercase segments; a nested class such as
    // `Map.Entry` keeps its outer class in the name.
    let kotlin = vlie_metadata_kotlin::kotlin_mapped_name(jvm)?;
    let class_start = kotlin
        .split('.')
        .take_while(|seg| !seg.starts_with(char::is_uppercase))
        .map(|seg| seg.len() + 1)
        .sum::<usize>();
    let split = class_start.checked_sub(1)?;
    let package = kotlin.get(..split)?;
    let name = kotlin.get(split..)?.strip_prefix('.')?;
    vlie_declaration_index::resolve_type_id_from(ctx.db, ctx.file, package, name)
}
