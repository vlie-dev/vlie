// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution, type-checking, per-caller import printing, and Java-to-Kotlin
//! translation of added-parameter default argument expressions.

use rowan::TextSize;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Language, SyntaxKind::*};
use vlie_def::{MemberDeclKind, TypeRef};
use vlie_infer::SubtypeChecker;
use vlie_parser::{ParseMode, SyntaxNode};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_types::{Nullability, PrimitiveType as SemPrimitive, Type, TypeKind};

use super::family::FamilyMember;
use crate::navigation::type_decl;
use crate::refactor::change_signature::Refusal;
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};

/// A validated, resolved default argument expression for an added parameter.
#[derive(Clone, Debug)]
pub enum ResolvedDefault<'db> {
    /// A literal (`0`, `1L`, `1.5`, `true`, `false`, `'a'`, `"s"`, `null`).
    Literal(SmolStr),
    /// Unary prefix (`-`, `+`, `!`) over a resolved default expression.
    Unary {
        /// Operator token text (`-`, `+`, `!`).
        op: SmolStr,
        /// Inner expression.
        inner: Box<ResolvedDefault<'db>>,
    },
    /// Parenthesized expression.
    Paren(Box<ResolvedDefault<'db>>),
    /// Constructor invocation (`new T(args...)` in Java, `T(args...)` in Kotlin).
    New {
        /// Constructed type.
        ty: Type<'db>,
        /// Resolved constructor arguments.
        args: Vec<ResolvedDefault<'db>>,
    },
    /// Static field or enum constant access (`T.FIELD`).
    StaticField {
        /// Declaring type.
        owner: Type<'db>,
        /// Member name.
        field: SmolStr,
    },
    /// Static method invocation (`T.method(args...)`).
    StaticCall {
        /// Declaring type.
        owner: Type<'db>,
        /// Method name.
        method: SmolStr,
        /// Resolved call arguments.
        args: Vec<ResolvedDefault<'db>>,
    },
    /// Raw Java expression verified to parse cleanly, allowed only in Java
    /// call sites within the declaring file/package.
    RawJava {
        /// Original expression text.
        text: SmolStr,
        /// Declaring file's package.
        package: SmolStr,
    },
}

impl<'db> ResolvedDefault<'db> {
    /// Parses, resolves, and type-checks `raw` in `primary`'s scope against
    /// `expected_type`.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] when `raw` does not parse as a single
    /// expression, references an unresolved type or member, or is incompatible
    /// with `expected_type`.
    pub(crate) fn parse_and_check(
        db: &'db dyn Db,
        primary: &FamilyMember<'db>,
        raw: &str,
        expected_type: Option<Type<'db>>,
    ) -> Result<Self, Refusal> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(Refusal::InvalidOption(SmolStr::new_static(
                "default argument expression must not be empty",
            )));
        }
        let probe = format!("class Probe {{ void m() {{ f({trimmed}); }} }}\n");
        let parse = vlie_parser::parse_text("Probe.java", &probe, Language::Java, ParseMode::Full);
        if !parse.errors.is_empty() {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "invalid default expression `{trimmed}`"
            )));
        }
        let arg_list = parse
            .cst()
            .descendants()
            .find(|n| n.kind() == ARG_LIST)
            .ok_or_else(|| {
                Refusal::InvalidOption(format_smolstr!("invalid default expression `{trimmed}`"))
            })?;
        let args: Vec<_> = arg_list.children().collect();
        if args.len() != 1 || args[0].text().to_string().trim() != trimmed {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "default value `{trimmed}` must be a single expression"
            )));
        }
        let (resolved, expr_ty) = resolve_expr(db, primary, &args[0])?;
        if let (Some(actual), Some(expected)) = (expr_ty, expected_type) {
            check_assignable(db, primary.view, actual, expected, trimmed)?;
        }
        Ok(resolved)
    }

    /// Renders this default expression at `offset` in `file`, using `writer`
    /// (`#1017` `TypeWriter`) to write types with the caller's imports and
    /// translating Java syntax to Kotlin when `file` is Kotlin.
    ///
    /// # Errors
    /// Returns [`Refusal::UnrepresentableType`] when a referenced type cannot
    /// be written in the caller's scope, or [`Refusal::InvalidOption`] when a
    /// raw Java-only expression cannot be used in another package or in Kotlin.
    pub(crate) fn render(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        _offset: TextSize,
        writer: &mut TypeWriter<'db>,
    ) -> Result<String, Refusal> {
        let is_kotlin = file.language(db).is_kotlin();
        match self {
            Self::Literal(text) => Ok(render_literal(text, is_kotlin)),
            Self::Unary { op, inner } => {
                let inner_str = inner.render(db, file, _offset, writer)?;
                Ok(format!("{op}{inner_str}"))
            }
            Self::Paren(inner) => {
                let inner_str = inner.render(db, file, _offset, writer)?;
                Ok(format!("({inner_str})"))
            }
            Self::New { ty, args } => {
                let ty_str = write_type(db, *ty, is_kotlin, writer)?;
                let mut rendered_args = Vec::with_capacity(args.len());
                for arg in args {
                    rendered_args.push(arg.render(db, file, _offset, writer)?);
                }
                let joined = rendered_args.join(", ");
                if is_kotlin {
                    Ok(format!("{ty_str}({joined})"))
                } else {
                    Ok(format!("new {ty_str}({joined})"))
                }
            }
            Self::StaticField { owner, field } => {
                let owner_str = write_type(db, *owner, is_kotlin, writer)?;
                Ok(format!("{owner_str}.{field}"))
            }
            Self::StaticCall {
                owner,
                method,
                args,
            } => {
                let owner_str = write_type(db, *owner, is_kotlin, writer)?;
                let mut rendered_args = Vec::with_capacity(args.len());
                for arg in args {
                    rendered_args.push(arg.render(db, file, _offset, writer)?);
                }
                Ok(format!(
                    "{owner_str}.{method}({})",
                    rendered_args.join(", ")
                ))
            }
            Self::RawJava { text, package } => {
                if is_kotlin {
                    return Err(Refusal::InvalidOption(format_smolstr!(
                        "default expression `{text}` cannot be translated to Kotlin"
                    )));
                }
                let caller_pkg = crate::navigation::file_package(db, file);
                if caller_pkg != *package {
                    return Err(Refusal::InvalidOption(format_smolstr!(
                        "default expression `{text}` cannot be resolved in package `{caller_pkg}`"
                    )));
                }
                Ok(text.to_string())
            }
        }
    }
}

fn render_literal(text: &str, is_kotlin: bool) -> String {
    if is_kotlin && let Some(stripped) = text.strip_suffix('l') {
        // Kotlin requires uppercase `L` for Long literals.
        return format!("{stripped}L");
    }
    text.to_owned()
}

fn write_type<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    is_kotlin: bool,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    // Constructor invocations and static member qualifiers never carry `?` or `!`
    // in Kotlin syntax.
    let non_null = if is_kotlin {
        Type::new(db, ty.kind(db).clone(), Nullability::NotNull)
    } else {
        ty
    };
    let written = writer
        .write(non_null, Slot::Other)
        .map_err(|_| Refusal::UnrepresentableType)?;
    match (written, is_kotlin) {
        (TypeSyntax::Java(n), false) => Ok(vlie_parser::AstNode::syntax(&n).text().to_string()),
        (TypeSyntax::Kotlin(n), true) => Ok(vlie_parser::AstNode::syntax(&n).text().to_string()),
        _ => Err(Refusal::UnrepresentableType),
    }
}

fn resolve_expr<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    node: &SyntaxNode,
) -> Result<(ResolvedDefault<'db>, Option<Type<'db>>), Refusal> {
    let text = node.text().to_string();
    let trimmed = text.trim();
    match node.kind() {
        LITERAL_EXPR => {
            let ty = infer_literal_type(db, primary, trimmed)?;
            Ok((ResolvedDefault::Literal(SmolStr::new(trimmed)), ty))
        }
        PAREN_EXPR => {
            let inner_node = node.first_child().ok_or(Refusal::SyntaxError)?;
            let (inner, ty) = resolve_expr(db, primary, &inner_node)?;
            Ok((ResolvedDefault::Paren(Box::new(inner)), ty))
        }
        UNARY_EXPR => {
            let op_tok = node
                .children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| matches!(t.kind(), MINUS | PLUS | BANG));
            let inner_node = node.first_child();
            if let (Some(op), Some(inner_node)) = (op_tok, inner_node) {
                let (inner, ty) = resolve_expr(db, primary, &inner_node)?;
                return Ok((
                    ResolvedDefault::Unary {
                        op: SmolStr::new(op.text()),
                        inner: Box::new(inner),
                    },
                    ty,
                ));
            }
            raw_fallback(db, primary, trimmed)
        }
        NEW_EXPR => resolve_new_expr(db, primary, node),
        FIELD_ACCESS_EXPR => resolve_static_field(db, primary, node),
        CALL_EXPR => resolve_static_call(db, primary, node),
        _ => raw_fallback(db, primary, trimmed),
    }
}

fn raw_fallback<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    trimmed: &str,
) -> Result<(ResolvedDefault<'db>, Option<Type<'db>>), Refusal> {
    let package = crate::navigation::file_package(db, primary.file);
    Ok((
        ResolvedDefault::RawJava {
            text: SmolStr::new(trimmed),
            package,
        },
        None,
    ))
}

fn resolve_new_expr<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    node: &SyntaxNode,
) -> Result<(ResolvedDefault<'db>, Option<Type<'db>>), Refusal> {
    let Some(class_ty_node) = node.children().find(|c| c.kind() == CLASS_TYPE) else {
        return raw_fallback(db, primary, node.text().to_string().trim());
    };
    let Some(arg_list) = node.children().find(|c| c.kind() == ARG_LIST) else {
        return raw_fallback(db, primary, node.text().to_string().trim());
    };
    // Anonymous classes (`new Foo() { ... }`) are Java-specific.
    if node.children().any(|c| c.kind() == CLASS_BODY) {
        return raw_fallback(db, primary, node.text().to_string().trim());
    }
    let tr = vlie_def::java_type_ref(&class_ty_node);
    let fim = vlie_resolve::file_import_map(db, primary.file);
    let ty = vlie_infer::resolve_type_ref_with_owner(db, &fim, &tr, Some(primary.owner));
    if matches!(ty.kind(db), TypeKind::Error) || ty.has_error(db) {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "default expression type `{}` does not resolve",
            class_ty_node.text().to_string().trim()
        )));
    }
    let mut args = Vec::new();
    for child in arg_list.children() {
        let (arg, _) = resolve_expr(db, primary, &child)?;
        args.push(arg);
    }
    Ok((ResolvedDefault::New { ty, args }, Some(ty)))
}

fn resolve_static_field<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    node: &SyntaxNode,
) -> Result<(ResolvedDefault<'db>, Option<Type<'db>>), Refusal> {
    let (Some(recv), Some(name_ref)) = (node.first_child(), node.last_child()) else {
        return raw_fallback(db, primary, node.text().to_string().trim());
    };
    let field_name = name_ref.text().to_string();
    let field_name = field_name.trim();
    let Some((owner_tid, owner_ty)) = resolve_qualifier_as_type(db, primary, &recv) else {
        return raw_fallback(db, primary, node.text().to_string().trim());
    };
    let decl = type_decl(db, primary.view, owner_tid);
    let member = decl
        .members_by_name(db, &vlie_def::Name::new(field_name))
        .iter()
        .find(|m| {
            matches!(
                m.kind,
                MemberDeclKind::Field { .. } | MemberDeclKind::EnumConstant { .. }
            )
        })
        .ok_or_else(|| {
            Refusal::InvalidOption(format_smolstr!(
                "default expression member `{field_name}` does not exist on `{}`",
                recv.text().to_string().trim()
            ))
        })?;
    let field_ty = match member.kind {
        MemberDeclKind::EnumConstant { .. } => Some(owner_ty),
        MemberDeclKind::Field { .. } => {
            let fim = vlie_resolve::file_import_map(db, primary.file);
            vlie_infer::member_field_type(db, &fim, owner_ty, owner_tid, member.member_index)
        }
        _ => None,
    };
    Ok((
        ResolvedDefault::StaticField {
            owner: owner_ty,
            field: SmolStr::new(field_name),
        },
        field_ty,
    ))
}

fn resolve_static_call<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    node: &SyntaxNode,
) -> Result<(ResolvedDefault<'db>, Option<Type<'db>>), Refusal> {
    let (Some(callee), Some(arg_list)) = (
        node.first_child(),
        node.children().find(|c| c.kind() == ARG_LIST),
    ) else {
        return raw_fallback(db, primary, node.text().to_string().trim());
    };
    if callee.kind() != FIELD_ACCESS_EXPR {
        return raw_fallback(db, primary, node.text().to_string().trim());
    }
    let (Some(recv), Some(name_ref)) = (callee.first_child(), callee.last_child()) else {
        return raw_fallback(db, primary, node.text().to_string().trim());
    };
    let method_name = name_ref.text().to_string();
    let method_name = method_name.trim();
    let Some((owner_tid, owner_ty)) = resolve_qualifier_as_type(db, primary, &recv) else {
        return raw_fallback(db, primary, node.text().to_string().trim());
    };
    let decl = type_decl(db, primary.view, owner_tid);
    let mut args = Vec::new();
    for child in arg_list.children() {
        let (arg, _) = resolve_expr(db, primary, &child)?;
        args.push(arg);
    }
    let matching: Vec<_> = decl
        .members_by_name(db, &vlie_def::Name::new(method_name))
        .iter()
        .filter(|m| {
            matches!(m.kind, MemberDeclKind::Method { .. })
                && m.modifiers.contains(vlie_def::Modifiers::STATIC)
                && crate::refactor::change_signature::conflicts::takes(
                    db,
                    primary.view,
                    vlie_hir::MemberId::new(owner_tid, m.member_index),
                    args.len(),
                    false,
                )
        })
        .collect();
    if matching.is_empty() {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "static method `{method_name}` matching {} argument(s) not found on `{}`",
            args.len(),
            recv.text().to_string().trim()
        )));
    }
    // Resolve return type if unambiguous single overload.
    let ret_ty = if matching.len() == 1 {
        resolve_static_method_return(db, primary, owner_tid, matching[0].member_index)
    } else {
        None
    };
    Ok((
        ResolvedDefault::StaticCall {
            owner: owner_ty,
            method: SmolStr::new(method_name),
            args,
        },
        ret_ty,
    ))
}

fn resolve_static_method_return<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Type<'db>> {
    let fim = vlie_resolve::file_import_map(db, primary.file);
    let decl = type_decl(db, primary.view, owner);
    let ret_ref = decl.member_type_ref(db, member_index).or_else(|| {
        let vlie_salsa::DeclOrigin::Source(fid) = owner.origin(db) else {
            return None;
        };
        let sf = db.lookup_file(fid)?;
        let tree = vlie_def::queries::item_tree(db, sf);
        let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(db))?;
        match class.members.get(member_index as usize)? {
            vlie_def::MemberItem::Method(m) => m.return_type.clone(),
            _ => None,
        }
    })?;
    let ty = vlie_infer::resolve_type_ref_with_owner(db, &fim, &ret_ref, Some(owner));
    (!matches!(ty.kind(db), TypeKind::Error) && !ty.has_error(db)).then_some(ty)
}

fn resolve_qualifier_as_type<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    node: &SyntaxNode,
) -> Option<(TypeId<'db>, Type<'db>)> {
    let text = node.text().to_string();
    let trimmed = text.trim();
    let segments: Vec<&str> = trimmed.split('.').map(str::trim).collect();
    if segments.is_empty() || segments.iter().any(|s| s.is_empty()) {
        return None;
    }
    let last = *segments.last()?;
    let qual: Vec<vlie_def::Name> = segments[..segments.len() - 1]
        .iter()
        .map(|s| vlie_def::Name::new(*s))
        .collect();
    let tr = TypeRef::named(qual, vlie_def::Name::new(last));
    let fim = vlie_resolve::file_import_map(db, primary.file);
    let ty = vlie_infer::resolve_type_ref_with_owner(db, &fim, &tr, Some(primary.owner));
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some((*base, ty)),
        _ => None,
    }
}

fn infer_literal_type<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    text: &str,
) -> Result<Option<Type<'db>>, Refusal> {
    if text == "null" {
        return Ok(Some(Type::new(db, TypeKind::Never, Nullability::Nullable)));
    }
    if text == "true" || text == "false" {
        return Ok(Some(Type::new(
            db,
            TypeKind::Primitive(SemPrimitive::Boolean),
            Nullability::NotNull,
        )));
    }
    if text.starts_with('"') {
        let tid = vlie_def::resolve_type_id_in_view(db, primary.view, "java.lang", "String");
        return Ok(tid.map(|base| {
            Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        }));
    }
    if text.starts_with('\'') {
        return Ok(Some(Type::new(
            db,
            TypeKind::Primitive(SemPrimitive::Char),
            Nullability::NotNull,
        )));
    }
    let prim = if text.ends_with(['L', 'l']) {
        SemPrimitive::Long
    } else if text.ends_with(['f', 'F']) {
        SemPrimitive::Float
    } else if text.contains('.') || text.contains(['e', 'E']) || text.ends_with(['d', 'D']) {
        SemPrimitive::Double
    } else {
        SemPrimitive::Int
    };
    Ok(Some(Type::new(
        db,
        TypeKind::Primitive(prim),
        Nullability::NotNull,
    )))
}

fn check_assignable<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    actual: Type<'db>,
    expected: Type<'db>,
    raw: &str,
) -> Result<(), Refusal> {
    // Reject `null` for primitive parameters.
    if matches!(actual.kind(db), TypeKind::Never)
        && actual.nullability(db) == Nullability::Nullable
        && matches!(expected.kind(db), TypeKind::Primitive(_))
    {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "default value `{raw}` is not assignable to a primitive parameter"
        )));
    }
    // Allow `int` constant narrowing to `byte`/`short`/`char` when it's a literal.
    if matches!(actual.kind(db), TypeKind::Primitive(SemPrimitive::Int))
        && matches!(
            expected.kind(db),
            TypeKind::Primitive(SemPrimitive::Byte | SemPrimitive::Short | SemPrimitive::Char)
        )
    {
        return Ok(());
    }
    let mut checker = SubtypeChecker::new(db, view);
    if !checker.is_assignable(actual, expected) {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "default value `{raw}` is not assignable to the parameter type"
        )));
    }
    Ok(())
}

/// Checks whether a Java type `ty` is a checked exception relative to
/// `java.lang.Throwable` / `RuntimeException` / `Error`. Returns `true` when
/// `ty` is checked (or when the JDK hierarchy is unavailable and `ty` is not
/// named `RuntimeException`/`Error`, so added workspace `Throwable` subclasses
/// are safely treated as checked!).
pub(crate) fn is_checked_exception<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    let mut checker = SubtypeChecker::new(db, view);
    let mk = |t: TypeId<'db>| {
        Type::new(
            db,
            TypeKind::Applied {
                base: t,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let unchecked = vlie_def::resolve_type_id_in_view(db, view, "java.lang", "RuntimeException")
        .is_some_and(|rt| checker.is_subtype(mk(*base), mk(rt)))
        || vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Error")
            .is_some_and(|er| checker.is_subtype(mk(*base), mk(er)));
    if unchecked {
        return false;
    }
    // Without JDK stubs, check simple name of supertypes for RuntimeException/Error.
    let sups = crate::implementation::all_supertypes(db, view, *base);
    let named_unchecked = std::iter::once(*base).chain(sups).any(|t| {
        let fqn = t.fqn(db);
        fqn.class_path
            .last()
            .is_some_and(|n| n == "RuntimeException" || n == "Error")
    });
    !named_unchecked
}
