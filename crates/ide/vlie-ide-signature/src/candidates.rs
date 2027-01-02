// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The functions and constructors a call can mean, once the bodies around it
//! are inferred.

use std::sync::Arc;

use rowan::{NodeOrToken, TextRange};
use vlie_core::Language;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::{
    Body, BodyWithSourceMap, DefKind, Expr, ExprId, FunctionLoc, InferenceResult, MemberId,
};
use vlie_item_tree::{LastArgument, TypeRef, map_kotlin_arguments};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_ide_declaration_rendering::render::array_element;
use vlie_ide_symbol_queries::access::Access;
use vlie_ide_symbol_queries::callables::call_member;
use vlie_ide_symbol_queries::implementation::{all_supertypes, class_of};
use vlie_ide_symbol_queries::navigation::type_decl;

use super::instantiate::Instantiation;
use super::members::{member, members, members_named};
use super::top_level::{extensions_in_scope, functions_in_scope, functions_of_package};
use super::{call_parameters, declared_parameters, declared_type_of};
use vlie_ide_symbol_queries::type_text::declared_type;

/// What a call means.
pub enum Call<'db> {
    /// A call to an explicitly declared member.
    Members(MemberCall<'db>),
    /// A Kotlin class's implicit default constructor.
    DefaultConstructor(TypeId<'db>),
}

/// A member call and its alternatives in scope.
pub struct MemberCall<'db> {
    /// The method or constructor it is resolved to.
    pub resolved: Option<MemberId<'db>>,
    /// Every one it could be.
    pub overloads: Vec<MemberId<'db>>,
    /// The body that writes the call, and the call in it.
    pub site: (FunctionLoc<'db>, ExprId<'db>),
    /// What it says about their type parameters.
    pub(super) instantiation: Instantiation<'db>,
}

/// A lowered call and the body that writes it.
pub(super) struct CallExpr<'db> {
    pub(super) func: FunctionLoc<'db>,
    pub(super) body: Arc<BodyWithSourceMap<'db>>,
    pub(super) inference: Arc<InferenceResult<'db>>,
    pub(super) expr: ExprId<'db>,
    /// Whether it is written `x?.f()`.
    safe: bool,
}

/// The call whose source is exactly `range`.
pub(super) fn call_expr<'db>(access: &Access<'db>, range: TextRange) -> Option<CallExpr<'db>> {
    let db = access.db;
    let file = access.file;
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    if !root.text_range().contains_range(range) {
        return None;
    }
    let node = match root.covering_element(range) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent()?,
    };
    vlie_ide_symbol_queries::cursor_scope::bodies_around(db, file, &node)
        .into_iter()
        .find_map(|func| {
            let body = vlie_hir_queries::function_body(db, func);
            let body_base = vlie_hir_queries::body_base_offset(db, func);
            let (_, &expr) = body
                .source_map
                .expr_sources()
                .find(|(p, _)| p.file_range(body_base) == range)?;
            // `a?.f()` wraps the call it makes.
            let (expr, safe) = match body.body.exprs[expr] {
                Expr::SafeCall { call, .. } => (call, true),
                _ => (expr, false),
            };
            Some(CallExpr {
                func,
                body,
                inference: vlie_inference_bodies::inference(db, func),
                expr,
                safe,
            })
        })
}

/// The method or constructor at the call site and the alternatives in scope.
pub fn call_resolution<'db>(access: &Access<'db>, range: TextRange) -> Option<Call<'db>> {
    let db = access.db;
    let CallExpr {
        func,
        body,
        inference,
        expr,
        safe,
    } = call_expr(access, range)?;
    // `r.callback(1)` calls the value of a Java getter's property, and
    // the getter it resolves to doesn't take the arguments (REQ-9917).
    if inference.calls_java_property(expr) {
        return None;
    }
    let classes = classes_around(access, func);
    let data = &body.body.exprs[expr];
    let resolved = call_member(&inference, expr);
    let mut instantiation = Instantiation {
        call: Some((access.file, expr)),
        inference: Some(inference.clone()),
        ..Instantiation::default()
    };
    match data {
        Expr::Call {
            receiver,
            method_name,
            type_args,
            args,
            arg_names,
            ..
        } => {
            instantiation.written = type_args.clone();
            if let Some(DefKind::Type(owner)) =
                inference.path_resolutions.get(expr).map(|def| def.kind)
            {
                return Some(Call::DefaultConstructor(owner));
            }
            // Constructor signatures use the created type for class arguments.
            let created = inference.expr_types.get(expr);
            let constructor =
                inference
                    .constructor_resolution(expr)
                    .and_then(|def| match def.kind {
                        DefKind::Constructor(member) => Some(member.owner),
                        _ => None,
                    });
            // An unfinished bare Kotlin constructor call can still list overloads.
            let constructor = constructor.or_else(|| {
                if resolved.is_some() || !access.file.language(db).is_kotlin() || receiver.is_some()
                {
                    return None;
                }
                let owner = class_of(db, created?)?;
                (owner.fqn_ref(db).class_path.last() == Some(method_name)).then_some(owner)
            });
            if let Some(owner) = constructor {
                instantiation.receiver = created;
                return Some(Call::Members(MemberCall {
                    resolved,
                    overloads: constructors(access, owner),
                    site: (func, expr),
                    instantiation,
                }));
            }
            let site = CallSite {
                access,
                classes: &classes,
                body: &body.body,
                inference: &inference,
                func,
                expr,
                receiver: *receiver,
                safe,
                name: method_name,
                args,
                arg_names,
                trailing_lambda: body.source_map.has_trailing_lambda(&expr),
            };
            return Some(site.call(resolved, instantiation));
        }
        // A creation inference couldn't resolve, such as one still being
        // typed, lists the created class's constructors.
        Expr::New { type_args, .. } | Expr::NewAnonymous { type_args, .. } => {
            instantiation.written = type_args.clone();
            let mut created = inference.expr_types.get(expr)?;
            if matches!(data, Expr::NewAnonymous { .. }) {
                created = vlie_inference_bodies::parameterized_supertypes(db, access.view, created)
                    .first()
                    .copied()?;
            }
            instantiation.receiver = Some(created);
        }
        // Such as a Kotlin `this(...)` delegation.
        _ => instantiation.receiver = inference.expr_types.get(expr),
    }
    let overloads = match resolved {
        Some(member) => overloads(access, &classes, member, None),
        None => {
            let TypeKind::Applied { base, .. } = instantiation.receiver?.kind(db) else {
                return None;
            };
            constructors(access, *base)
        }
    };
    Some(Call::Members(MemberCall {
        resolved,
        overloads,
        site: (func, expr),
        instantiation,
    }))
}

/// The class that the Kotlin annotation `annotation` names, read where it is
/// written. No body has an expression for the annotation itself.
pub(super) fn annotation_class<'db>(
    access: &Access<'db>,
    annotation: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let (db, file) = (access.db, access.file);
    let names = annotation_names(annotation);
    let enclosing = vlie_ide_symbol_queries::navigation::enclosing_class_path(names.first()?);
    let kind = SyntaxKind::KT_ANNOTATION_ENTRY;
    match vlie_ide_symbol_queries::navigation::qualified_symbol(db, file, kind, &names, &enclosing)?
    {
        DefKind::Type(class) => Some(class),
        DefKind::TypeAlias(alias) => {
            vlie_ide_symbol_queries::navigation::alias_class(db, file, alias)
        }
        _ => None,
    }
}

/// The names of the qualified name the Kotlin annotation `annotation` writes,
/// without its use-site target.
fn annotation_names(annotation: &SyntaxNode) -> Vec<SyntaxToken> {
    let names = vlie_ide_symbol_queries::navigation::annotation_name(annotation);
    if !names.is_empty() {
        return names;
    }
    // A type's annotation has its names as tokens of its own.
    annotation
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| token.kind() == SyntaxKind::IDENT)
        .collect()
}

/// The classes around a call in `func`, innermost first, those that bodies
/// declare included.
pub(super) fn classes_around<'db>(
    access: &Access<'db>,
    func: FunctionLoc<'db>,
) -> Vec<TypeId<'db>> {
    let db = access.db;
    let mut classes: Vec<TypeId<'db>> = std::iter::successors(Some(func), |&func| {
        let outer = func.parent(db);
        (outer != func).then_some(outer)
    })
    .map_while(|func| vlie_hir_queries::inner_class_type_id(db, func))
    .collect();
    classes.extend(&access.classes);
    classes
}

/// The class a Kotlin call of `name`, written on the names `qualifier`, would
/// construct.
pub(super) fn constructed<'db>(
    access: &Access<'db>,
    qualifier: &[&str],
    name: &str,
) -> Option<TypeId<'db>> {
    let db = access.db;
    let path: Vec<smol_str::SmolStr> = access
        .classes
        .first()
        .map(|class| class.fqn(db).class_path.to_vec())
        .unwrap_or_default();
    vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
        db,
        &vlie_name_resolution::file_import_map(db, access.file),
        &TypeRef::named(
            qualifier
                .iter()
                .map(|&name| vlie_item_tree::Name::new(name))
                .collect::<Box<[_]>>(),
            vlie_item_tree::Name::new(name),
        ),
        &path,
    )
}

/// The constructors `owner` declares that the call reaches.
pub(super) fn constructors<'db>(access: &Access<'db>, owner: TypeId<'db>) -> Vec<MemberId<'db>> {
    members(access.db, access.view, owner)
        .iter()
        .filter(|m| {
            matches!(m.kind, MemberDeclKind::Constructor { .. }) && access.member(owner, owner, m)
        })
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

/// A method call as the functions it can mean are looked up for it.
struct CallSite<'a, 'db> {
    access: &'a Access<'db>,
    /// The classes around the call, innermost first.
    classes: &'a [TypeId<'db>],
    body: &'a Body<'db>,
    inference: &'a InferenceResult<'db>,
    /// The function whose body the call is in.
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
    /// What the call is written on.
    receiver: Option<ExprId<'db>>,
    /// Whether it is written `x?.f()`.
    safe: bool,
    /// The name it writes, which an import alias can make another than the
    /// callee's own.
    name: &'a str,
    args: &'a [ExprId<'db>],
    /// The name each of `args` gives.
    arg_names: &'a [Option<smol_str::SmolStr>],
    /// Whether the last of `args` is a lambda after the parentheses.
    trailing_lambda: bool,
}

impl<'db> CallSite<'_, 'db> {
    /// The overloads of the call, `resolved` the one inference chose.
    fn call(&self, resolved: Option<MemberId<'db>>, mut told: Instantiation<'db>) -> Call<'db> {
        let access = self.access;
        let db = access.db;
        let kotlin = access.file.language(db) != Language::Java;
        if let Some(class) = self.delegated().filter(|_| resolved.is_none()) {
            told.receiver = Some(class);
            return Call::Members(MemberCall {
                resolved,
                overloads: class_of(db, class)
                    .map_or_else(Vec::new, |class| constructors(access, class)),
                site: (self.func, self.expr),
                instantiation: told,
            });
        }
        // The name of a class with a companion object is the companion.
        let named = self.receiver.and_then(|id| self.inference.named_type(id));
        let companion = named
            .filter(|_| kotlin)
            .and_then(|class| vlie_declaration_index::companion_type_id_in(db, access.view, class));
        let value = match companion {
            Some(companion) => Some(applied(db, companion)),
            None => self.value(),
        };
        // Any other type's name takes its static methods only.
        let named = named.filter(|&class| {
            companion.is_none()
                && !(kotlin
                    && matches!(
                        type_decl(db, access.view, class).kind(db),
                        DeclKind::Object | DeclKind::CompanionObject
                    ))
        });
        let receiver = match named {
            Some(class) => Some(applied(db, class)),
            None => value,
        };
        // To Kotlin a file's facade is no class: its members are the
        // package's.
        let top_level = |m: MemberId<'db>| {
            kotlin && type_decl(db, access.view, m.owner).is_kotlin_file_facade(db)
        };
        let mut overloads = match resolved.filter(|&m| !top_level(m)) {
            Some(member) => overloads(access, self.classes, member, receiver),
            None => self.methods(receiver, kotlin),
        };
        if named.is_some() {
            // A nested class's constructor is called through the outer one.
            overloads.retain(|&m| is_static(access, m) || is_constructor(access, m));
        }
        if kotlin && !resolved.is_some_and(|m| is_constructor(access, m)) {
            self.add_top_level(value, &mut overloads, &mut told);
            // A call on an implicit receiver has a callee the lookup misses.
            // On a value the lookup knows which extensions take it, where
            // inference gives a call with an error the closest one.
            if value.is_none_or(|ty| ty.has_error(db))
                && let Some(member) = resolved.filter(|&m| top_level(m))
                && !overloads.contains(&member)
            {
                overloads.insert(0, member);
            }
        }
        // A Kotlin constructor call that doesn't resolve yet, such as one
        // missing arguments, is a call of the class of its name, which a
        // package or an outer class can qualify.
        if kotlin
            && resolved.is_none()
            && overloads.is_empty()
            && let Some(qualifier) = self.qualifier()
        {
            overloads = constructed(access, &qualifier, self.name)
                .map_or_else(Vec::new, |class| constructors(access, class));
        }
        told.receiver =
            value.or_else(|| implicit_receiver(access, self.classes, *overloads.first()?));
        Call::Members(MemberCall {
            resolved: resolved.or_else(|| self.closest(&overloads).filter(|_| kotlin)),
            overloads,
            site: (self.func, self.expr),
            instantiation: told,
        })
    }

    /// The type whose constructor a Java `this(...)` or `super(...)` calls.
    fn delegated(&self) -> Option<Type<'db>> {
        let (db, view) = (self.access.db, self.access.view);
        if self.access.file.language(db) != Language::Java || self.receiver.is_some() {
            return None;
        }
        let class = declared_type(db, view, *self.classes.first()?);
        match self.name {
            "this" => Some(class),
            "super" => vlie_inference_bodies::parameterized_supertypes(db, view, class)
                .iter()
                .copied()
                .find(|&ty| {
                    class_of(db, ty).is_some_and(|class| {
                        type_decl(db, view, class).kind(db) != DeclKind::Interface
                    })
                }),
            _ => None,
        }
    }

    /// The names of the package or the class the call is written on, none
    /// for a call without a receiver, or `None` for a call on a value.
    fn qualifier(&self) -> Option<Vec<&str>> {
        let Some(receiver) = self.receiver else {
            return Some(Vec::new());
        };
        let on_value = self.inference.named_type(receiver).is_none()
            && self.value().is_some_and(|ty| !ty.has_error(self.access.db));
        if on_value {
            return None;
        }
        dotted_name(self.body, receiver)
    }

    /// The type of the value the call is made on.
    fn value(&self) -> Option<Type<'db>> {
        let ty = self.inference.expr_types.get(self.receiver?)?;
        // `x?.f()` calls `f` on the value `x` has where it isn't null.
        Some(if self.safe {
            let db = self.access.db;
            Type::new(db, ty.kind(db).clone(), Nullability::NotNull)
        } else {
            ty
        })
    }

    /// The methods of the call's name, for one inference resolves to none, as
    /// while its arguments are still being typed: those of the receiver's
    /// class, or without a receiver of the classes around the call. In Java
    /// the innermost class with a method of the name hides the others.
    fn methods(&self, receiver: Option<Type<'db>>, kotlin: bool) -> Vec<MemberId<'db>> {
        let access = self.access;
        let classes = match self.receiver {
            Some(_) => (receiver.and_then(|ty| receiver_class(access, ty)))
                .into_iter()
                .collect(),
            None => self.classes.to_vec(),
        };
        let mut out = Vec::new();
        for class in classes {
            methods(access, class, self.name, &mut out);
            if !kotlin && !out.is_empty() {
                break;
            }
        }
        out
    }

    /// Add the top-level Kotlin functions the call can mean and the
    /// extensions that classes in scope declare: without a receiver the
    /// functions in scope, on a value the extensions in scope that take it,
    /// and on a name that is neither a value nor a class the functions of the
    /// package it spells.
    fn add_top_level(
        &self,
        value: Option<Type<'db>>,
        out: &mut Vec<MemberId<'db>>,
        told: &mut Instantiation<'db>,
    ) {
        let (access, name) = (self.access, self.name);
        let db = access.db;
        let Some(receiver) = self.receiver else {
            out.extend(functions_in_scope(access, name));
            return;
        };
        let Some(value) = value.filter(|ty| !ty.has_error(db)) else {
            if let Some(package) = dotted_name(self.body, receiver) {
                out.extend(functions_of_package(access, &package.join("."), name));
            }
            return;
        };
        add_extensions(access, (self.func, self.expr), value, name, out, told);
    }

    /// The first of `candidates` whose parameters take the call's arguments.
    fn closest(&self, candidates: &[MemberId<'db>]) -> Option<MemberId<'db>> {
        let access = self.access;
        let last_argument = if self.trailing_lambda {
            LastArgument::ToLastParameter
        } else {
            LastArgument::InOrder
        };
        candidates.iter().copied().find(|&id| {
            let (_, params) = call_parameters(access.db, access.view, id, true);
            let declared = declared_parameters(access, Some(self.func), id, &params);
            let mapping =
                map_kotlin_arguments(&declared, self.args.len(), self.arg_names, last_argument);
            mapping.is_ok_and(|mapping| {
                mapping.into_iter().enumerate().all(|(index, slot)| {
                    let ty = &params[slot.index()].1;
                    self.passes(
                        index,
                        if slot.is_vararg() {
                            array_element(ty)
                        } else {
                            ty
                        },
                        id,
                    )
                })
            })
        })
    }

    /// Whether the argument at `index` is known to be of the type `written`,
    /// one that the declaration of `member` gives a parameter. An array given
    /// to a parameter that takes any number of values isn't one of them.
    fn passes(&self, index: usize, written: &TypeRef, member: MemberId<'db>) -> bool {
        let (access, db) = (self.access, self.access.db);
        let ty = declared_type_of(access, member, written);
        !ty.has_error(db)
            && self
                .inference
                .expr_types
                .get(self.args[index])
                .is_some_and(|actual| {
                    !actual.has_error(db)
                        && vlie_inference_bodies::SubtypeChecker::new(db, access.view)
                            .is_subtype(actual, ty)
                })
    }
}

/// Add the extensions named `name` that the call at `site` can make on a
/// value of type `value`.
fn add_extensions<'db>(
    access: &Access<'db>,
    (func, expr): (FunctionLoc<'db>, ExprId<'db>),
    value: Type<'db>,
    name: &str,
    out: &mut Vec<MemberId<'db>>,
    told: &mut Instantiation<'db>,
) {
    let top_level = extensions_in_scope(access, value, name);
    for extension in
        vlie_inference_bodies::extension_overloads(access.db, func, expr, name, value, top_level)
    {
        if !out.contains(&extension.member) {
            out.push(extension.member);
        }
        told.extensions
            .push((extension.member, extension.receiver_type_args));
    }
}

/// The `invoke` functions that `call`, which writes no `invoke`, of a value of
/// type `value` can mean, or `None` where the value has none. Kotlin calls
/// only an operator that way.
pub(super) fn invoke_call<'db>(
    access: &Access<'db>,
    call: &CallExpr<'db>,
    value: Type<'db>,
) -> Option<MemberCall<'db>> {
    const INVOKE: &str = "invoke";
    let site = (call.func, call.expr);
    let mut told = Instantiation {
        receiver: Some(value),
        call: Some((access.file, call.expr)),
        inference: Some(call.inference.clone()),
        ..Instantiation::default()
    };
    let mut overloads = Vec::new();
    if let Some(class) = receiver_class(access, value) {
        methods(access, class, INVOKE, &mut overloads);
    }
    if !value.has_error(access.db) {
        add_extensions(access, site, value, INVOKE, &mut overloads, &mut told);
    }
    let operators = vlie_inference_bodies::operator_functions(access.db, call.func, &overloads);
    let mut operators = operators.into_iter();
    overloads.retain(|_| operators.next().unwrap_or(false));
    let resolved = call
        .inference
        .operator_resolutions_of(call.expr)
        .find_map(|def| match def.kind {
            DefKind::Function(member) if overloads.contains(&member) => Some(member),
            _ => None,
        });
    (!overloads.is_empty()).then_some(MemberCall {
        resolved,
        overloads,
        site,
        instantiation: told,
    })
}

/// A value of `class`, with no type arguments.
pub(super) fn applied<'db>(db: &'db dyn Db, class: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The class whose members a value of type `ty` has. An array has those of
/// the array class, not of its element.
fn receiver_class<'db>(access: &Access<'db>, ty: Type<'db>) -> Option<TypeId<'db>> {
    let db = access.db;
    if !matches!(ty.kind(db), TypeKind::Array(_)) {
        return class_of(db, ty);
    }
    let (package, name) = if access.file.language(db) == Language::Java {
        ("java.lang", "Object")
    } else {
        ("kotlin", "Array")
    };
    vlie_declaration_index::resolve_type_id_from(db, access.file.file_id(db), package, name)
}

fn is_static<'db>(access: &Access<'db>, id: MemberId<'db>) -> bool {
    member(access.db, access.view, id)
        .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC))
}

fn is_constructor<'db>(access: &Access<'db>, id: MemberId<'db>) -> bool {
    member(access.db, access.view, id)
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
}

/// The class of `classes`, those around a call, that has or inherits the
/// members of `owner`.
pub(super) fn inheriting<'db>(
    access: &Access<'db>,
    classes: &[TypeId<'db>],
    owner: TypeId<'db>,
) -> Option<TypeId<'db>> {
    classes.iter().copied().find(|&class| {
        class == owner || all_supertypes(access.db, access.view, class).contains(&owner)
    })
}

/// The overloads of `resolved`, a member of a class: the constructors of its
/// class, or the methods of its name in the class of `receiver`, or without
/// one in the class around the call that has it.
fn overloads<'db>(
    access: &Access<'db>,
    classes: &[TypeId<'db>],
    resolved: MemberId<'db>,
    receiver: Option<Type<'db>>,
) -> Vec<MemberId<'db>> {
    if is_constructor(access, resolved) {
        return constructors(access, resolved.owner);
    }
    let Some(target) = member(access.db, access.view, resolved) else {
        return vec![resolved];
    };
    let root = receiver
        .and_then(|ty| receiver_class(access, ty))
        .or_else(|| inheriting(access, classes, resolved.owner))
        .unwrap_or(resolved.owner);
    let mut out = Vec::new();
    methods(access, root, target.name.as_str(), &mut out);
    // In Kotlin an inner class does not shadow outer enclosing classes'
    // overloads on an unqualified call (unlike Java JLS 15.12.1), whereas a
    // non-inner nested class has no implicit outer receiver.
    if receiver.is_none() && access.file.language(access.db) != Language::Java {
        let mut seen: rustc_hash::FxHashSet<MemberId<'db>> = out.iter().copied().collect();
        for &class in classes {
            if class != root {
                let mut extra = Vec::new();
                methods(access, class, target.name.as_str(), &mut extra);
                for id in extra {
                    if seen.insert(id) {
                        out.push(id);
                    }
                }
            }
            let decl = type_decl(access.db, access.view, class);
            let captures_outer = decl
                .modifiers(access.db)
                .contains(vlie_item_tree::Modifiers::INNER)
                || vlie_ide_symbol_queries::access::is_body_class(access.db, class);
            if !captures_outer {
                break;
            }
        }
    }
    out
}

/// The class around an unqualified call that inherits `member` from a
/// supertype, whose type arguments the member's signature takes.
fn implicit_receiver<'db>(
    access: &Access<'db>,
    classes: &[TypeId<'db>],
    member: MemberId<'db>,
) -> Option<Type<'db>> {
    let class = inheriting(access, classes, member.owner)?;
    (class != member.owner).then(|| declared_type(access.db, access.view, class))
}

/// The names of the dotted name `expr` spells, `a` and `b` for a call
/// `a.b.f()`, or `None` for any other expression.
pub(super) fn dotted_name<'a, 'db>(body: &'a Body<'db>, expr: ExprId<'db>) -> Option<Vec<&'a str>> {
    let mut segments: Vec<&str> = Vec::new();
    let mut at = expr;
    loop {
        match &body.exprs[at] {
            Expr::Path(path) => {
                segments.extend(path.segments.iter().rev().map(smol_str::SmolStr::as_str));
                break;
            }
            Expr::FieldAccess { receiver, name } => {
                segments.push(name.as_str());
                at = *receiver;
            }
            _ => return None,
        }
    }
    segments.reverse();
    Some(segments)
}

/// Add the accessible methods named `name` of the class `root` and its
/// supertypes, the closest of those that override each other.
fn methods<'db>(access: &Access<'db>, root: TypeId<'db>, name: &str, out: &mut Vec<MemberId<'db>>) {
    let (db, view) = (access.db, access.view);
    let name = vlie_item_tree::Name::new(name);
    let mut seen = rustc_hash::FxHashSet::default();
    for owner in std::iter::once(root).chain(all_supertypes(db, view, root)) {
        for m in members_named(db, view, owner, &name) {
            if !matches!(m.kind, MemberDeclKind::Method { .. }) || !access.member(root, owner, &m) {
                continue;
            }
            // Erase in the receiver's view, after substituting inherited type
            // arguments. An unresolved parameter cannot prove an override.
            if let Some(erased) =
                vlie_inference_bodies::erased_parameter_names(db, view, root, owner, m.member_index)
                && !seen.insert(erased)
            {
                continue;
            }
            out.push(MemberId::new(owner, m.member_index));
        }
    }
}
