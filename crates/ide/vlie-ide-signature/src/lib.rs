// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Signature help, overload presentation, argument mapping, and active
//! parameter selection.
//!
//! Signature help (SPC-0310): the overloads of the call around the cursor
//! and the parameter the cursor is at.

#[cfg(test)]
use vlie_test_support as _;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, FunctionLoc, MemberId};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{
    AvailabilityLevel, Db, DeclOrigin, SourceFile, TypeId, VlieDatabase, WellKnownType,
};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_ide_declaration_rendering::render::{
    TypeArguments, array_element, kotlin_identifier, parameter_text,
};
use vlie_ide_symbol_queries::access::Access;

use arguments::{Arguments, Lambda, Parameters, active_overload};
use candidates::MemberCall;
use instantiate::Instantiation;

pub use arguments::call_of;
pub use candidates::{Call, call_resolution};
pub use vlie_ide_declaration_rendering::render::{call_parameters, take_kotlin_names};
pub use vlie_ide_symbol_queries::callables::call_member;

mod annotations;
mod arguments;
mod candidates;
mod instantiate;
mod members;
mod source;
mod top_level;
mod values;

pub use vlie_ide_symbol_queries::type_text::{Signature, declared_type};

/// The signatures of the call around the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureHelp {
    /// Every overload of the callee.
    pub signatures: Vec<Signature>,
    /// The overload inference chose, or the first that takes the argument
    /// at the cursor (REQ-1369).
    pub active_signature: usize,
}

/// Signature help at `offset`: the innermost call whose `(` precedes the
/// cursor, so in `outer(inner(|))` it is `inner` (REQ-1370).
pub fn signature_help(
    db: &VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Option<SignatureHelp> {
    let level = db.availability();
    if level == AvailabilityLevel::Lexical {
        return None;
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let arguments = Arguments::around(&root, offset)?;
    if level < AvailabilityLevel::FullSemantic {
        return source::source_help(db, file, &arguments, level);
    }
    let call = call_of(&arguments.node)?;
    // The space before a call is part of its node, and may follow a class
    // whose private members the call doesn't reach.
    let written = vlie_parse_queries::positioning::significant_range(&root, call.text_range());
    let access = Access::at(db, file, &root, written.start());
    let kotlin = file.language(db) != Language::Java;
    if matches!(
        call.kind(),
        SyntaxKind::KT_ANNOTATION_ENTRY | SyntaxKind::KT_ANNOTATION
    ) {
        let class = candidates::annotation_class(&access, &call)?;
        let overloads = match annotations::elements(&access, class) {
            Some(elements) => vec![elements],
            None => {
                let constructors = candidates::constructors(&access, class);
                listed(
                    &access,
                    None,
                    None,
                    &constructors,
                    &Instantiation::default(),
                )
                .0
            }
        };
        return help(overloads, &arguments, None);
    }
    let range = call.text_range();
    let called = kotlin.then(|| values::called(&access, range)).flatten();
    let alone = called.as_ref().is_some_and(|called| called.alone);
    let mut overloads = Vec::new();
    let mut chosen = None;
    // What is found first is nearer to the call, and `chosen` counts from the
    // start of the whole list.
    let mut add = |(more, own): (Vec<Overload>, Option<usize>)| {
        chosen = chosen.or_else(|| Some(overloads.len() + own?));
        overloads.extend(more);
    };
    let mut classifier = None;
    if let Some(called) = called {
        classifier = called.classifier;
        add((called.functions, called.chosen));
        if let Some(invoke) = called.invoke {
            add(listed_call(&access, &invoke));
        }
    }
    match call_resolution(&access, range).filter(|_| !alone) {
        Some(Call::Members(found)) => {
            add(listed_call(&access, &found));
        }
        Some(Call::DefaultConstructor(owner)) => {
            add((default_constructor(db, owner).into_iter().collect(), None));
        }
        None => {}
    }
    if let Some(invoke) = classifier {
        add(listed_call(&access, &invoke));
    }
    if overloads.is_empty() && kotlin {
        let elements = annotations::called(&access, range)
            .and_then(|class| annotations::elements(&access, class));
        overloads.extend(elements);
    }
    help(overloads, &arguments, chosen)
}

/// Whether the file of `access` is a Kotlin one.
fn is_kotlin(access: &Access<'_>) -> bool {
    access.file.language(access.db) != Language::Java
}

/// The overloads `call` could mean, and the index of the one inference chose.
fn listed_call<'db>(
    access: &Access<'db>,
    call: &MemberCall<'db>,
) -> (Vec<Overload>, Option<usize>) {
    let func = Some(call.site.0);
    listed(
        access,
        func,
        call.resolved,
        &call.overloads,
        &call.instantiation,
    )
}

/// The overloads `members` are, with the index of `resolved`, the one
/// inference chose, for a call in the body of `func`, `None` for an annotation.
/// `told` is what the call says about their type parameters.
fn listed<'db>(
    access: &Access<'db>,
    func: Option<FunctionLoc<'db>>,
    resolved: Option<MemberId<'db>>,
    members: &[MemberId<'db>],
    told: &Instantiation<'db>,
) -> (Vec<Overload>, Option<usize>) {
    let (db, view) = (access.db, access.view);
    let kotlin = is_kotlin(access);
    let overloads = members
        .iter()
        .map(|&m| {
            let arguments = told.arguments(db, view, m, resolved == Some(m), kotlin);
            overload(access, func, m, &arguments)
        })
        .collect();
    (overloads, members.iter().position(|&m| Some(m) == resolved))
}

/// An overload as it is shown and as arguments are passed to it.
struct Overload {
    signature: Signature,
    parameters: Parameters,
}

/// The help for a call with `arguments` of one of `overloads`, or `None`
/// when there is none. `chosen` is the one inference chose.
fn help(
    overloads: Vec<Overload>,
    arguments: &Arguments,
    chosen: Option<usize>,
) -> Option<SignatureHelp> {
    let (mut signatures, parameters): (Vec<_>, Vec<_>) = overloads
        .into_iter()
        .map(|overload| (overload.signature, overload.parameters))
        .unzip();
    let active_signature = active_overload(&parameters, arguments, chosen);
    for (signature, parameters) in signatures.iter_mut().zip(&parameters) {
        signature.active_parameter = parameters.active(arguments);
    }
    (!signatures.is_empty()).then_some(SignatureHelp {
        signatures,
        active_signature,
    })
}

/// The constructor of the Kotlin class `owner`, which declares none.
fn default_constructor<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<Overload> {
    let name = owner.fqn_ref(db).class_path.last()?.as_str();
    let mut signature = render_signature(name, &[], None, true, &TypeArguments::default());
    signature.documentation =
        vlie_ide_declaration_rendering::hover::source_documentation(db, &DefKind::Type(owner))
            .map(|doc| doc.to_string());
    Some(Overload {
        signature,
        parameters: Parameters::new(Vec::new(), Lambda::Refused),
    })
}

/// `params`, those `member` has for a call in Kotlin or in Java, as arguments
/// are passed to them in the body of `func`. An annotation is in none, and calls
/// a constructor, which inherits no names or defaults.
fn declared_parameters<'db>(
    access: &Access<'db>,
    func: Option<FunctionLoc<'db>>,
    member: MemberId<'db>,
    params: &[(Option<String>, TypeRef)],
) -> Vec<KotlinValueParam> {
    let (db, view) = (access.db, access.view);
    let kotlin = is_kotlin(access);
    let vararg = vlie_ide_declaration_rendering::render::vararg_parameter(db, view, member, kotlin);
    let known = match func.filter(|_| kotlin) {
        Some(func) => vlie_inference_bodies::kotlin_value_parameters(db, func, &[member])
            .pop()
            .flatten(),
        None if kotlin
            && vlie_ide_symbol_queries::spelling::declared_in_kotlin(db, member.owner) =>
        {
            let defaults =
                vlie_ide_declaration_rendering::render::parameters_with_default(db, view, member);
            Some(named_parameters(params, &defaults))
        }
        None => None,
    };
    let mut declared = known
        .filter(|known| known.len() == params.len())
        .unwrap_or_else(|| vec![KotlinValueParam::default(); params.len()]);
    for (index, param) in declared.iter_mut().enumerate() {
        param.is_vararg = vararg == Some(index);
    }
    declared
}

/// `params` with the names they have, and a default where `defaults` has one.
fn named_parameters(
    params: &[(Option<String>, TypeRef)],
    defaults: &[bool],
) -> Vec<KotlinValueParam> {
    params
        .iter()
        .enumerate()
        .map(|(index, (name, _))| KotlinValueParam {
            name: name.as_deref().map(SmolStr::new).unwrap_or_default(),
            has_default: defaults.get(index).copied().unwrap_or(false),
            is_vararg: false,
        })
        .collect()
}

/// The type `written`, one of `member`'s declaration, as its file reads it.
fn declared_type_of<'db>(
    access: &Access<'db>,
    member: MemberId<'db>,
    written: &TypeRef,
) -> Type<'db> {
    let db = access.db;
    let source = match member.owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => db.lookup_file(file),
        // A library's types are qualified, so any file's imports do.
        _ => Some(access.file),
    };
    source.map_or_else(
        || Type::new_error(db),
        |source| {
            let imports = vlie_name_resolution::file_import_map(db, source);
            vlie_inference_bodies::resolve_type_ref_with_owner(
                db,
                &imports,
                written,
                Some(member.owner),
            )
        },
    )
}

/// Whether a parameter of the type `ty` takes a lambda.
fn lambda_for<'db>(access: &Access<'db>, ty: Type<'db>) -> Lambda {
    let db = access.db;
    match ty.kind(db) {
        TypeKind::Function { .. } | TypeKind::TypeParam { .. } => Lambda::Taken,
        TypeKind::Applied { base, .. } => {
            let value = Type::new(db, ty.kind(db).clone(), Nullability::NotNull);
            if vlie_inference_bodies::is_kotlin_function_type(db, value)
                || base.is(db, WellKnownType::KotlinAny)
                || base.is(db, WellKnownType::JavaLangObject)
            {
                return Lambda::Taken;
            }
            match vlie_inference_bodies::is_functional_interface(db, access.view, *base) {
                Some(true) => Lambda::Taken,
                Some(false) => Lambda::Refused,
                None => Lambda::Unknown,
            }
        }
        TypeKind::Primitive(_) | TypeKind::Array(_) => Lambda::Refused,
        _ => Lambda::Unknown,
    }
}

/// The written type of the value that a call of `member` in `func` takes at
/// `offset` in its argument list `list`: the parameter's, or the element's
/// where it takes any number of values. `None` where no parameter takes one.
pub fn argument_type_ref<'db>(
    access: &Access<'db>,
    (func, member): (FunctionLoc<'db>, MemberId<'db>),
    list: SyntaxNode,
    offset: TextSize,
) -> Option<TypeRef> {
    let arguments = Arguments::of(list, offset);
    let params = call_parameters(access.db, access.view, member, is_kotlin(access)).1;
    let declared = declared_parameters(access, Some(func), member, &params);
    let parameters = Parameters::new(declared, Lambda::Unknown);
    let index = parameters.active(&arguments)?;
    let ty = &params.get(index)?.1;
    if parameters.vararg() != Some(index) {
        return Some(ty.clone());
    }
    // A named argument gives all the values, as one array.
    arguments
        .active_name()
        .is_none()
        .then(|| array_element(ty).clone())
}

/// `member` as a call in Kotlin or in Java shows it, with `arguments` for its
/// type parameters.
fn overload<'db>(
    access: &Access<'db>,
    func: Option<FunctionLoc<'db>>,
    member: MemberId<'db>,
    arguments: &TypeArguments,
) -> Overload {
    let (db, view) = (access.db, access.view);
    let kotlin = is_kotlin(access);
    let found = members::member(db, view, member);
    let symbol = if found
        .as_ref()
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
    {
        DefKind::Constructor(member)
    } else {
        DefKind::Function(member)
    };
    let name = match found.as_ref().map(|m| &m.kind) {
        Some(MemberDeclKind::Constructor { .. }) | None => member
            .owner
            .fqn(db)
            .class_path
            .last()
            .map_or_else(String::new, ToString::to_string),
        Some(_) => found.map_or_else(String::new, |m| m.name.to_string()),
    };
    let (declared, mut params) = call_parameters(db, view, member, kotlin);
    let lambda = match params.last().filter(|_| kotlin) {
        Some((_, ty)) => lambda_for(access, declared_type_of(access, member, ty)),
        None => Lambda::Refused,
    };
    let parameters = Parameters::new(declared_parameters(access, func, member, &params), lambda);
    take_kotlin_names(&mut params, &parameters.declared);
    let vararg = parameters.vararg();
    let render_full = match member.owner.origin(db) {
        DeclOrigin::Bytecode => true,
        DeclOrigin::Source(file) => db
            .lookup_file(file)
            .is_some_and(|file| (file.language(db) != Language::Java) != kotlin),
        _ => false,
    };
    let shared = render_full
        .then(|| {
            vlie_ide_declaration_rendering::render::member_signature(
                db, view, member, kotlin, &params, arguments,
            )
        })
        .flatten();
    let mut signature = shared.unwrap_or_else(|| {
        // Java declares the array, Kotlin its element.
        if !kotlin && let Some((_, ty)) = vararg.and_then(|index| params.get_mut(index)) {
            *ty = array_element(ty).clone();
        }
        let name = declared.as_deref().unwrap_or(&name);
        render_signature(name, &params, vararg, kotlin, arguments)
    });
    signature.documentation = vlie_ide_declaration_rendering::hover::source_documentation(
        db,
        &vlie_ide_symbol_queries::symbol::declared_symbol(db, view, &symbol),
    )
    .map(|doc| doc.to_string())
    .or_else(|| vlie_ide_declaration_rendering::library::library_documentation(db, view, &symbol));
    Overload {
        signature,
        parameters,
    }
}

/// `name` with `params`, each its name and the type of its arguments, the one
/// at `vararg` taking any number of them.
fn render_signature(
    name: &str,
    params: &[(Option<String>, TypeRef)],
    vararg: Option<usize>,
    kotlin: bool,
    arguments: &TypeArguments,
) -> Signature {
    let name = if kotlin {
        &kotlin_identifier(name)
    } else {
        name
    };
    vlie_ide_declaration_rendering::render::callable(
        name,
        params.iter().enumerate().map(|(index, (name, ty))| {
            parameter_text(
                name.as_deref(),
                ty,
                vararg == Some(index),
                kotlin,
                arguments,
            )
        }),
        "",
        vararg.is_some_and(|index| index + 1 == params.len()),
    )
}
