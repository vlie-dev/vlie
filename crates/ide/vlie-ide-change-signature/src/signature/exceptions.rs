// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked exceptions (JLS 11.2): what a changed `throws` clause and the
//! evaluation of a new argument ask of the callers, and what the clause still
//! has to declare for the bodies.

use std::sync::Arc;

use salsa::Database as _;
use smol_str::{SmolStr, format_smolstr};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, Expr, FunctionLoc, MemberId};
use vlie_item_tree::TypeRef;
use vlie_name_resolution::FileImportMap;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::significant_range;
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::*;
use vlie_type_model::{Type, TypeKind};

use super::clash::{ParamSource, ResolvedSignature};
use super::constructors::{calls_this, invoked_constructor, lowered};
use super::default_expr::{ResolvedDefault, exception_name, is_checked_exception};
use super::family::{FamilyMember, member_constructor_item, member_function_item, member_imports};
use crate::implementation::class_of;
use crate::navigation::{is_type_declaration, source_type, symbol_at, symbol_view, type_decl};
use crate::refactor::change_signature::{Refusal, conflicts};

/// Whether the class of `sub` is that of `sup` or extends it. No exception is
/// generic (JLS 8.1.2), so their classes decide.
pub(super) fn extends<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    sub: Type<'db>,
    sup: Type<'db>,
) -> bool {
    class_of(db, sub)
        .zip(class_of(db, sup))
        .is_some_and(|(sub, sup)| {
            sub == sup || crate::implementation::all_supertypes(db, view, sub).contains(&sup)
        })
}

/// The default argument expressions of the parameters that `sig` adds.
pub(super) fn added_defaults<'a, 'db>(
    sig: &'a ResolvedSignature<'db>,
) -> impl Iterator<Item = &'a ResolvedDefault<'db>> {
    sig.params.iter().filter_map(|param| match &param.source {
        ParamSource::Added { default } => default.as_deref(),
        ParamSource::Existing(_) => None,
    })
}

/// The checked exceptions that a call can throw after the change and need not
/// have thrown before: those the `throws` clause adds, and those that
/// evaluating a new argument throws.
pub(super) fn introduced<'db>(
    db: &'db dyn Db,
    sig: &ResolvedSignature<'db>,
) -> Vec<(Type<'db>, SmolStr)> {
    let by_arguments = added_defaults(sig).flat_map(|default| default.thrown_names(db));
    let mut all = sig.added_checked_exceptions.clone();
    all.extend(by_arguments);
    all
}

/// The types in the `throws` clause of `member`, which `file` declares or
/// calls.
pub(super) fn declared_exceptions<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
    file: SourceFile,
) -> Vec<Type<'db>> {
    let written: Vec<TypeRef> = member_function_item(db, member)
        .map(|item| item.throws.to_vec())
        .or_else(|| member_constructor_item(db, member).map(|item| item.throws.to_vec()))
        .or_else(|| {
            type_decl(db, symbol_view(db, file), member.owner)
                .member_throws(db, member.index)
                .map(|throws| throws.to_vec())
        })
        .unwrap_or_default();
    let imports = member_imports(db, member, file);
    written
        .iter()
        .filter_map(|ty| {
            vlie_inference_bodies::resolve_member_type_ref(
                db,
                &imports,
                member.owner,
                member.index,
                ty,
            )
        })
        .collect()
}

/// Whether the `throws` clause of the Java method `own` keeps it from
/// overriding or hiding `above` (JLS 8.4.8.3): it names a checked exception
/// that the one of `above` doesn't, or a type that isn't known. `file`
/// declares `own`.
pub fn throws_more<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    (own, written): (MemberId<'db>, usize),
    above: MemberId<'db>,
    file: SourceFile,
) -> bool {
    let thrown = declared_exceptions(db, own, file);
    let allowed = declared_exceptions(db, above, file);
    thrown.len() != written
        || thrown.into_iter().any(|ty| {
            class_of(db, ty).is_none()
                || is_checked_exception(db, view, ty)
                    && !allowed.iter().any(|&above| extends(db, view, ty, above))
        })
}

/// The constructor that the body `func` of a constructor calls where it
/// writes no `this(...)` or `super(...)` (JLS 8.8.7).
pub(super) fn implicit_super<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<MemberId<'db>> {
    let body = vlie_hir_queries::function_body(db, func);
    let (call, _) = body.body.exprs.iter().find(|(id, expr)| {
        matches!(expr, Expr::Call { receiver: None, method_name, args, .. }
            if method_name == "super" && args.is_empty())
            && body.source_map.expr_source(*id).is_none_or(Option::is_none)
    })?;
    match vlie_inference_bodies::inference(db, func)
        .constructor_resolution(call)?
        .kind
    {
        DefKind::Constructor(member) | DefKind::Function(member) => Some(member),
        _ => None,
    }
}

/// The code of one Java file as exceptions are looked up in it.
struct Thrown<'a, 'db> {
    db: &'db VlieDatabase,
    file: SourceFile,
    view: ClassViewKey<'db>,
    imports: Arc<FileImportMap<'db>>,
    family: &'a [FamilyMember<'db>],
}

/// Where an exception thrown at a place ends up.
enum Handler<'db> {
    /// A `catch` clause takes it.
    Caught,
    /// It leaves each of these methods or constructors, the constructors of
    /// a class for code that runs in every one.
    Leaves(Vec<SyntaxNode>),
    /// It leaves a lambda, whose function type throws these.
    LeavesLambda(Vec<Type<'db>>),
    /// It leaves code that can't declare an exception.
    Unhandled,
}

/// What runs the instance initializers and fields of a class.
enum Initialized {
    /// The creation of the anonymous class, which throws what they throw.
    Creation,
    Constructors(Vec<SyntaxNode>),
    /// Nothing that declares an exception.
    Undeclared,
}

/// What runs `member`, a field or an initializer block (JLS 11.2.3).
fn initialized_by(member: &SyntaxNode) -> Initialized {
    let is_static = member.children_with_tokens().any(|part| {
        part.kind() == STATIC_KW
            || part.into_node().is_some_and(|modifiers| {
                modifiers.kind() == MODIFIER_LIST
                    && modifiers
                        .children_with_tokens()
                        .any(|word| word.kind() == STATIC_KW)
            })
    });
    let Some((body, holder)) = member
        .parent()
        .and_then(|body| Some((body.clone(), body.parent()?)))
        .filter(|_| !is_static)
    else {
        return Initialized::Undeclared;
    };
    match holder.kind() {
        NEW_EXPR => Initialized::Creation,
        CLASS_DECL | ENUM_DECL => Initialized::Constructors(
            body.children()
                .filter(|c| c.kind() == CONSTRUCTOR_DECL && !calls_this(c))
                .collect(),
        ),
        _ => Initialized::Undeclared,
    }
}

impl<'a, 'db> Thrown<'a, 'db> {
    fn new(db: &'db VlieDatabase, file: SourceFile, family: &'a [FamilyMember<'db>]) -> Self {
        let view = symbol_view(db, file);
        Self {
            db,
            file,
            view,
            imports: vlie_name_resolution::file_import_map(db, file),
            family,
        }
    }

    /// The exception classes that `node`, a `catch` or `throws`, names.
    fn caught(&self, node: &SyntaxNode) -> Vec<Type<'db>> {
        let class = node
            .ancestors()
            .find(|n| is_type_declaration(n.kind()))
            .and_then(|class| source_type(self.db, self.file, &class));
        node.children()
            .filter(|c| c.kind() == CLASS_TYPE)
            .map(|c| {
                let written = vlie_item_tree::java_type_ref(&c);
                vlie_inference_bodies::resolve_type_ref_with_owner(
                    self.db,
                    &self.imports,
                    &written,
                    class,
                )
            })
            .filter(|ty| !ty.has_error(self.db))
            .collect()
    }

    fn covered(&self, thrown: Type<'db>, by: &[Type<'db>]) -> bool {
        by.iter().any(|&ty| extends(self.db, self.view, thrown, ty))
    }

    fn related(&self, one: Type<'db>, other: Type<'db>) -> bool {
        extends(self.db, self.view, one, other) || extends(self.db, self.view, other, one)
    }

    /// Where `thrown` goes from `node`.
    fn handler(&self, node: &SyntaxNode, thrown: Type<'db>) -> Handler<'db> {
        // The class initializer creates the constants of an enum.
        if node.kind() == ENUM_CONSTANT {
            return Handler::Unhandled;
        }
        let mut inner = node.clone();
        for outer in node.ancestors().skip(1) {
            match outer.kind() {
                // What a `catch` or `finally` throws leaves the statement.
                TRY_STMT if !matches!(inner.kind(), CATCH_CLAUSE | FINALLY_CLAUSE) => {
                    let caught: Vec<_> = outer
                        .children()
                        .filter(|c| c.kind() == CATCH_CLAUSE)
                        .flat_map(|clause| self.caught(&clause))
                        .collect();
                    if self.covered(thrown, &caught) {
                        return Handler::Caught;
                    }
                }
                LAMBDA_EXPR => {
                    let throws = self.function_throws(&outer);
                    return throws.map_or(Handler::Unhandled, Handler::LeavesLambda);
                }
                INITIALIZER_BLOCK | FIELD_DECL => match initialized_by(&outer) {
                    Initialized::Creation => {}
                    Initialized::Constructors(all) if !all.is_empty() => {
                        return Handler::Leaves(all);
                    }
                    Initialized::Constructors(_) | Initialized::Undeclared => {
                        return Handler::Unhandled;
                    }
                },
                METHOD_DECL | CONSTRUCTOR_DECL => return Handler::Leaves(vec![outer]),
                ENUM_CONSTANT => return Handler::Unhandled,
                _ => {}
            }
            inner = outer;
        }
        Handler::Unhandled
    }

    /// What the method of the functional interface throws that `node`, a
    /// lambda or method reference, implements.
    fn function_throws(&self, node: &SyntaxNode) -> Option<Vec<Type<'db>>> {
        let (func, expr) = lowered(self.db, self.file, node)?;
        let interface =
            vlie_inference_bodies::body_lowering_facts(self.db, func).functional_target(expr)?;
        vlie_inference_bodies::function_type_throws(self.db, func, interface)
    }

    fn type_of(&self, node: &SyntaxNode) -> Option<Type<'db>> {
        let root = vlie_parse_queries::queries::full_cst(self.db, self.file).cst();
        let range = significant_range(&root, node.text_range());
        crate::expression_types::expression_type(self.db, self.file, range)
    }

    /// What `declaration` declares after the change that `sig` makes.
    fn clause(&self, declaration: &SyntaxNode, sig: &ResolvedSignature<'db>) -> Vec<Type<'db>> {
        let changed = sig.throws.as_ref().filter(|_| {
            self.family.iter().any(|member| {
                member.file == self.file
                    && member
                        .cst_node(self.db)
                        .is_some_and(|node| node.text_range() == declaration.text_range())
            })
        });
        match changed {
            Some(changed) => changed.clone(),
            None => declaration
                .children()
                .filter(|c| c.kind() == THROWS_LIST)
                .flat_map(|list| self.caught(&list))
                .collect(),
        }
    }

    /// Whether the code around `node` catches or declares `thrown` after the
    /// change that `sig` makes.
    fn handles(&self, node: &SyntaxNode, thrown: Type<'db>, sig: &ResolvedSignature<'db>) -> bool {
        match self.handler(node, thrown) {
            Handler::Caught => true,
            Handler::Leaves(declarations) => declarations
                .iter()
                .all(|declaration| self.covered(thrown, &self.clause(declaration, sig))),
            Handler::LeavesLambda(throws) => self.covered(thrown, &throws),
            Handler::Unhandled => false,
        }
    }

    /// The checked exceptions that evaluating `node` itself can throw, the
    /// changed function's own left out.
    fn thrown_by(&self, node: &SyntaxNode) -> Vec<Type<'db>> {
        let db = self.db;
        let thrown = match node.kind() {
            THROW_STMT => {
                let value = node.first_child();
                value
                    .and_then(|value| self.type_of(&value))
                    .into_iter()
                    .collect()
            }
            CALL_EXPR | NEW_EXPR => match self.called(node) {
                Some(member) => self.declared(member),
                None => Vec::new(),
            },
            RESOURCE_LIST => node
                .descendants()
                .filter(|n| {
                    n.kind() == DECLARATOR
                        || n.kind() == NAME_EXPR && n.parent().as_ref() == Some(node)
                })
                .filter_map(|n| match n.kind() {
                    DECLARATOR => self.type_of(&n.last_child()?),
                    _ => self.type_of(&n),
                })
                .flat_map(|resource| self.closing(resource))
                .collect(),
            _ => Vec::new(),
        };
        thrown
            .into_iter()
            .filter(|&ty| is_checked_exception(db, self.view, ty))
            .collect()
    }

    fn called(&self, node: &SyntaxNode) -> Option<MemberId<'db>> {
        if let Some(constructor) = invoked_constructor(self.db, self.file, node) {
            return Some(constructor);
        }
        let arguments = node.children().find(|c| c.kind() == ARG_LIST)?;
        let name = node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .take_while(|t| t.text_range().end() <= arguments.text_range().start())
            .filter(|t| t.kind() == IDENT)
            .last()?;
        match symbol_at(self.db, self.file, name.text_range().start())? {
            DefKind::Function(member) | DefKind::Constructor(member) => Some(member),
            _ => None,
        }
    }

    /// What the call of `member` throws. Of the changed function only what a
    /// call throws anew is checked, at each call.
    fn declared(&self, member: MemberId<'db>) -> Vec<Type<'db>> {
        if self.family.iter().any(|changed| changed.member == member) {
            return Vec::new();
        }
        declared_exceptions(self.db, member, self.file)
    }

    /// What closing a resource of the type `resource` throws.
    fn closing(&self, resource: Type<'db>) -> Vec<Type<'db>> {
        let db = self.db;
        let Some(class) = class_of(db, resource) else {
            return Vec::new();
        };
        std::iter::once(class)
            .chain(crate::implementation::all_supertypes(db, self.view, class))
            .find_map(|class| {
                conflicts::methods(db, self.view, class, "close")
                    .into_iter()
                    .find(|&method| {
                        crate::moniker::param_type_refs(db, self.view, class, method.index)
                            .is_empty()
                    })
            })
            .map(|close| self.declared(close))
            .unwrap_or_default()
    }
}

/// The code of `node` that runs with it, without lambdas and classes. A
/// Kotlin lambda is kept, as a `return` in it can leave the function.
pub(super) fn running(node: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut nodes = Vec::new();
    let mut pending = vec![node.clone()];
    while let Some(node) = pending.pop() {
        pending.extend(node.children().filter(|c| {
            !matches!(
                c.kind(),
                LAMBDA_EXPR
                    | CLASS_BODY
                    | CLASS_DECL
                    | INTERFACE_DECL
                    | ENUM_DECL
                    | RECORD_DECL
                    | KT_CLASS_BODY
                    | KT_CLASS_DECL
                    | KT_FUN_DECL
                    | KT_ANONYMOUS_FUN_EXPR
            )
        }));
        nodes.push(node);
    }
    nodes
}

/// [`running`] with the fields and initializers of each anonymous class that
/// `node` creates, which run with the creation.
fn evaluated(node: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut nodes = Vec::new();
    let mut pending = vec![node.clone()];
    while let Some(node) = pending.pop() {
        for node in running(&node) {
            if node.kind() == NEW_EXPR {
                pending.extend(
                    node.children()
                        .filter(|c| c.kind() == CLASS_BODY)
                        .flat_map(|body| initializers(&body).collect::<Vec<_>>()),
                );
            }
            nodes.push(node);
        }
    }
    nodes
}

/// The fields and initializer blocks of the class body `body` that run with
/// each creation.
fn initializers(body: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    body.children().filter(|c| {
        matches!(c.kind(), FIELD_DECL | INITIALIZER_BLOCK)
            && !matches!(initialized_by(c), Initialized::Undeclared)
    })
}

/// Checks that the caller at `site` catches or declares each checked
/// exception that a call throws once `sig` is made.
///
/// # Errors
/// Returns [`Refusal::UnhandledException`] for one that it doesn't.
pub(super) fn check_java_checked_exceptions<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    site: &SyntaxNode,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    let introduced = introduced(db, sig);
    if introduced.is_empty() || file.language(db).is_kotlin() {
        return Ok(());
    }
    let code = Thrown::new(db, file, family);
    match introduced
        .into_iter()
        .find(|(thrown, _)| !code.handles(site, *thrown, sig))
    {
        Some((_, name)) => Err(Refusal::UnhandledException(name)),
        None => Ok(()),
    }
}

/// Checks that the function type of the method reference `node` allows each
/// checked exception that `sig` adds (JLS 15.13.2).
///
/// # Errors
/// Returns [`Refusal::UnhandledException`] for one that it doesn't.
pub(super) fn check_reference_exceptions<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    node: &SyntaxNode,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    let introduced = introduced(db, sig);
    if introduced.is_empty() || file.language(db).is_kotlin() {
        return Ok(());
    }
    let code = Thrown::new(db, file, family);
    let throws = code.function_throws(node).unwrap_or_default();
    match introduced
        .into_iter()
        .find(|(thrown, _)| !code.covered(*thrown, &throws))
    {
        Some((_, name)) => Err(Refusal::UnhandledException(name)),
        None => Ok(()),
    }
}

/// Checks that the bodies of `family` throw no checked exception that `sig`
/// no longer declares.
///
/// # Errors
/// Returns [`Refusal::InvalidOption`] naming an exception that one throws.
pub(super) fn check_bodies_throw_less<'db>(
    db: &'db VlieDatabase,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    if sig.removed_checked_exceptions.is_empty() {
        return Ok(());
    }
    let declared = sig.throws.as_deref().unwrap_or_default();
    for member in family.iter().filter(|member| !member.is_kotlin(db)) {
        db.unwind_if_revision_cancelled();
        let node = member.cst_node(db).ok_or(Refusal::SyntaxError)?;
        let code = Thrown::new(db, member.file, family);
        let still = |thrown: Type<'db>| {
            !code.covered(thrown, declared) && is_checked_exception(db, member.view, thrown)
        };
        let from_super = vlie_inference_bodies::member_function(db, member.view, member.member)
            .filter(|_| member.is_constructor)
            .and_then(|func| implicit_super(db, func))
            .and_then(|base| {
                code.declared(base)
                    .into_iter()
                    .find(|&thrown| still(thrown))
            });
        if let Some(thrown) = from_super {
            return Err(body_throws(db, thrown));
        }
        let mut parts: Vec<SyntaxNode> = node.children().filter(|c| c.kind() == BLOCK).collect();
        if member.is_constructor && !calls_this(&node) {
            parts.extend(node.parent().iter().flat_map(initializers));
        }
        for node in parts.iter().flat_map(evaluated) {
            for thrown in code.thrown_by(&node) {
                // Resources close inside the `try` that declares them.
                let leaves = matches!(code.handler(&node, thrown), Handler::Leaves(_));
                if leaves && still(thrown) {
                    return Err(body_throws(db, thrown));
                }
            }
        }
    }
    Ok(())
}

fn body_throws(db: &dyn Db, thrown: Type<'_>) -> Refusal {
    Refusal::InvalidOption(format_smolstr!(
        "`throws`: the body throws the checked exception `{}`; keep it or catch it first",
        exception_name(db, thrown)
    ))
}

/// Checks that each `catch` around the call `site` can still catch something
/// once the called function throws less (JLS 11.2.3).
///
/// # Errors
/// Returns [`Refusal::InvalidOption`] naming the exception of one that can't.
pub(super) fn check_catches_stay_reachable<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    site: &SyntaxNode,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    if sig.removed_checked_exceptions.is_empty() || file.language(db).is_kotlin() {
        return Ok(());
    }
    let code = Thrown::new(db, file, family);
    // Evaluating a new argument throws inside the same `try`.
    let mut thrown_still = sig.throws.clone().unwrap_or_default();
    thrown_still.extend(added_defaults(sig).flat_map(|default| default.thrown.iter().copied()));
    let mut inner = site.clone();
    for outer in site.ancestors().skip(1) {
        if matches!(outer.kind(), LAMBDA_EXPR | METHOD_DECL | CONSTRUCTOR_DECL) {
            break;
        }
        let guarded =
            outer.kind() == TRY_STMT && !matches!(inner.kind(), CATCH_CLAUSE | FINALLY_CLAUSE);
        inner = outer.clone();
        if !guarded {
            continue;
        }
        let caught: Vec<_> = outer
            .children()
            .filter(|c| c.kind() == CATCH_CLAUSE)
            .flat_map(|clause| code.caught(&clause))
            .filter(|&ty| is_checked_exception(db, code.view, ty) && !is_general(db, ty))
            .collect();
        for caught in caught {
            let related = |&thrown: &Type<'db>| code.related(thrown, caught);
            if !sig.removed_checked_exceptions.iter().any(related)
                || thrown_still.iter().any(related)
            {
                continue;
            }
            let still = outer
                .children()
                .filter(|c| !matches!(c.kind(), CATCH_CLAUSE | FINALLY_CLAUSE))
                .flat_map(|part| evaluated(&part))
                .flat_map(|node| code.thrown_by(&node))
                .any(|thrown| related(&thrown));
            if !still {
                return Err(Refusal::InvalidOption(format_smolstr!(
                    "`throws`: a caller's `catch ({})` would catch nothing; remove it first",
                    exception_name(db, caught)
                )));
            }
        }
    }
    Ok(())
}

/// Whether `ty` is `Exception` or `Throwable`, which code can always throw.
fn is_general(db: &dyn Db, ty: Type<'_>) -> bool {
    matches!(ty.kind(db), TypeKind::Applied { base, .. }
        if base.fqn(db).package == "java.lang"
            && matches!(base.fqn(db).class_path.join(".").as_str(), "Exception" | "Throwable"))
}
