// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Kotlin call calls when it names no member: a function a body
//! declares, or a value, whose function type or `operator fun invoke` takes
//! the arguments.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_core::FileId;
use vlie_declaration_types::DeclKind;
use vlie_hir_queries::{BindingId, Body, DefKind, Expr, FunctionLoc, MemberId, Pat, Stmt};
use vlie_item_tree::{Item, MemberItem, TypeRef};
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeKind};

use vlie_ide_declaration_rendering::render::{
    TypeArgument, TypeArguments, callable, declaration_text, instantiated_text, kotlin_identifier,
};
use vlie_ide_symbol_queries::access::Access;
use vlie_ide_symbol_queries::implementation::class_of;
use vlie_ide_symbol_queries::navigation::{def_target, header_name, type_decl};

use super::arguments::{Lambda, Parameters};
use super::candidates::{
    CallExpr, MemberCall, applied, call_expr, classes_around, constructed, inheriting, invoke_call,
};
use super::instantiate::type_text;
use super::{Overload, lambda_for, render_signature};
use vlie_ide_symbol_queries::type_text::declared_type;

/// The functions and values a call can call by its name.
pub(super) struct Called<'db> {
    /// The local functions and the values of a function type.
    pub(super) functions: Vec<Overload>,
    /// The one of `functions` inference chose.
    pub(super) chosen: Option<usize>,
    /// The `invoke` functions of a value of any other type.
    pub(super) invoke: Option<MemberCall<'db>>,
    /// The `invoke` functions of the object or the companion object that the
    /// name of a class stands for. A constructor comes before them.
    pub(super) classifier: Option<MemberCall<'db>>,
    /// Whether the call is of the function type's own `invoke`, which no
    /// other function overloads.
    pub(super) alone: bool,
}

/// What the Kotlin call at `range` calls besides members and top-level
/// functions, or `None` for no such call.
pub(super) fn called<'db>(access: &Access<'db>, range: TextRange) -> Option<Called<'db>> {
    let db = access.db;
    let call = call_expr(access, range)?;
    let Expr::Call {
        receiver,
        method_name,
        type_args,
        args,
        ..
    } = &call.body.body.exprs[call.expr]
    else {
        return None;
    };
    let inference = &call.inference;
    // A value called with as many arguments as its type has parameters has
    // its receiver from the scope, which only a call without an error tells.
    let complete = inference
        .expr_types
        .get(call.expr)
        .is_some_and(|ty| !ty.has_error(db));
    let with_receiver = |ty: Type<'db>| {
        receiver.is_none()
            && !(complete && function_type(db, ty).is_some_and(|(_, own)| own.len() == args.len()))
    };
    if let Some(receiver) = *receiver
        && method_name == "invoke"
        && let Some(ty) = inference.expr_types.get(receiver)
        && function_type(db, ty).is_some()
    {
        let holder = inference
            .path_resolutions
            .get(receiver)
            .or_else(|| inference.field_resolutions.get(receiver))
            .or_else(|| {
                let called = inference.call_resolutions.get(receiver);
                called.filter(|def| matches!(def.kind, DefKind::Function(_)))
            })
            .map(|def| def.kind);
        return Some(Called {
            functions: vec![function_value(access, method_name, ty, holder, true)?],
            chosen: Some(0),
            invoke: None,
            classifier: None,
            alone: true,
        });
    }
    let named = inference
        .value_callee(call.expr)
        .or_else(|| inference.call_resolutions.get(call.expr))
        .map(|def| def.kind);
    let mut symbols = if receiver.is_none() {
        values_in_scope(access, &call, method_name)
    } else {
        Vec::new()
    };
    symbols.extend(named.filter(|def| !symbols.contains(def)));
    let mut found = Called {
        functions: Vec::new(),
        chosen: None,
        invoke: None,
        classifier: receiver
            .is_none()
            .then(|| object_named(access, method_name))
            .flatten()
            .and_then(|object| invoke_call(access, &call, object)),
        alone: false,
    };
    for symbol in symbols {
        let function = match symbol {
            DefKind::Local {
                body_owner,
                binding,
            } => local_function(db, body_owner, binding, type_args),
            _ => None,
        };
        let function = match function {
            Some(function) => Some(function),
            None => {
                let on = receiver.and_then(|receiver| inference.expr_types.get(receiver));
                let Some(ty) = value_type(access, &call, on, symbol) else {
                    continue;
                };
                if function_type(db, ty).is_none() {
                    found.invoke = found.invoke.or_else(|| invoke_call(access, &call, ty));
                    continue;
                }
                function_value(access, method_name, ty, Some(symbol), with_receiver(ty))
            }
        };
        if let Some(function) = function {
            if named == Some(symbol) {
                found.chosen = Some(found.functions.len());
            }
            found.functions.push(function);
        }
    }
    Some(found)
}

/// The object `name` stands for where the access is made: the one it names,
/// or the companion object of the class it names.
fn object_named<'db>(access: &Access<'db>, name: &str) -> Option<Type<'db>> {
    let db = access.db;
    let class = constructed(access, &[], name)?;
    let object = match type_decl(db, access.view, class).kind(db) {
        DeclKind::Object | DeclKind::CompanionObject => class,
        _ => vlie_declaration_index::companion_type_id_in(db, access.view, class)?,
    };
    Some(applied(db, object))
}

/// The locals, properties and fields `name` stands for where `call` is, by
/// the scope alone, so that arguments still missing change nothing.
fn values_in_scope<'db>(
    access: &Access<'db>,
    call: &CallExpr<'db>,
    name: &str,
) -> Vec<DefKind<'db>> {
    let db = access.db;
    let Some(&scope) = call.body.scopes.expr_scopes.get(&call.expr) else {
        return Vec::new();
    };
    vlie_name_resolution::resolve_name_in_body(
        db,
        &vlie_name_resolution::file_import_map(db, access.file),
        call.func,
        &call.body,
        scope,
        name,
        Namespace::Value,
        &vlie_inference_bodies::InferredFacts,
    )
    .into_iter()
    .filter_map(|name| match name {
        ResolvedName::Local(binding) => Some(DefKind::Local {
            body_owner: call.func,
            binding,
        }),
        ResolvedName::Captured { owner, binding } => Some(DefKind::Local {
            body_owner: owner,
            binding,
        }),
        ResolvedName::Member {
            owner,
            member_index,
        } => Some(DefKind::Property(MemberId::new(owner, member_index))),
        _ => None,
    })
    .collect()
}

/// The value `binding` of `body` is declared with.
fn initializer<'a, 'db>(body: &'a Body<'db>, binding: BindingId<'db>) -> Option<&'a Expr<'db>> {
    let &declaration = body.local_declarations.get(binding)?;
    match &body.stmts[declaration] {
        Stmt::Let { initializer, .. } => initializer.map(|value| &body.exprs[value]),
        _ => None,
    }
}

/// The function `binding` of `owner`'s body names, with the type arguments
/// `written` in the call, or `None` for any other local.
fn local_function<'db>(
    db: &'db dyn Db,
    owner: FunctionLoc<'db>,
    binding: BindingId<'db>,
    written: &[TypeRef],
) -> Option<Overload> {
    let source = vlie_hir_queries::function_body(db, owner);
    if !source.source_map.is_kotlin_local_function(binding) {
        return None;
    }
    let body = &source.body;
    let Expr::Lambda {
        params,
        param_types,
        signature,
        ..
    } = initializer(body, binding)?
    else {
        return None;
    };
    let mut arguments = TypeArguments::default();
    if let Some(signature) = signature
        && signature.type_params.len() == written.len()
    {
        for (param, written) in signature.type_params.iter().zip(written) {
            arguments.insert(param.name.to_string(), TypeArgument::written(written, true));
        }
    }
    let has_default: Vec<bool> = params
        .iter()
        .map(|param| {
            signature.as_ref().is_some_and(|signature| {
                signature.param_defaults.iter().any(|(own, _)| own == param)
            })
        })
        .collect();
    let vararg = signature
        .as_ref()
        .and_then(|signature| signature.vararg)
        .and_then(|vararg| params.iter().position(|&param| param == vararg));
    let params: Vec<(Option<String>, TypeRef)> = params
        .iter()
        .zip(param_types)
        .map(|(&param, ty)| {
            let name = match &body.pats[param] {
                Pat::Bind { binding, .. } => Some(body.bindings[*binding].name.to_string()),
                _ => None,
            };
            (name, ty.clone().unwrap_or(TypeRef::Error))
        })
        .collect();
    let lambda = match params.last().map(|(_, ty)| ty.unannotated()) {
        Some(TypeRef::Function { .. }) => Lambda::Taken,
        Some(_) => Lambda::Unknown,
        None => Lambda::Refused,
    };
    let declared = params
        .iter()
        .zip(has_default)
        .enumerate()
        .map(|(index, ((name, _), has_default))| KotlinValueParam {
            name: name.as_deref().map(SmolStr::new).unwrap_or_default(),
            has_default,
            is_vararg: vararg == Some(index),
        })
        .collect();
    Some(Overload {
        signature: render_signature(
            &body.bindings[binding].name,
            &params,
            vararg,
            true,
            &arguments,
        ),
        parameters: Parameters::new(declared, lambda),
    })
}

/// The receiver and the parameters of the function type `ty`.
fn function_type<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
) -> Option<(Option<Type<'db>>, &'db [Type<'db>])> {
    match ty.kind(db) {
        TypeKind::Function {
            receiver, params, ..
        } => Some((*receiver, params)),
        _ => None,
    }
}

/// A call by `name` of a value of the function type `ty` that `holder`
/// declares. Its receiver is the first argument `with_receiver`.
fn function_value<'db>(
    access: &Access<'db>,
    name: &str,
    ty: Type<'db>,
    holder: Option<DefKind<'db>>,
    with_receiver: bool,
) -> Option<Overload> {
    let db = access.db;
    let (receiver, params) = function_type(db, ty)?;
    let written = holder
        .and_then(|holder| written_function_type(db, holder))
        .filter(|written| written.params.len() == params.len())
        .unwrap_or_else(|| WrittenFunctionType {
            receiver: None,
            params: vec![(None, TypeRef::Error); params.len()],
            arguments: TypeArguments::default(),
        });
    let arguments = &written.arguments;
    let text = |ty: Type<'db>, written: &TypeRef| {
        if ty.has_error(db) && *written != TypeRef::Error {
            instantiated_text(written, true, arguments)
        } else {
            type_text(db, ty, true)
        }
    };
    let shown: Vec<String> = receiver
        .filter(|_| with_receiver)
        .map(|ty| text(ty, written.receiver.as_ref().unwrap_or(&TypeRef::Error)))
        .into_iter()
        .chain(
            params
                .iter()
                .zip(&written.params)
                .map(|(&ty, (name, written))| {
                    declaration_text(name.as_deref(), text(ty, written), true)
                }),
        )
        .collect();
    Some(Overload {
        // Kotlin takes no named argument for a function type's parameter.
        parameters: Parameters::new(
            vec![KotlinValueParam::default(); shown.len()],
            params
                .last()
                .map_or(Lambda::Refused, |&ty| lambda_for(access, ty)),
        ),
        signature: callable(&kotlin_identifier(name), shown, "", false),
    })
}

/// The type of the value `symbol`, a local, or a property or field of the
/// value of type `on` or without one of the scope of `call`.
fn value_type<'db>(
    access: &Access<'db>,
    call: &CallExpr<'db>,
    on: Option<Type<'db>>,
    symbol: DefKind<'db>,
) -> Option<Type<'db>> {
    let (db, view) = (access.db, access.view);
    let member = match symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let inference = vlie_inference_bodies::inference(db, body_owner);
            return inference.binding_types.get(binding).copied();
        }
        DefKind::Property(member) | DefKind::Field(member) => member,
        _ => return None,
    };
    let imports = vlie_name_resolution::file_import_map(db, access.file);
    if !type_decl(db, view, member.owner).is_kotlin_file_facade(db) {
        let on = on.unwrap_or_else(|| {
            let classes = classes_around(access, call.func);
            let class = inheriting(access, &classes, member.owner).unwrap_or(member.owner);
            declared_type(db, view, class)
        });
        return property_type(access, on, member)
            .or_else(|| {
                vlie_inference_bodies::member_field_type(
                    db,
                    &imports,
                    on,
                    member.owner,
                    member.index,
                )
            })
            .or_else(|| {
                vlie_ide_symbol_queries::expression_types::inferred_property_type(db, member)
            });
    }
    let resolved = |imports: &_, ty: &TypeRef| {
        let ty = vlie_inference_bodies::resolve_type_ref_with_owner(db, imports, ty, None);
        (!ty.has_error(db)).then_some(ty)
    };
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        let declared = type_decl(db, view, member.owner).kotlin_return_type(member.index)?;
        return resolved(&imports, &declared);
    };
    let file = db.lookup_file(file)?;
    let Item::Property(property) = vlie_declaration_index::declarations_in(db, view, file)
        .items
        .get(member.index as usize)?
    else {
        return None;
    };
    match &property.type_ref {
        Some(declared) => {
            let imports = vlie_name_resolution::file_import_map(db, file);
            known_parts(db, file, declared, |ty| resolved(&imports, ty))
        }
        None => vlie_ide_symbol_queries::expression_types::inferred_property_type(db, member),
    }
}

/// The type that the source property `member` of a class writes, read on a
/// value of type `on`, with the nullability it writes, which
/// `member_field_type` drops.
fn property_type<'db>(
    access: &Access<'db>,
    on: Type<'db>,
    member: MemberId<'db>,
) -> Option<Type<'db>> {
    let (db, view) = (access.db, access.view);
    if let Some(items) = vlie_hir_queries::local_or_anon_members(db, member.owner) {
        let MemberItem::Property(property) = items.get(member.index as usize)? else {
            return None;
        };
        let ty = vlie_inference_bodies::resolve_body_class_member_type(
            db,
            view,
            &vlie_name_resolution::file_import_map(db, access.file),
            member.owner,
            property.type_ref.as_ref()?,
        );
        return (!ty.has_error(db) && !ty.has_type_param(db)).then_some(ty);
    }
    let written = vlie_ide_declaration_rendering::render::source_return_type(db, view, member)?;
    let holder = std::iter::once(on)
        .chain(
            vlie_inference_bodies::parameterized_supertypes(db, view, on)
                .iter()
                .copied(),
        )
        .find(|&ty| class_of(db, ty) == Some(member.owner))?;
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    known_parts(db, db.lookup_file(file)?, &written, |ty| {
        vlie_inference_bodies::kotlin_member_type(db, view, holder, ty)
    })
}

/// The type `read` gives for `written` in `file`, or for a function type with
/// a type that doesn't resolve, the function type of the types that do.
fn known_parts<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    written: &TypeRef,
    read: impl Fn(&TypeRef) -> Option<Type<'db>>,
) -> Option<Type<'db>> {
    read(written).or_else(|| {
        let aliased = vlie_declarations_kotlin::expand_type_alias(db, file.file_id(db), written);
        let TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } = aliased.as_ref().unwrap_or(written).unannotated()
        else {
            return None;
        };
        let part = |ty: &TypeRef| read(ty).unwrap_or_else(|| Type::new_error(db));
        let kind = TypeKind::Function {
            receiver: receiver.as_deref().map(part),
            params: context.iter().chain(params).map(part).collect(),
            ret: part(ret),
            suspend: *suspend,
        };
        Some(Type::new(db, kind, *nullable))
    })
}

/// A function type as the source writes it.
struct WrittenFunctionType {
    receiver: Option<TypeRef>,
    /// The context types and the parameters, with the names it gives them.
    params: Vec<(Option<String>, TypeRef)>,
    /// What stands for the type parameters of the typealias that writes it.
    arguments: TypeArguments,
}

/// The function type that the declaration of `holder` writes, by a typealias
/// too, or with the parameters of a lambda, or `None` where it writes none.
fn written_function_type<'db>(
    db: &'db dyn Db,
    holder: DefKind<'db>,
) -> Option<WrittenFunctionType> {
    // A typealias may stand for another one, or on a cycle for no type.
    const MAX_ALIASES: usize = 16;
    let mut holder = holder;
    let mut arguments = TypeArguments::default();
    for _ in 0..MAX_ALIASES {
        let Some((file, node, ty)) = written_type(db, &holder) else {
            return lambda_type(db, &holder);
        };
        match ty.unannotated() {
            TypeRef::Function {
                context,
                receiver,
                params,
                ..
            } => {
                let names = function_type_node(&node)
                    .map_or_else(Vec::new, |node| parameter_names(&node))
                    .into_iter()
                    .chain(std::iter::repeat(None));
                let context = context.iter().map(|ty| (None, ty.clone()));
                return Some(WrittenFunctionType {
                    receiver: receiver.as_deref().cloned(),
                    params: context.chain(names.zip(params.iter().cloned())).collect(),
                    arguments,
                });
            }
            TypeRef::Named { type_args, .. } => {
                let alias = vlie_declarations_kotlin::type_alias_named(db, file, &ty)?;
                let params =
                    vlie_declarations_kotlin::type_alias_decl(db, file, alias)?.type_params;
                arguments = params
                    .iter()
                    .zip(type_args)
                    .map(|(param, written)| {
                        let argument = TypeArgument {
                            text: instantiated_text(written, true, &arguments),
                            ..TypeArgument::written(written, true)
                        };
                        (param.to_string(), argument)
                    })
                    .collect();
                holder = DefKind::TypeAlias(alias);
            }
            _ => return None,
        }
    }
    None
}

/// The type that the declaration of `holder` writes, and the file it is in.
fn written_type(db: &dyn Db, holder: &DefKind<'_>) -> Option<(FileId, SyntaxNode, TypeRef)> {
    let target = def_target(db, holder)?;
    let root = vlie_parse_queries::queries::full_cst(db, db.lookup_file(target.file)?).cst();
    let name = vlie_parse_queries::positioning::token_at_offset(&root, target.focus_range.start())
        .right_biased()?;
    // The name, its declaration, and the declaration of several variables.
    let (node, ty) = name.parent_ancestors().take(3).find_map(|node| {
        node.children().find_map(|child| {
            let ty = vlie_item_tree::kotlin_type_ref(&child);
            (ty != TypeRef::Error).then_some((child, ty))
        })
    })?;
    Some((target.file, node, ty))
}

/// The parameters of the lambda that the local `holder` is declared with.
fn lambda_type(db: &dyn Db, holder: &DefKind<'_>) -> Option<WrittenFunctionType> {
    let &DefKind::Local {
        body_owner,
        binding,
    } = holder
    else {
        return None;
    };
    let source = vlie_hir_queries::function_body(db, body_owner);
    let Expr::Lambda { param_types, .. } = initializer(&source.body, binding)? else {
        return None;
    };
    let params = param_types.iter();
    Some(WrittenFunctionType {
        receiver: None,
        params: params
            .map(|ty| (None, ty.clone().unwrap_or(TypeRef::Error)))
            .collect(),
        arguments: TypeArguments::default(),
    })
}

/// The names the function type `node` gives its parameters.
fn parameter_names(node: &SyntaxNode) -> Vec<Option<String>> {
    node.children()
        .filter(|child| child.kind() == SyntaxKind::KT_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|child| child.kind() == SyntaxKind::KT_PARAM)
        .map(|param| {
            param
                .children_with_tokens()
                .any(|child| child.kind() == SyntaxKind::COLON)
                .then(|| header_name(&param))
                .flatten()
                .map(|name| vlie_parse_queries::identifier_name(name.text()).to_owned())
        })
        .collect()
}

/// The function type `node` is, in parentheses or nullable too.
fn function_type_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    match node.kind() {
        SyntaxKind::KT_FUNCTION_TYPE => Some(node.clone()),
        SyntaxKind::KT_NULLABLE_TYPE | SyntaxKind::KT_PAREN_TYPE => {
            node.children().find_map(|child| function_type_node(&child))
        }
        _ => None,
    }
}
