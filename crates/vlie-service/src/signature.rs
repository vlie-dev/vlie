// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Signature help (SPC-0310): the overloads of the call around the cursor
//! and the parameter the cursor is at.

use rowan::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_def::{MemberDeclKind, TypeRef};
use vlie_hir::{DefKind, MemberId};
use vlie_parser::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};
use vlie_types::{Type, TypeArg, TypeKind};

use crate::access::Access;
use crate::implementation::{all_supertypes, class_of};

use crate::hover::{TypeArguments, declaration_text, instantiated_text, parameters};
use crate::navigation::type_decl;

mod instantiate;
mod source;

use instantiate::Instantiation;

/// One overload as signature help shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// The whole signature, such as `twice(int n, int m)`.
    pub label: String,
    /// Each parameter's place in `label`, by byte offsets.
    pub parameters: Vec<(u32, u32)>,
    /// Whether the last parameter takes any number of arguments.
    pub variadic: bool,
    /// The doc comment, as CommonMark.
    pub documentation: Option<String>,
}

/// The signatures of the call around the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureHelp {
    /// Every overload of the callee.
    pub signatures: Vec<Signature>,
    /// The overload inference chose, or the first that takes the argument
    /// at the cursor (REQ-1369).
    pub active_signature: usize,
    /// The index of the argument at the cursor, counted by the commas
    /// before it at the call's own level.
    pub active_parameter: usize,
}

/// Signature help at `offset`: the innermost call whose `(` precedes the
/// cursor, so in `outer(inner(|))` it is `inner` (REQ-1370).
pub fn signature_help(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<SignatureHelp> {
    let level = db.availability();
    if level == AvailabilityLevel::Lexical {
        return None;
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = root.token_at_offset(offset).left_biased()?;
    let arguments = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::ARG_LIST | SyntaxKind::KT_VALUE_ARG_LIST
        ) && n
            .first_token()
            .is_some_and(|open| open.text() == "(" && open.text_range().end() <= offset)
            && n.last_token()
                .is_none_or(|close| close.text() != ")" || offset <= close.text_range().start())
    })?;
    let call = arguments.parent()?;
    let arguments = Arguments::of(arguments, offset);
    if level < AvailabilityLevel::FullSemantic {
        return source::source_help(db, file, &arguments, level);
    }
    let access = Access::at(db, file, &root, call.text_range().start());
    let view = access.view;
    let Call {
        resolved,
        overloads,
        instantiation,
    } = match call_resolution(&access, call.text_range()) {
        Some(call) => call,
        // A `new` expression inference couldn't resolve, such as one still
        // being typed, lists the created class's constructors.
        None => {
            let created = created_type(db, file, call.text_range())?;
            let TypeKind::Applied { base, .. } = created.kind(db) else {
                return None;
            };
            Call {
                resolved: None,
                overloads: constructors(&access, *base),
                instantiation: Instantiation {
                    receiver: Some(created),
                    ..Instantiation::default()
                },
            }
        }
    };
    if overloads.is_empty() {
        return None;
    }
    let kotlin = file.language(db) != Language::Java;
    let signatures: Vec<Signature> = overloads
        .iter()
        .map(|&m| {
            let chosen = resolved == Some(m);
            let arguments = instantiation.arguments(db, view, m, chosen, kotlin);
            signature(db, view, m, kotlin, &arguments)
        })
        .collect();
    // The overload inference chose, while it takes every argument the call
    // has, and otherwise the one the arguments fit best.
    let active_signature = overloads
        .iter()
        .position(|m| Some(*m) == resolved)
        .filter(|&i| takes(&signatures[i], arguments.last))
        .or_else(|| best_fit(&signatures, &arguments, |_| true))
        .unwrap_or(0);
    // A Kotlin named argument stands for the parameter it names, wherever
    // it sits in the list.
    let active_parameter = argument_name(&arguments.node, arguments.active)
        .and_then(|named| {
            value_parameters(db, view, overloads[active_signature])
                .iter()
                .position(|(name, _)| name.as_deref() == Some(named.as_str()))
        })
        .unwrap_or(arguments.active);
    Some(SignatureHelp {
        signatures,
        active_signature,
        active_parameter,
    })
}

/// A call's argument list, with where the cursor is in it.
struct Arguments {
    /// The list, parentheses included.
    node: SyntaxNode,
    /// The index of the argument at the cursor.
    active: usize,
    /// The index of the call's last argument or of the one at the cursor,
    /// whichever is later: an overload that fits takes every argument the
    /// call has, the ones after the cursor too.
    last: usize,
    /// How many arguments the call has, an empty one before a comma
    /// included.
    count: usize,
}

impl Arguments {
    fn of(node: SyntaxNode, offset: TextSize) -> Arguments {
        let tokens: Vec<_> = node
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|t| t.text() == ",")
            .map(|t| t.text_range().end())
            .collect();
        let active = tokens.iter().filter(|&&end| end <= offset).count();
        let written = node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .any(|t| !t.kind().is_trivia() && !matches!(t.text(), "(" | ")"));
        Arguments {
            active,
            last: active.max(tokens.len()),
            count: if written { tokens.len() + 1 } else { 0 },
            node,
        }
    }
}

/// The overload of `signatures` the call's arguments fit best, among those
/// `fits` allows: the first that takes exactly as many arguments as the
/// call has, else the first that takes them all (REQ-1369, REQ-8777).
fn best_fit(
    signatures: &[Signature],
    arguments: &Arguments,
    fits: impl Fn(usize) -> bool,
) -> Option<usize> {
    let exact = |s: &Signature| {
        s.parameters.len() == arguments.count
            || (s.variadic && arguments.count + 1 >= s.parameters.len())
    };
    let allowed = || (0..signatures.len()).filter(|&i| fits(i));
    allowed()
        .find(|&i| exact(&signatures[i]))
        .or_else(|| allowed().find(|&i| takes(&signatures[i], arguments.last)))
        .or_else(|| allowed().next())
        .or((!signatures.is_empty()).then_some(0))
}

/// The name the `index`-th argument of `arguments` gives, as in Kotlin's
/// `times = 2`.
fn argument_name(arguments: &SyntaxNode, index: usize) -> Option<String> {
    let argument = arguments
        .children()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
        .nth(index)?;
    let mut tokens = argument
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia());
    let name = tokens.next().filter(|t| t.kind() == SyntaxKind::IDENT)?;
    tokens
        .next()
        .is_some_and(|t| t.text() == "=")
        .then(|| name.text().to_owned())
}

/// Whether `signature` has a parameter at `index`.
fn takes(signature: &Signature, index: usize) -> bool {
    index < signature.parameters.len() || signature.variadic
}

struct Call<'db> {
    resolved: Option<MemberId<'db>>,
    overloads: Vec<MemberId<'db>>,
    instantiation: Instantiation<'db>,
}

/// The method or constructor at the call site and the alternatives in scope.
fn call_resolution<'db>(access: &Access<'db>, range: TextRange) -> Option<Call<'db>> {
    let db = access.db;
    let file = access.file;
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let Some((_, &expr)) = body
            .source_map
            .expr_map
            .iter()
            .find(|(p, _)| p.range == range)
        else {
            continue;
        };
        let inference = vlie_infer::inference(db, func);
        let data = &body.body.exprs[expr];
        let resolved = call_member(db, file, &inference, expr, data);
        let (receiver_expr, method_name, args, type_args) = match data {
            vlie_hir::Expr::Call {
                receiver,
                method_name,
                args,
                type_args,
                ..
            } => (
                *receiver,
                Some(method_name),
                args.as_ref(),
                type_args.clone(),
            ),
            _ => (None, None, [].as_slice(), Box::default()),
        };
        let receiver = receiver_expr.and_then(|id| inference.expr_types.get(id));
        let inferred = inference.method_type_args(expr).map(Box::from);
        let call = |resolved: Option<MemberId<'db>>, overloads: Vec<MemberId<'db>>| {
            let constructs = overloads
                .first()
                .is_some_and(|&m| is_constructor(access, m));
            let receiver = if constructs {
                inference.expr_types.get(expr)
            } else {
                receiver.or_else(|| implicit_receiver(access, *overloads.first()?))
            };
            Some(Call {
                resolved,
                overloads,
                instantiation: Instantiation {
                    receiver,
                    written: type_args.clone(),
                    inferred: inferred.clone(),
                    file: Some(file),
                },
            })
        };
        if let Some(member) = resolved {
            return call(resolved, overloads(access, member, receiver));
        }
        let method_name = method_name?;
        // A call no overload applies to yet, as one still being typed, lists
        // the methods of its name.
        let java = file.language(db) == Language::Java;
        let receiver_or_named = receiver.or_else(|| {
            let named = inference.named_type(receiver_expr?)?;
            java.then(|| applied(db, named, Vec::new()))
        });
        let classes = match receiver_expr {
            Some(_) => receiver_or_named
                .and_then(|ty| class_of(db, ty))
                .into_iter()
                .collect(),
            None => access.classes.to_vec(),
        };
        if let Some(member) = classes
            .into_iter()
            .find_map(|class| method_named(access, class, method_name))
        {
            return call(None, overloads(access, member, receiver_or_named));
        }
        // A qualified extension call may lack a member resolution, including
        // while the argument list is still incomplete.
        if !java && let Some(receiver) = receiver {
            let mut candidates = Vec::new();
            extensions(access, receiver, method_name, &mut candidates);
            let resolved = candidates.iter().copied().find(|id| {
                let params = value_parameters(db, access.view, *id);
                let mut checker = vlie_infer::SubtypeChecker::new(db, access.view);
                let vlie_salsa::DeclOrigin::Source(source) = id.owner.origin(db) else {
                    return false;
                };
                let Some(source) = db.lookup_file(source) else {
                    return false;
                };
                let imports = vlie_resolve::file_import_map(db, source);
                params.len() == args.len()
                    && params.iter().zip(args.iter()).all(|((_, ty), &arg)| {
                        let ty = vlie_infer::resolve_type_ref_with_owner(db, &imports, ty, None);
                        !ty.has_error(db)
                            && inference.expr_types.get(arg).is_some_and(|actual| {
                                !actual.has_error(db) && checker.is_subtype(actual, ty)
                            })
                    })
            });
            return call(resolved, candidates);
        }
        return None;
    }
    None
}

fn applied<'db>(db: &'db dyn Db, class: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: args.into(),
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    )
}

fn is_constructor<'db>(access: &Access<'db>, member: MemberId<'db>) -> bool {
    type_decl(access.db, access.view, member.owner)
        .member(access.db, member.index)
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
}

/// The class around an unqualified call that inherits `member` from a
/// supertype, whose type arguments the member's signature takes.
fn implicit_receiver<'db>(access: &Access<'db>, member: MemberId<'db>) -> Option<Type<'db>> {
    let db = access.db;
    let class = access.classes.iter().copied().find(|&id| {
        id == member.owner || all_supertypes(db, access.view, id).contains(&member.owner)
    })?;
    if class == member.owner {
        return None;
    }
    let params = vlie_hir::class_type_params(db, access.view, class);
    let args = (0..params.len())
        .map(|index| {
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: class,
                    index: index as u16,
                },
                vlie_types::Nullability::NotNull,
            ))
        })
        .collect();
    Some(applied(db, class, args))
}

/// An accessible method `name` of `class` or of one of its supertypes.
fn method_named<'db>(
    access: &Access<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<MemberId<'db>> {
    let db = access.db;
    let view = access.view;
    std::iter::once(class)
        .chain(all_supertypes(db, view, class))
        .find_map(|owner| {
            let decl = type_decl(db, view, owner);
            decl.members_by_name(db, &vlie_def::Name::new(name))
                .iter()
                .find(|m| {
                    matches!(m.kind, MemberDeclKind::Method { .. })
                        && access.member(class, owner, m)
                        // A facade's extensions are matched by receiver.
                        && !(decl.is_kotlin_file_facade(db)
                            && extension_type(db, MemberId::new(owner, m.member_index)).is_some())
                })
                .map(|m| MemberId::new(owner, m.member_index))
        })
}

/// A Kotlin constructor call can carry just its constructed type. Only
/// identify a specific constructor when the argument count is unambiguous.
pub(crate) fn call_member<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    inference: &vlie_hir::InferenceResult<'db>,
    expr: vlie_hir::ExprId<'db>,
    data: &vlie_hir::Expr<'db>,
) -> Option<MemberId<'db>> {
    if let Some(resolved) = inference
        .call_resolutions
        .get(expr)
        .or_else(|| inference.constructor_resolution(expr))
    {
        return match resolved.kind {
            DefKind::Function(m) | DefKind::Constructor(m) => Some(m),
            _ => None,
        };
    }
    let vlie_hir::Expr::Call {
        method_name,
        receiver: None,
        args,
        ..
    } = data
    else {
        return None;
    };
    if file.language(db) == Language::Java {
        return None;
    }
    let owner = class_of(db, inference.expr_types.get(expr)?)?;
    if owner.fqn(db).class_path.last()? != method_name {
        return None;
    }
    let decl = type_decl(db, crate::navigation::view_of(db, file), owner);
    let members = decl.members(db);
    let mut matching = members.iter().filter(|m| {
        matches!(m.kind, MemberDeclKind::Constructor { .. })
            && decl.member_param_count(db, m.member_index) == Some(args.len())
    });
    let member = matching.next()?;
    matching
        .next()
        .is_none()
        .then(|| MemberId::new(owner, member.member_index))
}

/// The type inference gave the `new` expression at `range`.
fn created_type<'db>(db: &'db dyn Db, file: SourceFile, range: TextRange) -> Option<Type<'db>> {
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let Some((_, &expr)) = body
            .source_map
            .expr_map
            .iter()
            .find(|(p, _)| p.range == range)
        else {
            continue;
        };
        if !matches!(body.body.exprs[expr], vlie_hir::Expr::New { .. }) {
            return None;
        }
        let inference = vlie_infer::inference(db, func);
        return inference.expr_types.get(expr);
    }
    None
}

/// The constructors `owner` declares.
fn constructors<'db>(access: &Access<'db>, owner: TypeId<'db>) -> Vec<MemberId<'db>> {
    let db = access.db;
    type_decl(db, access.view, owner)
        .members(db)
        .iter()
        .filter(|m| {
            matches!(m.kind, MemberDeclKind::Constructor { .. }) && access.member(owner, owner, m)
        })
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

fn overloads<'db>(
    access: &Access<'db>,
    member: MemberId<'db>,
    receiver: Option<Type<'db>>,
) -> Vec<MemberId<'db>> {
    let db = access.db;
    let view = access.view;
    let decl = type_decl(db, view, member.owner);
    let Some(target) = decl.member(db, member.index) else {
        return vec![member];
    };
    if matches!(target.kind, MemberDeclKind::Constructor { .. }) {
        return constructors(access, member.owner);
    }
    let receiver_id = receiver.and_then(|ty| class_of(db, ty));
    let root = receiver_id
        .or_else(|| {
            access.classes.iter().copied().find(|&id| {
                id == member.owner || all_supertypes(db, view, id).contains(&member.owner)
            })
        })
        .unwrap_or(member.owner);
    let mut out = Vec::new();
    let mut seen = rustc_hash::FxHashSet::default();
    for owner in std::iter::once(root).chain(all_supertypes(db, view, root)) {
        let owner_decl = type_decl(db, view, owner);
        for m in owner_decl.members_by_name(db, &target.name).iter() {
            if !matches!(m.kind, MemberDeclKind::Method { .. }) || !access.member(root, owner, m) {
                continue;
            }
            let id = MemberId::new(owner, m.member_index);
            if owner_decl.is_kotlin_file_facade(db) && extension_type(db, id).is_some() {
                continue;
            }
            // Erase in the receiver's view, after substituting inherited type
            // arguments. An unresolved parameter cannot prove an override.
            if let Some(erased) =
                vlie_infer::erased_parameter_names(db, view, root, owner, m.member_index)
                && !seen.insert(erased)
            {
                continue;
            }
            out.push(id);
        }
    }
    if access.file.language(db) != Language::Java
        && let Some(receiver) = receiver
    {
        // A library extension belongs to a facade the receiver's hierarchy
        // never reaches.
        if decl.is_kotlin_file_facade(db) && decl.kotlin_receiver_type(member.index).is_some() {
            let mut checker = vlie_infer::SubtypeChecker::new(db, view);
            for m in decl.members_by_name(db, &target.name).iter() {
                let id = MemberId::new(member.owner, m.member_index);
                if !out.contains(&id)
                    && (id == member
                        || access.member(id.owner, id.owner, m)
                            && extends(access, id, receiver, &mut checker))
                {
                    out.push(id);
                }
            }
        }
        extensions(access, receiver, target.name.as_str(), &mut out);
    }
    out
}

fn extension_type<'db>(db: &'db dyn Db, id: MemberId<'db>) -> Option<Type<'db>> {
    let (file, receiver, _) = extension_receiver(db, id)?;
    Some(vlie_infer::resolve_type_ref_with_owner(
        db,
        &vlie_resolve::file_import_map(db, file),
        &receiver,
        None,
    ))
}

/// A source extension's file, declared receiver and own type parameters.
fn extension_receiver(db: &dyn Db, id: MemberId<'_>) -> Option<(SourceFile, TypeRef, Vec<String>)> {
    let vlie_salsa::DeclOrigin::Source(source) = id.owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(source)?;
    let tree = vlie_def::queries::item_tree(db, file);
    let vlie_def::Item::Function(function) = tree.items.get(id.index as usize)? else {
        return None;
    };
    let params = function
        .type_params
        .iter()
        .map(|p| p.name.to_string())
        .collect();
    Some((file, function.receiver_type.clone()?, params))
}

/// Whether the extension `id` accepts `receiver`. Each of its own type
/// parameters in the declared receiver stands for any type.
fn extends<'db>(
    access: &Access<'db>,
    id: MemberId<'db>,
    receiver: Type<'db>,
    checker: &mut vlie_infer::SubtypeChecker<'db>,
) -> bool {
    let db = access.db;
    let (file, declared, params) = match extension_receiver(db, id) {
        Some(source) => source,
        None => {
            let decl = type_decl(db, access.view, id.owner);
            let Some(declared) = decl.kotlin_receiver_type(id.index) else {
                return false;
            };
            let params = vlie_infer::method_type_param_names(db, access.view, id.owner, id.index);
            (access.file, declared, params.unwrap_or_default())
        }
    };
    if is_parameter(&declared, &params) {
        return true;
    }
    let expected = vlie_infer::resolve_type_ref_with_owner(
        db,
        &vlie_resolve::file_import_map(db, file),
        &any_arguments(declared, &params),
        None,
    );
    !expected.has_error(db) && checker.is_subtype(receiver, expected)
}

fn is_parameter(ty: &TypeRef, params: &[String]) -> bool {
    match ty {
        TypeRef::Named {
            name, type_args, ..
        } => type_args.is_empty() && params.iter().any(|p| p == name.as_str()),
        TypeRef::TypeVariable { .. } => true,
        _ => false,
    }
}

/// `ty` with each type argument that names one of `params` as a wildcard.
fn any_arguments(mut ty: TypeRef, params: &[String]) -> TypeRef {
    if let TypeRef::Named { type_args, .. } = &mut ty {
        for argument in type_args.iter_mut() {
            *argument = if is_parameter(argument, params) {
                TypeRef::Wildcard { bound: None }
            } else {
                any_arguments(argument.clone(), params)
            };
        }
    }
    ty
}

/// Probe only the current package and packages imported at the call site.
fn extensions<'db>(
    access: &Access<'db>,
    receiver: Type<'db>,
    name: &str,
    out: &mut Vec<MemberId<'db>>,
) {
    let db = access.db;
    let file = access.file;
    let tree = vlie_def::queries::item_tree(db, file);
    let mut lookups = vec![(crate::navigation::file_package(db, file).to_string(), name)];
    for import in &tree.imports {
        let (package, declared) = match import {
            vlie_def::ImportItem::Named { path, alias, .. } => {
                let Some((declared, package)) = path.split_last() else {
                    continue;
                };
                if alias.as_ref().unwrap_or(declared).as_str() != name {
                    continue;
                }
                (package, declared.as_str())
            }
            vlie_def::ImportItem::Star { path, .. } => (path.as_ref(), name),
            _ => continue,
        };
        lookups.push((
            package
                .iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join("."),
            declared,
        ));
    }
    let mut checker = vlie_infer::SubtypeChecker::new(db, access.view);
    let from = file.file_id(db);
    for (package, declared) in lookups {
        for candidate in vlie_def::source_package_members(db, from, &package, declared)
            .into_iter()
            .filter(|m| m.is_extension && m.is_function)
        {
            let id = MemberId::new(candidate.facade, candidate.item_index);
            if out.contains(&id) {
                continue;
            }
            let decl = type_decl(db, access.view, id.owner);
            if let Some(method) = decl.member(db, id.index)
                && access.member(id.owner, id.owner, &method)
                && !receiver.has_error(db)
                && extends(access, id, receiver, &mut checker)
            {
                out.push(id);
            }
        }
    }
}

/// The parameters a call passes arguments to. A Kotlin caller reads a
/// compiled Kotlin function's from its metadata, which lists neither the
/// extension receiver nor the continuation the JVM signature takes.
fn value_parameters<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Vec<(Option<String>, TypeRef)> {
    if view.source_view() == vlie_def::SourceView::Declared
        && matches!(member.owner.origin(db), vlie_salsa::DeclOrigin::Bytecode)
    {
        let decl = type_decl(db, view, member.owner);
        if let Some(types) = decl.kotlin_value_parameters(member.index)
            && let Some(names) = decl.kotlin_value_parameter_names(member.index)
        {
            return names.into_iter().map(Some).zip(types).collect();
        }
    }
    parameters(db, view, member)
}

fn signature<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
    arguments: &TypeArguments,
) -> Signature {
    let decl = type_decl(db, view, member.owner);
    let found = decl.member(db, member.index);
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
    let mut signature = render_signature(
        &name,
        &value_parameters(db, view, member),
        kotlin,
        arguments,
    );
    signature.variadic = decl.member(db, member.index).is_some_and(|m| {
        m.modifiers.contains(vlie_def::Modifiers::VARARG)
            || match &m.kind {
                MemberDeclKind::Method { params, .. }
                | MemberDeclKind::Constructor { params, .. } => params.iter().any(|p| p.is_vararg),
                _ => false,
            }
    });
    signature.documentation =
        crate::hover::source_documentation(db, &symbol).map(|doc| doc.to_string());
    signature
}

fn render_signature(
    name: &str,
    params: &[(Option<String>, TypeRef)],
    kotlin: bool,
    arguments: &TypeArguments,
) -> Signature {
    let mut label = format!("{name}(");
    let mut places = Vec::new();
    let mut variadic = false;
    for (i, (param_name, ty)) in params.iter().enumerate() {
        if i > 0 {
            label.push_str(", ");
        }
        let ty = instantiated_text(ty, kotlin, arguments);
        let text = declaration_text(param_name.as_deref(), ty, kotlin);
        let start = label.len() as u32;
        label.push_str(&text);
        places.push((start, label.len() as u32));
        variadic |= text.contains("...") || text.starts_with("vararg ");
    }
    label.push(')');
    Signature {
        label,
        parameters: places,
        variadic,
        documentation: None,
    }
}

#[cfg(test)]
mod instantiate_tests;
#[cfg(test)]
mod tests;
