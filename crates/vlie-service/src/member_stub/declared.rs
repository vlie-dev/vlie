// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An inherited member's declaration as the overriding file's class view
//! reads it, from a source item or a class file.

use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::{MemberDeclKind, MemberItem, Modifiers, PrimitiveType, TypeRef, Visibility};
use vlie_hir::MemberId;
use vlie_salsa::{Db, DeclOrigin};
use vlie_types::Nullability;

use crate::access::Access;
use crate::navigation::type_decl;

/// One parameter of the member.
pub(crate) struct Param {
    pub(crate) name: SmolStr,
    /// The element type of a variable-arity parameter.
    pub(crate) ty: TypeRef,
    pub(crate) vararg: bool,
}

/// An inherited method or property.
pub(crate) struct Declared {
    pub(crate) name: SmolStr,
    pub(crate) visibility: Visibility,
    pub(crate) modifiers: Modifiers,
    pub(crate) type_params: Vec<(SmolStr, Box<[TypeRef]>)>,
    /// A Kotlin member extension's receiver.
    pub(crate) receiver: Option<TypeRef>,
    pub(crate) params: Vec<Param>,
    /// The result or property type, `None` for `Unit`.
    pub(crate) returns: Option<TypeRef>,
    pub(crate) throws: Vec<TypeRef>,
    /// Whether a property is a `var`; `None` for a method.
    pub(crate) property: Option<bool>,
    /// The language that declares the member.
    pub(crate) language: Language,
}

impl Declared {
    /// Read `member`. `None` for a member that is no method or property, or
    /// whose declaration or inferred type can't be read.
    pub(crate) fn read<'db>(access: &Access<'db>, member: MemberId<'db>) -> Option<Declared> {
        let db = access.db;
        match member.owner.origin(db) {
            DeclOrigin::Source(file) => {
                let source = db.lookup_file(file)?;
                let tree = vlie_def::declarations_in(db, access.view, source);
                let class = vlie_def::class_item_for_fqn(tree, &member.owner.fqn(db))?;
                let item = class.members.get(member.index as usize)?;
                let language = source.language(db);
                let mut declared = Self::of_item(item, language)?;
                if language != Language::Java && needs_inference(item) {
                    declared.returns = Some(inferred(access, member)?);
                }
                if class.kind.members_are_implicitly_public()
                    && declared.visibility == Visibility::PackagePrivate
                {
                    declared.visibility = Visibility::Public;
                }
                Some(declared)
            }
            DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
                let language = db.lookup_file(file)?.language(db);
                let items = vlie_hir::local_or_anon_members(db, member.owner)?;
                Self::of_item(items.get(member.index as usize)?, language)
            }
            _ => Self::of_binary(access, member),
        }
    }

    fn of_item(item: &MemberItem, language: Language) -> Option<Declared> {
        let kotlin = language != Language::Java;
        match item {
            MemberItem::Method(f) => Some(Declared {
                name: f.name.as_str().into(),
                visibility: f.visibility,
                modifiers: f.modifiers,
                type_params: f
                    .type_params
                    .iter()
                    .map(|p| (p.name.as_str().into(), p.bounds.clone()))
                    .collect(),
                receiver: f.receiver_type.clone(),
                params: f
                    .params
                    .iter()
                    .map(|p| {
                        let vararg = p.modifiers.contains(Modifiers::VARARG);
                        Param {
                            name: p.name.as_str().into(),
                            ty: match p.type_ref.unannotated() {
                                TypeRef::Array { element, .. } if vararg && !kotlin => {
                                    (**element).clone()
                                }
                                _ => p.type_ref.clone(),
                            },
                            vararg,
                        }
                    })
                    .collect(),
                returns: f
                    .return_type
                    .clone()
                    .filter(|t| !matches!(t, TypeRef::Primitive(PrimitiveType::Void))),
                throws: f.throws.to_vec(),
                property: None,
                language,
            }),
            MemberItem::Property(p) => Some(Declared {
                name: p.name.as_str().into(),
                visibility: p.visibility,
                modifiers: p.modifiers,
                type_params: Vec::new(),
                receiver: None,
                params: Vec::new(),
                returns: p.type_ref.clone(),
                throws: Vec::new(),
                property: Some(p.is_var),
                language,
            }),
            _ => None,
        }
    }

    fn of_binary<'db>(access: &Access<'db>, member: MemberId<'db>) -> Option<Declared> {
        let db = access.db;
        let decl = type_decl(db, access.view, member.owner);
        let found = decl.member(db, member.index)?;
        let property = match found.kind {
            MemberDeclKind::Method { .. } => None,
            MemberDeclKind::Property { is_var, .. } => Some(is_var),
            _ => return None,
        };
        let types = crate::signature::call_parameters(db, access.view, member, true).1;
        let count = types.len();
        let varargs = found.modifiers.contains(Modifiers::VARARG);
        let mut params: Vec<Param> = Vec::with_capacity(count);
        for (i, (name, ty)) in types.into_iter().enumerate() {
            let vararg = varargs && i + 1 == count;
            let ty = match ty.unannotated() {
                TypeRef::Array { element, .. } if vararg => (**element).clone(),
                _ => ty,
            };
            let name = match name {
                Some(name) => name.into(),
                None => parameter_name(&ty, &params),
            };
            params.push(Param { name, ty, vararg });
        }
        Some(Declared {
            name: found.name.as_str().into(),
            visibility: found.visibility,
            modifiers: found.modifiers,
            type_params: decl
                .member_generic_signature(db, member.index)
                .map(|(params, _)| {
                    params
                        .iter()
                        .map(|p| (p.name.as_str().into(), p.bounds.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            receiver: decl.kotlin_receiver_type(member.index),
            params: if property.is_some() {
                Vec::new()
            } else {
                params
            },
            returns: decl
                .member_type_ref(db, member.index)
                .filter(|t| !matches!(t, TypeRef::Primitive(PrimitiveType::Void))),
            throws: decl
                .member_throws(db, member.index)
                .map(<[TypeRef]>::into_vec)
                .unwrap_or_default(),
            property,
            language: Language::Java,
        })
    }
}

/// A name for a library parameter that records none, from its type.
fn parameter_name(ty: &TypeRef, before: &[Param]) -> SmolStr {
    let base = match ty.unannotated() {
        TypeRef::Named { name, .. } | TypeRef::TypeVariable { name, .. } => {
            let mut chars = name.as_str().chars();
            chars
                .next()
                .map(|first| first.to_lowercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        }
        _ => String::new(),
    };
    let base = if base.is_empty() || crate::rename::kotlin_quoted(&base).is_some() {
        "value".to_owned()
    } else {
        base
    };
    let mut name = base.clone();
    let mut next = 2;
    while before.iter().any(|p| p.name.as_str() == name) {
        name = format!("{base}{next}");
        next += 1;
    }
    name.into()
}

/// Whether a Kotlin member's type is written nowhere and comes from its
/// value.
fn needs_inference(item: &MemberItem) -> bool {
    match item {
        MemberItem::Method(f) => f.return_type.is_none() && f.has_expression_body,
        MemberItem::Property(p) => p.type_ref.is_none(),
        _ => false,
    }
}

/// The type inference gives a source member that writes none.
fn inferred<'db>(access: &Access<'db>, member: MemberId<'db>) -> Option<TypeRef> {
    let db: &dyn Db = access.db;
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let source = db.lookup_file(file)?;
    let tree = vlie_def::declarations_in(db, access.view, source);
    let loc = vlie_def::locate_class_path(tree, &member.owner.fqn(db).class_path)?;
    let ty = vlie_infer::inferred_member_return_type(db, access.view, source, &loc, member.index)?;
    if ty.has_error(db) || ty.has_infer_var(db) {
        return None;
    }
    let kotlin = access.file.language(db) != Language::Java;
    let text = vlie_infer::TypePrinter::new(db)
        .with_kotlin_style(kotlin)
        .with_max_depth(16)
        .display_type(ty)
        .replace('!', "");
    // The printed type is written as it reads, so it stands as one name.
    Some(TypeRef::Named {
        qualifier: Box::default(),
        name: vlie_def::Name::new(&text),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    })
}
