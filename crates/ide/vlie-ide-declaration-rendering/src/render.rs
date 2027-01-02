// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration and type rendering shared by editor services.

use std::sync::Arc;

use vlie_binary_declarations::KotlinValueParam;
use vlie_binary_declarations::kotlin_model::{
    KotlinMemberInfo, KotlinModifiers, KotlinValueParameter,
};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{MemberItem, Modifiers, TypeRef};
use vlie_salsa::{Db, DeclOrigin};
use vlie_type_model::Nullability;

use crate::navigation::type_decl;
use vlie_ide_symbol_queries::type_text::Signature;

use vlie_ide_symbol_queries::type_text::formatted_type;
pub use vlie_ide_symbol_queries::type_text::{
    TypeArgument, TypeArguments, document_type, instantiated_text, kotlin_identifier,
    source_type_text, type_ref_text,
};

/// A library declaration's signature from its class file: its name and
/// parameter types, from the copy `view` reads.
pub fn library_signature<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    kotlin: bool,
) -> Option<String> {
    if matches!(symbol, DefKind::TypeAlias(_)) {
        let target = crate::library::library_location_in(db, view, symbol)?;
        return Some(
            target
                .document
                .text
                .get(std::ops::Range::from(target.full_range))?
                .to_owned(),
        );
    }
    let member = match symbol {
        DefKind::Type(tid) => {
            let declaration = type_decl(db, view, *tid);
            let keyword = match declaration.kind(db) {
                vlie_declaration_types::DeclKind::Interface
                | vlie_declaration_types::DeclKind::FunInterface => "interface",
                vlie_declaration_types::DeclKind::Enum => {
                    if kotlin {
                        "enum class"
                    } else {
                        "enum"
                    }
                }
                vlie_declaration_types::DeclKind::Object
                | vlie_declaration_types::DeclKind::CompanionObject
                    if kotlin =>
                {
                    "object"
                }
                vlie_declaration_types::DeclKind::AnnotationDecl => {
                    if kotlin {
                        "annotation class"
                    } else {
                        "@interface"
                    }
                }
                vlie_declaration_types::DeclKind::Record => "record",
                vlie_declaration_types::DeclKind::ValueClass
                    if kotlin && declaration.kotlin_class_info().is_none() =>
                {
                    "value class"
                }
                _ => "class",
            };
            let modifiers = declaration.modifiers(db);
            let prefix = if kotlin {
                declaration.kotlin_class_info().map_or_else(
                    || {
                        if modifiers.contains(Modifiers::SEALED) {
                            "sealed "
                        } else {
                            ""
                        }
                    },
                    kotlin_class_modifier,
                )
            } else {
                ""
            };
            let params = declaration.type_params(db);
            let names = params
                .iter()
                .map(|p| p.name.to_string())
                .collect::<Vec<_>>();
            let generics = if names.is_empty() {
                String::new()
            } else {
                format!("<{}>", names.join(", "))
            };
            return Some(format!(
                "{prefix}{keyword} {}{generics}",
                tid.fqn(db).class_path.last()?
            ));
        }
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => *m,
        _ => return None,
    };
    // A symbol obtained for navigation counts declared members. A caller
    // without an expression (for example completion resolve) uses the
    // first projected member carrying that declaration's identity.
    if !kotlin
        && view.source_view() == vlie_declaration_index::SourceView::Declared
        && let DeclOrigin::Source(file) = member.owner.origin(db)
        && db
            .lookup_file(file)
            .is_some_and(|file| file.language(db) != vlie_core::Language::Java)
    {
        let jvm = view.jvm();
        let projected = type_decl(db, jvm, member.owner);
        let members = projected.members(db);
        let found = members.iter().find(|candidate| {
            vlie_declaration_index::declared_member(db, jvm, member.owner, candidate.member_index)
                == vlie_declaration_index::DeclaredMember::Member {
                    owner: member.owner,
                    index: member.index,
                }
        })?;
        let symbol = crate::symbol::member_symbol(member.owner, found);
        return library_signature(db, jvm, &symbol, false);
    }
    let decl = type_decl(db, view, member.owner);
    let found = decl.member(db, member.index)?;
    if kotlin
        && let Some(info) = decl.kotlin_member(member.index)
        && let Some(signature) = kotlin_metadata_signature(
            info,
            member.owner.fqn(db).class_path.last()?.as_str(),
            &TypeArguments::default(),
            None,
        )
    {
        return Some(signature.label);
    }
    let ty = decl
        .member_type_ref(db, member.index)
        .or_else(|| source_return_type(db, view, member));
    match found.kind {
        MemberDeclKind::Method { .. } | MemberDeclKind::Constructor { .. } => {
            let params = parameters(db, view, member);
            let arguments = TypeArguments::default();
            Some(member_signature(db, view, member, kotlin, &params, &arguments)?.label)
        }
        _ => Some(match (kotlin, ty) {
            (true, Some(ty)) => {
                let mutable = matches!(found.kind, MemberDeclKind::Property { is_var: true, .. })
                    || matches!(found.kind, MemberDeclKind::Field { .. })
                        && !found.modifiers.contains(Modifiers::FINAL);
                let keyword = if mutable { "var" } else { "val" };
                format!(
                    "{keyword} {}: {}",
                    kotlin_identifier(found.name.as_str()),
                    type_ref_text(&qualify_java_type(db, member, ty), true)
                )
            }
            (false, Some(ty)) => format!("{} {}", type_ref_text(&ty, false), found.name),
            (_, None) => found.name.to_string(),
        }),
    }
}

/// The Kotlin class-level modifier encoded in metadata.
pub fn kotlin_class_modifier(info: &vlie_binary_declarations::KotlinClassInfo) -> &'static str {
    if info.is_data {
        "data "
    } else if info.is_value {
        "value "
    } else if info.modality == vlie_binary_declarations::kotlin_model::KotlinModality::Sealed {
        "sealed "
    } else {
        ""
    }
}

/// Renders the callable label and records the exact parameter byte ranges.
pub fn callable(
    prefix: &str,
    params: impl IntoIterator<Item = String>,
    suffix: &str,
    variadic: bool,
) -> Signature {
    let mut label = format!("{prefix}(");
    let mut parameters = Vec::new();
    for param in params {
        if !parameters.is_empty() {
            label.push_str(", ");
        }
        let start = label.len() as u32;
        label.push_str(&param);
        parameters.push((start, label.len() as u32));
    }
    label.push(')');
    label.push_str(suffix);
    Signature {
        label,
        parameters,
        variadic,
        active_parameter: None,
        documentation: None,
    }
}

/// The source-level Kotlin declaration encoded in a class file.
pub fn kotlin_metadata_signature(
    info: &KotlinMemberInfo,
    constructor_name: &str,
    arguments: &TypeArguments,
    document_package: Option<&str>,
) -> Option<Signature> {
    let ty = |t: &vlie_binary_declarations::kotlin_model::KotlinType| {
        formatted_type(
            &vlie_declaration_types::kotlin_metadata_type_ref(t),
            true,
            arguments,
            document_package,
            document_package.is_none(),
        )
    };
    let receiver = |r: Option<&vlie_binary_declarations::kotlin_model::KotlinType>| {
        r.map(|r| receiver_text(&vlie_declaration_types::kotlin_metadata_type_ref(r), &ty(r)))
            .unwrap_or_default()
    };
    let params = |p: &KotlinValueParameter| {
        let mut text = declaration_text(
            Some(p.name.as_str()),
            ty(p.vararg_element_type.as_ref().unwrap_or(&p.ty)),
            true,
        );
        if p.vararg_element_type.is_some() {
            text.insert_str(0, "vararg ");
        }
        if p.declares_default {
            text.push_str(" = TODO()");
        }
        text
    };
    let context = |parameters: &[KotlinValueParameter]| {
        if parameters.is_empty() {
            String::new()
        } else {
            format!(
                "context({}) ",
                parameters.iter().map(params).collect::<Vec<_>>().join(", ")
            )
        }
    };
    match info {
        KotlinMemberInfo::Function(f) => {
            let mut prefix = context(&f.context_parameters);
            for (flag, word) in [
                (KotlinModifiers::SUSPEND, "suspend "),
                (KotlinModifiers::INFIX, "infix "),
                (KotlinModifiers::OPERATOR, "operator "),
                (KotlinModifiers::INLINE, "inline "),
                (KotlinModifiers::TAILREC, "tailrec "),
            ] {
                if f.modifiers.contains(flag) {
                    prefix.push_str(word);
                }
            }
            prefix.push_str("fun ");
            prefix.push_str(&metadata_type_parameters(
                &f.type_parameters,
                arguments,
                document_package,
            ));
            prefix.push_str(&receiver(f.receiver.as_ref()));
            prefix.push_str(&kotlin_identifier(&f.name));
            Some(callable(
                &prefix,
                f.value_parameters.iter().map(params),
                &format!(": {}", ty(&f.return_type)),
                f.value_parameters
                    .last()
                    .is_some_and(|p| p.vararg_element_type.is_some()),
            ))
        }
        KotlinMemberInfo::Constructor(c) => Some(callable(
            constructor_name,
            c.value_parameters.iter().map(params),
            "",
            c.value_parameters
                .last()
                .is_some_and(|p| p.vararg_element_type.is_some()),
        )),
        KotlinMemberInfo::Property(p) => {
            let keyword = if p.modifiers.contains(KotlinModifiers::CONST) {
                "const val"
            } else if p.is_var() {
                "var"
            } else {
                "val"
            };
            Some(Signature {
                label: format!(
                    "{}{keyword} {}{}{}: {}",
                    context(&p.context_parameters),
                    metadata_type_parameters(&p.type_parameters, arguments, document_package),
                    receiver(p.receiver.as_ref()),
                    kotlin_identifier(&p.name),
                    ty(&p.return_type)
                ),
                parameters: Vec::new(),
                variadic: false,
                active_parameter: None,
                documentation: None,
            })
        }
        _ => None,
    }
}

fn metadata_type_parameters(
    params: &[vlie_binary_declarations::kotlin_model::KotlinTypeParameter],
    arguments: &TypeArguments,
    document_package: Option<&str>,
) -> String {
    let names: Vec<_> = params
        .iter()
        .filter(|p| !arguments.contains_key(p.name.as_str()))
        .map(|p| {
            let mut name = kotlin_identifier(p.name.as_str());
            if p.reified {
                name.insert_str(0, "reified ");
            }
            if let Some(bound) = p.upper_bounds.first() {
                use std::fmt::Write as _;
                let _ = write!(
                    name,
                    ": {}",
                    formatted_type(
                        &vlie_declaration_types::kotlin_metadata_type_ref(bound),
                        true,
                        &TypeArguments::default(),
                        document_package,
                        document_package.is_none()
                    )
                );
            }
            name
        })
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!("<{}> ", names.join(", "))
    }
}

fn receiver_text(ty: &TypeRef, text: &str) -> String {
    if matches!(
        ty.unannotated(),
        TypeRef::Function {
            nullable: Nullability::NotNull,
            ..
        }
    ) {
        format!("({text}).")
    } else {
        format!("{text}.")
    }
}

/// Renders a resolved callable in the requesting language, one without Kotlin
/// metadata with the names and types `params`.
pub fn member_signature<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
    params: &[(Option<String>, TypeRef)],
    arguments: &TypeArguments,
) -> Option<Signature> {
    let decl = type_decl(db, view, member.owner);
    let found = decl.member(db, member.index)?;
    let fqn = member.owner.fqn(db);
    let owner = fqn.class_path.last()?.as_str();
    if kotlin
        && let Some(info) = decl.kotlin_member(member.index)
        && let Some(signature) = kotlin_metadata_signature(info, owner, arguments, None)
    {
        return Some(signature);
    }
    let constructor = matches!(found.kind, MemberDeclKind::Constructor { .. });
    let name = if constructor {
        owner
    } else {
        found.name.as_str()
    };
    let parameter_decls = match &found.kind {
        MemberDeclKind::Method { params, .. } | MemberDeclKind::Constructor { params, .. } => {
            params.as_ref()
        }
        _ => return None,
    };
    let vararg = vararg_parameter(db, view, member, kotlin);
    let rendered = params.iter().enumerate().map(|(i, (name, ty))| {
        let vararg = vararg == Some(i);
        let ty = if vararg { array_element(ty) } else { ty };
        let ty = if kotlin {
            &qualify_java_type(db, member, ty.clone())
        } else {
            ty
        };
        let mut text = parameter_text(name.as_deref(), ty, vararg, kotlin, arguments);
        if kotlin && parameter_decls.get(i).is_some_and(|p| p.has_default) {
            text.push_str(" = TODO()");
        }
        text
    });
    let mut prefix = if kotlin {
        kotlin_identifier(name)
    } else {
        name.to_owned()
    };
    let mut suffix = String::new();
    if !constructor {
        let ret = decl
            .member_type_ref(db, member.index)
            .or_else(|| source_return_type(db, view, member));
        let ret = ret
            .map(|ret| {
                if kotlin {
                    instantiated_text(&qualify_java_type(db, member, ret), true, arguments)
                } else {
                    instantiated_text(&ret, false, arguments)
                }
            })
            .or_else(|| inferred_return_text(db, view, member, kotlin))
            .unwrap_or_else(|| {
                if kotlin {
                    "Unit".to_owned()
                } else {
                    "void".to_owned()
                }
            });
        let generic = decl
            .member_generic_signature(db, member.index)
            .map(|params| {
                params
                    .iter()
                    .filter(|p| !arguments.contains_key(p.name.as_str()))
                    .map(|p| p.name.to_string())
                    .collect::<Vec<_>>()
            })
            .or_else(|| {
                with_source_member(db, view, member, |written| {
                    let SourceMember::Method(function) = written else {
                        return None;
                    };
                    Some(
                        function
                            .type_params
                            .iter()
                            .filter(|p| !arguments.contains_key(p.name.as_str()))
                            .map(|p| p.name.to_string())
                            .collect(),
                    )
                })
            })
            .unwrap_or_default();
        let generic = if generic.is_empty() {
            String::new()
        } else {
            format!("<{}> ", generic.join(", "))
        };
        if kotlin {
            prefix = format!("fun {generic}{prefix}");
            suffix = format!(": {ret}");
        } else {
            prefix = format!("{generic}{ret} {prefix}");
        }
    }
    let variadic = vararg.is_some_and(|index| index + 1 == params.len());
    Some(callable(&prefix, rendered, &suffix, variadic))
}

/// The index of the parameter of `member` that takes any number of arguments,
/// for a caller in Kotlin or in Java. Java has it last or not at all, so a
/// Kotlin `vararg` before another parameter is an array to a Java caller.
pub fn vararg_parameter<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
) -> Option<usize> {
    // `MemberDecl` counts the receiver of a top-level extension as a
    // parameter, which the declaration itself doesn't.
    if let Some(params) = source_parameters(db, view, member) {
        return params
            .iter()
            .position(|p| p.modifiers.contains(Modifiers::VARARG))
            .filter(|&index| kotlin || index + 1 == params.len());
    }
    let decl = type_decl(db, view, member.owner);
    let metadata = match decl.kotlin_member(member.index).filter(|_| kotlin) {
        Some(KotlinMemberInfo::Function(f)) => Some(&f.value_parameters),
        Some(KotlinMemberInfo::Constructor(c)) => Some(&c.value_parameters),
        _ => None,
    };
    if let Some(params) = metadata {
        return params.iter().position(|p| p.vararg_element_type.is_some());
    }
    let last = parameters(db, view, member).len().checked_sub(1)?;
    if !kotlin && matches!(member.owner.origin(db), DeclOrigin::Bytecode) {
        return decl.jvm_member_is_vararg(member.index).then_some(last);
    }
    let found = decl.member(db, member.index)?;
    let (MemberDeclKind::Method { params, .. } | MemberDeclKind::Constructor { params, .. }) =
        &found.kind
    else {
        return None;
    };
    params
        .iter()
        .position(|p| p.is_vararg)
        .or_else(|| found.modifiers.contains(Modifiers::VARARG).then_some(last))
        .filter(|&index| kotlin || index == last)
}

/// Whether each value parameter of `member`, a function or a constructor that
/// Kotlin declares, has a default.
pub fn parameters_with_default<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Vec<bool> {
    if let Some(params) = source_parameters(db, view, member) {
        return params
            .iter()
            .map(vlie_item_tree::ParamItem::has_default)
            .collect();
    }
    type_decl(db, view, member.owner)
        .member_kotlin_value_params(db, member.index)
        .unwrap_or_default()
        .iter()
        .map(|param| param.has_default)
        .collect()
}

/// The type of each argument of a parameter that takes any number of them,
/// from the array type its declaration has.
pub fn array_element(ty: &TypeRef) -> &TypeRef {
    match ty.unannotated() {
        TypeRef::Array { element, .. } => element,
        _ => ty,
    }
}

/// A parameter of type `ty`, or of any number of `ty` for a `vararg`, as the
/// language declares it.
pub fn parameter_text(
    name: Option<&str>,
    ty: &TypeRef,
    vararg: bool,
    kotlin: bool,
    arguments: &TypeArguments,
) -> String {
    let mut ty = instantiated_text(ty, kotlin, arguments);
    if vararg && !kotlin {
        ty.push_str("...");
    }
    let text = declaration_text(name, ty, kotlin);
    if vararg && kotlin {
        format!("vararg {text}")
    } else {
        text
    }
}

fn qualify_java_type(db: &dyn Db, member: MemberId<'_>, mut ty: TypeRef) -> TypeRef {
    if let TypeRef::Named {
        name, qualifier, ..
    } = &ty
        && qualifier.is_empty()
        && matches!(name.as_str(), "Object" | "Integer" | "Character")
        && let DeclOrigin::Source(file) = member.owner.origin(db)
        && let Some(file) = db.lookup_file(file)
        && file.language(db) == vlie_core::Language::Java
        && is_java_lang_type(db, file, member, name, &ty)
        && let TypeRef::Named { qualifier, .. } = &mut ty
    {
        *qualifier = [
            vlie_item_tree::Name::new("java"),
            vlie_item_tree::Name::new("lang"),
        ]
        .into();
    }
    ty
}

fn is_java_lang_type(
    db: &dyn Db,
    file: vlie_salsa::SourceFile,
    member: MemberId<'_>,
    name: &vlie_item_tree::Name,
    ty: &TypeRef,
) -> bool {
    let view = crate::navigation::view_of(db, file);
    if vlie_inference_bodies::method_type_param_names(db, view, member.owner, member.index)
        .is_some_and(|names| names.iter().any(|param| param == name.as_str()))
        || type_decl(db, view, member.owner)
            .type_params(db)
            .iter()
            .any(|p| p.name == *name)
    {
        return false;
    }
    if let Some(id) = vlie_name_resolution::resolve_type_ref_in_class(db, member.owner, ty) {
        return id.fqn(db).package == "java.lang";
    }
    // Without a JDK, the implicitly imported class may not resolve. An
    // explicit import of that name still shadows the implicit import.
    let tree = vlie_item_tree::queries::item_tree(db, file);
    !tree.imports.iter().any(|import| matches!(import, vlie_item_tree::ImportItem::Named { path, .. } if path.last() == Some(name) && !path.iter().map(vlie_item_tree::Name::as_str).eq(["java", "lang", name.as_str()])))
}

fn inferred_return_text<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
) -> Option<String> {
    let (DeclOrigin::Source(file)
    | DeclOrigin::Local { file, .. }
    | DeclOrigin::Anonymous { file, .. }) = member.owner.origin(db)
    else {
        return None;
    };
    if !db.lookup_file(file)?.language(db).is_kotlin() {
        return None;
    }
    let ty = crate::expression_types::inferred_member_type(db, view, member)?;
    Some(
        vlie_inference_bodies::TypePrinter::new(db)
            .with_kotlin_style(kotlin)
            .display_type(ty),
    )
}

/// The name and the parameters of `member` as a call in Kotlin or in Java
/// writes them. A Kotlin caller reads a compiled Kotlin declaration's from its
/// metadata, because its JVM method can have another name and takes an
/// extension's receiver and a suspending function's continuation too. The
/// name is `None` where it is the member's own.
pub fn call_parameters<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
) -> (Option<String>, Vec<(Option<String>, TypeRef)>) {
    if kotlin {
        let decl = type_decl(db, view, member.owner);
        if let Some(types) = decl.kotlin_value_parameters(member.index)
            && let Some(names) = decl.kotlin_value_parameter_names(member.index)
        {
            let function = decl.kotlin_member(member.index).and_then(|m| m.function());
            return (
                function.map(|f| f.name.to_string()),
                names.into_iter().map(Some).zip(types).collect(),
            );
        }
    }
    (None, parameters(db, view, member))
}

/// Gives `params` the names that arguments in Kotlin can use, those of
/// `declared`. A Java method has them from the Kotlin function it overrides.
pub fn take_kotlin_names(params: &mut [(Option<String>, TypeRef)], declared: &[KotlinValueParam]) {
    for ((name, _), param) in params.iter_mut().zip(declared) {
        if !param.name.is_empty() {
            *name = Some(param.name.to_string());
        }
    }
}

/// The type that a source method, field or property writes, including a
/// member of a class declared in a body or a Kotlin file's own declaration.
pub fn source_return_type(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    member: MemberId<'_>,
) -> Option<TypeRef> {
    with_source_member(db, view, member, |written| match written {
        SourceMember::Method(function) => function.return_type.clone(),
        SourceMember::Field(field) => Some(field.type_ref.clone()),
        SourceMember::Property(property) => property.type_ref.clone(),
        SourceMember::Constructor(_) => None,
    })
}

/// Source and library parameters in the selected class view. Missing
/// names retain their argument slots.
pub fn parameters<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Vec<(Option<String>, TypeRef)> {
    if let Some(params) = source_parameters(db, view, member) {
        return params
            .iter()
            .map(|p| (Some(p.name.to_string()), p.type_ref.clone()))
            .collect();
    }
    let decl = type_decl(db, view, member.owner);
    let names = decl.member_param_names(member.index);
    let type_refs = decl.member_param_type_refs(db, member.index);
    // A class file without `MethodParameters` or debug information names
    // none of its parameters; the class's source archive, where one is
    // attached, does.
    let from_source = if names.iter().any(Option::is_some) || type_refs.is_empty() {
        None
    } else {
        source_parameter_names(db, view, member)
    };
    type_refs
        .into_vec()
        .into_iter()
        .enumerate()
        .map(|(i, ty)| {
            let name = match &from_source {
                Some(source) => source.get(i).map(ToString::to_string),
                None => names
                    .get(i)
                    .and_then(Option::as_ref)
                    .map(ToString::to_string),
            };
            (name, ty)
        })
        .collect()
}

/// The names a library method's or constructor's source gives its
/// parameters, `None` where the class has no source archive or the source
/// has no declaration for the member.
fn source_parameter_names(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    member: MemberId<'_>,
) -> Option<Arc<[smol_str::SmolStr]>> {
    let copy = vlie_declaration_index::class_copy_in(db, view, member.owner)?;
    let names = crate::library::source_parameter_names(db, copy.jar_index, &copy.class_path)?;
    names.get(member.index as usize)?.clone()
}

/// The declarations whose written types or parameters a signature reads.
enum SourceMember<'a> {
    Method(&'a vlie_item_tree::FunctionItem),
    Constructor(&'a vlie_item_tree::ConstructorItem),
    Field(&'a vlie_item_tree::FieldItem),
    Property(&'a vlie_item_tree::PropertyItem),
}

impl<'a> SourceMember<'a> {
    fn of_member(member: &'a MemberItem) -> Option<Self> {
        Some(match member {
            MemberItem::Method(function) => Self::Method(function),
            MemberItem::Constructor(constructor) => Self::Constructor(constructor),
            MemberItem::Field(field) => Self::Field(field),
            MemberItem::Property(property) => Self::Property(property),
            _ => return None,
        })
    }
}

/// Read the source declaration whose index belongs to `view`, without
/// copying its item or losing top-level and body class declarations.
fn with_source_member<T>(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    member: MemberId<'_>,
    read: impl FnOnce(SourceMember<'_>) -> Option<T>,
) -> Option<T> {
    let index = member.index as usize;
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        let members = vlie_hir_queries::local_or_anon_members(db, member.owner)?;
        return read(SourceMember::of_member(members.get(index)?)?);
    };
    let tree = vlie_declaration_index::declarations_in(db, view, db.lookup_file(file)?);
    if let Some(class) = vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db)) {
        return read(SourceMember::of_member(class.members.get(index)?)?);
    }
    if !type_decl(db, ClassViewKey::POOL, member.owner).is_kotlin_file_facade(db) {
        return None;
    }
    match tree.items.get(index)? {
        vlie_item_tree::Item::Function(function) => read(SourceMember::Method(function)),
        vlie_item_tree::Item::Property(property) => read(SourceMember::Property(property)),
        _ => None,
    }
}

/// A source callable's parameters as the selected declaration view writes
/// them, or `None` for a library member.
fn source_parameters(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    member: MemberId<'_>,
) -> Option<Box<[vlie_item_tree::ParamItem]>> {
    with_source_member(db, view, member, |written| match written {
        SourceMember::Method(function) => Some(function.params.clone()),
        SourceMember::Constructor(constructor) => Some(constructor.params.clone()),
        _ => None,
    })
}

/// A parameter of type `ty` as its language declares it: `Type name` in Java
/// and `name: Type` in Kotlin.
pub fn declaration_text(name: Option<&str>, ty: String, kotlin: bool) -> String {
    match (name, kotlin) {
        (Some(name), true) => format!("{}: {ty}", kotlin_identifier(name)),
        (Some(name), false) => format!("{ty} {name}"),
        (None, _) => ty,
    }
}
