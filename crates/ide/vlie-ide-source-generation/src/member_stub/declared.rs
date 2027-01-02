// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An inherited member's declaration as the overriding file's class view
//! reads it, from a source item or a class file.

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{
    KotlinMemberInfo, KotlinModifiers, KotlinType, KotlinValueParameter,
};
use vlie_core::Language;
use vlie_declaration_index::TypeDecl;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::MemberId;
use vlie_item_tree::{MemberItem, Modifiers, ParamItem, PrimitiveType, TypeRef, Visibility};
use vlie_salsa::{Db, DeclOrigin, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeKind};

use super::semantic::Semantic;

use vlie_ide_symbol_queries::access::Access;
use vlie_ide_symbol_queries::navigation::type_decl;

/// One parameter of the member.
pub struct Param {
    pub name: SmolStr,
    /// The element type of a variable-arity parameter.
    pub ty: TypeRef,
    pub vararg: bool,
}

/// An inherited method or property.
pub struct Declared {
    pub name: SmolStr,
    pub visibility: Visibility,
    pub modifiers: Modifiers,
    pub type_params: Vec<(SmolStr, Box<[TypeRef]>)>,
    /// The context parameters of a Kotlin member.
    pub context: Vec<(SmolStr, TypeRef)>,
    /// A Kotlin member extension's receiver.
    pub receiver: Option<TypeRef>,
    pub params: Vec<Param>,
    /// The result or property type, `None` for `Unit`.
    pub returns: Option<TypeRef>,
    pub throws: Vec<TypeRef>,
    /// Whether a property is a `var`; `None` for a method.
    pub property: Option<bool>,
    /// The language that declares the member.
    pub language: Language,
}

impl Declared {
    /// Read `member`. `None` for a member that is no method or property, or
    /// whose declaration or inferred type can't be read.
    pub fn read<'db>(access: &Access<'db>, member: MemberId<'db>) -> Option<Declared> {
        let db = access.db;
        match member.owner.origin(db) {
            DeclOrigin::Source(file) => {
                let source = db.lookup_file(file)?;
                let tree = vlie_declaration_index::declarations_in(db, access.view, source);
                let class =
                    vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db))?;
                let item = class.members.get(member.index as usize)?;
                let language = source.language(db);
                let mut declared = Self::of_item(item, language)?;
                if language != Language::Java && needs_inference(item) {
                    declared.returns = inferred(access, member)?;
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
                let items = vlie_hir_queries::local_or_anon_members(db, member.owner)?;
                Self::of_item(items.get(member.index as usize)?, language)
            }
            _ => Self::of_binary(access, member),
        }
    }

    fn of_item(item: &MemberItem, language: Language) -> Option<Declared> {
        match item {
            MemberItem::Method(f) => Some(Declared {
                name: f.name.as_str().into(),
                visibility: f.visibility,
                modifiers: f.modifiers,
                type_params: type_params(&f.type_params),
                context: context_params(&f.context_params),
                receiver: f.receiver_type.clone(),
                params: item_params(&f.params),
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
                type_params: type_params(&p.type_params),
                context: context_params(&p.context_params),
                receiver: p.receiver_type.clone(),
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
        if access.file.language(db) != Language::Java
            && let Some(declared) = Self::of_metadata(&decl, member.index, found.visibility)
        {
            return Some(declared);
        }
        let types =
            vlie_ide_declaration_rendering::render::call_parameters(db, access.view, member, false)
                .1;
        // A method kotlinc compiled takes the context parameters and the
        // receiver first. Only the metadata always names the parameters.
        let leading = decl.kotlin_context_parameter_types(member.index).len()
            + usize::from(decl.kotlin_receiver_type(member.index).is_some());
        let names = decl
            .kotlin_value_parameter_names(member.index)
            .unwrap_or_default();
        let count = types.len();
        let varargs = found.modifiers.contains(Modifiers::VARARG);
        let mut params: Vec<Param> = Vec::with_capacity(count);
        for (i, (name, ty)) in types.into_iter().enumerate() {
            let vararg = varargs && i + 1 == count;
            let ty = match ty.unannotated() {
                TypeRef::Array { element, .. } if vararg => (**element).clone(),
                _ => ty,
            };
            let name = name
                .or_else(|| names.get(i.checked_sub(leading)?).cloned())
                .map_or_else(|| parameter_name(&ty, &params), SmolStr::from);
            params.push(Param { name, ty, vararg });
        }
        Some(Declared {
            name: found.name.as_str().into(),
            visibility: found.visibility,
            modifiers: found.modifiers,
            type_params: decl
                .member_generic_signature(db, member.index)
                .map(|params| {
                    params
                        .iter()
                        .map(|p| (p.name.as_str().into(), p.bounds.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            context: Vec::new(),
            receiver: None,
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

    /// The function or property Kotlin metadata declares the class-file
    /// member at `index` to be. `None` without metadata, or for a JVM method
    /// that is no declaration of its own.
    fn of_metadata(decl: &TypeDecl, index: u32, visibility: Visibility) -> Option<Declared> {
        let declared = |ty: &KotlinType| vlie_declaration_types::kotlin_metadata_type_ref(ty);
        let named = |p: &KotlinValueParameter| (p.name.clone(), declared(&p.ty));
        let type_params = decl
            .kotlin_type_parameters(index)
            .unwrap_or_default()
            .into_iter()
            .map(|p| (p.name.as_str().into(), p.bounds))
            .collect();
        Some(match decl.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => Declared {
                name: f.name.clone(),
                visibility,
                modifiers: if f.modifiers.contains(KotlinModifiers::SUSPEND) {
                    Modifiers::SUSPEND
                } else {
                    Modifiers::EMPTY
                },
                type_params,
                context: f.context_parameters.iter().map(named).collect(),
                receiver: f.receiver.as_ref().map(declared),
                params: f
                    .value_parameters
                    .iter()
                    .map(|p| Param {
                        name: p.name.clone(),
                        ty: declared(p.vararg_element_type.as_ref().unwrap_or(&p.ty)),
                        vararg: p.vararg_element_type.is_some(),
                    })
                    .collect(),
                returns: Some(declared(&f.return_type)),
                throws: Vec::new(),
                property: None,
                language: Language::Kotlin,
            },
            KotlinMemberInfo::Property(p) => Declared {
                name: p.name.clone(),
                visibility,
                modifiers: Modifiers::EMPTY,
                type_params,
                context: p.context_parameters.iter().map(named).collect(),
                receiver: p.receiver.as_ref().map(declared),
                params: Vec::new(),
                returns: Some(declared(&p.return_type)),
                throws: Vec::new(),
                property: Some(p.is_var()),
                language: Language::Kotlin,
            },
            _ => return None,
        })
    }

    /// Every type the signature writes.
    pub(super) fn types(&self) -> impl Iterator<Item = &TypeRef> {
        (self.type_params.iter().flat_map(|(_, bounds)| bounds))
            .chain(self.context.iter().map(|(_, ty)| ty))
            .chain(&self.receiver)
            .chain(self.params.iter().map(|p| &p.ty))
            .chain(&self.returns)
            .chain(&self.throws)
    }

    /// Whether this is a Java class's `equals(Object)`, whose parameter
    /// Kotlin reads as `Any.equals` declares it: `Any?`.
    pub(super) fn is_java_equals(&self) -> bool {
        self.language == Language::Java
            && self.name == "equals"
            && matches!(self.params.as_slice(), [only] if !only.vararg)
    }
}

fn type_params(params: &[vlie_item_tree::TypeParam]) -> Vec<(SmolStr, Box<[TypeRef]>)> {
    params
        .iter()
        .map(|p| (p.name.as_str().into(), p.bounds.clone()))
        .collect()
}

fn context_params(params: &[ParamItem]) -> Vec<(SmolStr, TypeRef)> {
    params
        .iter()
        .map(|p| (p.name.as_str().into(), p.type_ref.clone()))
        .collect()
}

/// The parameters of a source item. A Kotlin item writes a `vararg`
/// parameter's element type; a Java one, and the Java reading of a Kotlin
/// one, its array. Java can repeat only the last parameter, so any other
/// `vararg` is an array to it.
fn item_params(params: &[ParamItem]) -> Vec<Param> {
    let last = params.len().saturating_sub(1);
    params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let repeated = p.modifiers.contains(Modifiers::VARARG);
            let (ty, vararg) = match p.type_ref.unannotated() {
                TypeRef::Array { element, .. } if repeated && i == last => {
                    ((**element).clone(), true)
                }
                TypeRef::Array { .. } => (p.type_ref.clone(), false),
                _ => (p.type_ref.clone(), repeated),
            };
            Param {
                name: p.name.as_str().into(),
                ty,
                vararg,
            }
        })
        .collect()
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
    let base =
        if base.is_empty() || vlie_ide_symbol_queries::identifier::kotlin_quoted(&base).is_some() {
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

/// The type inference gives a source member that writes none, which is itself
/// none for the `void` that a Java file reads `Unit` as.
fn inferred<'db>(access: &Access<'db>, member: MemberId<'db>) -> Option<Option<TypeRef>> {
    let db: &dyn Db = access.db;
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let source = db.lookup_file(file)?;
    let tree = vlie_declaration_index::declarations_in(db, access.view, source);
    let loc = vlie_declaration_index::locate_class_path(tree, &member.owner.fqn(db).class_path)?;
    let ty = vlie_inference_bodies::inferred_member_return_type(
        db,
        access.view,
        source,
        &loc,
        member.index,
    )?;
    if ty.has_error(db) || ty.has_infer_var(db) {
        return None;
    }
    let kotlin = access.file.language(db) != Language::Java;
    if !kotlin && is_unit(db, ty) {
        return Some(None);
    }
    let view = access.view;
    Semantic { db, view, kotlin }.type_ref(ty).map(Some)
}

fn is_unit(db: &dyn Db, ty: Type<'_>) -> bool {
    ty.nullability(db) != Nullability::Nullable
        && match ty.kind(db) {
            TypeKind::Unit => true,
            TypeKind::Applied { base, .. } => base.is(db, WellKnownType::KotlinUnit),
            _ => false,
        }
}
