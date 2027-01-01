// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls of a constructor that no reference names: `this(...)`,
//! `super(...)`, an enum constant, and the `super()` that a class leaves out.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use salsa::Database as _;
use smol_str::format_smolstr;
use vlie_core::FileId;
use vlie_declaration_types::DeclKind;
use vlie_hir_queries::{DefKind, ExprId, FunctionLoc, MemberId};
use vlie_parse_queries::ast::java;
use vlie_parse_queries::{AstNode, SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::{self, *};

use super::FileEditsMap;
use super::call_checks::check_caller_access;
use super::clash::{ParamSource, ResolvedSignature, class_constructors};
use super::exceptions::{check_java_checked_exceptions, implicit_super, introduced};
use super::family::FamilyMember;
use crate::navigation::{header_name, type_decl};
use crate::refactor::change_signature::{Refusal, conflicts};
use crate::refactor::types::TypeWriter;
use crate::transaction::TransactionError;

/// The `this` or `super` of each delegation to the constructor `entry`, the
/// class name in each Kotlin supertype that calls it, and the name of each
/// enum constant that does.
///
/// # Errors
/// Returns [`Refusal::UnresolvedCall`] for a Kotlin delegation that another
/// constructor of the class can take too.
pub(super) fn constructor_extra_sites(
    db: &dyn Db,
    entry: &FamilyMember<'_>,
) -> Result<Vec<(FileId, TextRange)>, Refusal> {
    let mut files: Vec<SourceFile> = vec![entry.file];
    let mut seen: FxHashSet<FileId> = FxHashSet::default();
    seen.insert(entry.file.file_id(db));
    let mut sites = Vec::new();
    for sub in crate::hierarchy::subtypes(db, entry.owner) {
        db.unwind_if_revision_cancelled();
        let (DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. }) = sub.origin(db)
        else {
            continue;
        };
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if source.language(db).is_kotlin() {
            let root = vlie_parse_queries::queries::full_cst(db, source).cst();
            let class = class_node(db, &root, sub).ok_or(Refusal::UnresolvedCall)?;
            for name in kotlin_delegations(db, entry, &class)? {
                sites.push((file, name));
            }
        } else if seen.insert(file) {
            files.push(source);
        }
    }
    for source in files {
        db.unwind_if_revision_cancelled();
        let file = source.file_id(db);
        let root = vlie_parse_queries::queries::full_cst(db, source).cst();
        for node in root.descendants() {
            let Some(keyword) = delegation(&node) else {
                continue;
            };
            if invoked_constructor(db, source, &node) == Some(entry.member) {
                sites.push((file, keyword.text_range()));
            }
        }
    }
    if type_decl(db, entry.view, entry.owner).kind(db) == DeclKind::Enum {
        enum_constant_sites(db, entry, &mut sites);
    }
    Ok(sites)
}

/// The `this` or `super` keyword of the Java constructor call `node`.
fn delegation(node: &SyntaxNode) -> Option<SyntaxToken> {
    java::CallExpr::cast(node.clone())?.constructor_invocation_keyword()
}

/// The expression that `node` was lowered to, and the body that has it.
pub(super) fn lowered<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Option<(FunctionLoc<'db>, ExprId<'db>)> {
    crate::cursor_scope::bodies_at(db, file, node)
        .into_iter()
        .find_map(|func| {
            let base = vlie_hir_queries::body_base_offset(db, func);
            let body = vlie_hir_queries::function_body(db, func);
            Some((func, body.source_map.expr_for_node(node, base)?))
        })
}

/// The constructor that `node` calls where it is a `this(...)` or
/// `super(...)`.
pub(super) fn invoked_constructor<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Option<MemberId<'db>> {
    delegation(node)?;
    let (func, call) = lowered(db, file, node)?;
    match vlie_inference_bodies::inference(db, func)
        .constructor_resolution(call)?
        .kind
    {
        DefKind::Constructor(member) | DefKind::Function(member) => Some(member),
        _ => None,
    }
}

/// The `this(...)` or `super(...)` of the constructor `declaration`, which
/// other statements can precede.
fn explicit_delegation(declaration: &SyntaxNode) -> Option<SyntaxToken> {
    declaration
        .children()
        .find_map(java::Block::cast)?
        .explicit_constructor_invocation()?
        .constructor_invocation()?
        .constructor_invocation_keyword()
}

/// Whether the constructor `declaration` calls another of its class, which
/// then runs the initializers.
pub(super) fn calls_this(declaration: &SyntaxNode) -> bool {
    explicit_delegation(declaration).is_some_and(|keyword| keyword.kind() == THIS_KW)
}

/// The name of the superclass in `class K : C(1)` and `object : C(1)`, and
/// the `super` of each secondary constructor of `class`, that call the
/// constructor `entry` of the superclass. Kotlin can't name the arguments of
/// a Java constructor, so their number decides.
fn kotlin_delegations(
    db: &dyn Db,
    entry: &FamilyMember<'_>,
    class: &SyntaxNode,
) -> Result<Vec<TextRange>, Refusal> {
    let constructors = class_constructors(db, entry.view, entry.owner);
    let parts = |outer: SyntaxKind, inner: SyntaxKind| {
        class
            .children()
            .filter(move |c| c.kind() == outer)
            .flat_map(|c| c.children())
            .filter(move |c| c.kind() == inner)
    };
    let secondary = parts(KT_CLASS_BODY, KT_SECONDARY_CONSTRUCTOR)
        .flat_map(|constructor| constructor.children())
        .filter(|c| c.kind() == KT_CONSTRUCTOR_DELEGATION_CALL);
    let mut names = Vec::new();
    for call in parts(KT_SUPER_TYPE_LIST, KT_DELEGATION_SPECIFIER).chain(secondary) {
        let Some(arguments) = call.children().find(|c| c.kind() == KT_VALUE_ARG_LIST) else {
            continue;
        };
        let to_this = call.children_with_tokens().any(|c| c.kind() == KT_THIS_KW);
        let count = arguments
            .children()
            .filter(|c| c.kind() == KT_VALUE_ARG)
            .count();
        let taking: Vec<_> = constructors
            .iter()
            .filter(|&&member| conflicts::takes(db, entry.view, member, count, true))
            .collect();
        if to_this || !taking.contains(&&entry.member) {
            continue;
        }
        if taking.len() > 1 {
            return Err(Refusal::UnresolvedCall);
        }
        names.push(called_name(&call).ok_or(Refusal::SyntaxError)?);
    }
    Ok(names)
}

/// The class name, or the `this` or `super`, before the arguments of the
/// Kotlin delegation `call`.
fn called_name(call: &SyntaxNode) -> Option<TextRange> {
    let arguments = call.children().find(|c| c.kind() == KT_VALUE_ARG_LIST)?;
    let holder = call
        .children()
        .find(|c| c.kind() == KT_USER_TYPE)
        .unwrap_or_else(|| call.clone());
    // The names of type arguments are deeper.
    let own = |node: &SyntaxNode| {
        node.children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|token| matches!(token.kind(), IDENT | KT_THIS_KW | KT_SUPER_KW))
            .last()
    };
    let name = own(&holder).or_else(|| {
        holder
            .children()
            .filter(|c| c.kind() == KT_NAME_REF)
            .last()
            .and_then(|name| own(&name))
    })?;
    (name.text_range().end() <= arguments.text_range().start()).then(|| name.text_range())
}

/// The names of the enum constants whose arguments inference resolves to the
/// constructor `entry`.
fn enum_constant_sites(
    db: &dyn Db,
    entry: &FamilyMember<'_>,
    sites: &mut Vec<(FileId, TextRange)>,
) {
    let root = vlie_parse_queries::queries::full_cst(db, entry.file).cst();
    let file = entry.file.file_id(db);
    for body in crate::navigation::file_bodies(db, entry.file) {
        if !vlie_hir_queries::is_enum_constant(db, body) {
            continue;
        }
        let lowered = vlie_hir_queries::function_body(db, body);
        let Some(value) = lowered.body.body_expr else {
            continue;
        };
        let calls = vlie_inference_bodies::inference(db, body)
            .constructor_resolution(value)
            .is_some_and(|called| called.kind == entry.symbol);
        if !calls {
            continue;
        }
        let base = vlie_hir_queries::body_base_offset(db, body);
        let constant = lowered
            .source_map
            .expr_sources()
            .find(|(_, expr)| **expr == value)
            .and_then(|(at, _)| {
                root.covering_element(at.file_range(base))
                    .ancestors()
                    .find(|node| node.kind() == ENUM_CONSTANT)
            });
        if let Some(name) = constant.as_ref().and_then(header_name) {
            sites.push((file, name.text_range()));
        }
    }
}

/// Whether some call that `sig` changes leaves out `super(...)` and so has to
/// be looked for in the classes that extend the constructor's. A delegating
/// overload takes such a call as it is, with what it throws.
fn affects_implicit_calls<'db>(db: &'db dyn Db, sig: &ResolvedSignature<'db>) -> bool {
    let takes_nothing =
        sig.old_param_count == 0 || sig.old_param_count == 1 && sig.old_param_varargs[0];
    let changes_call = !sig.keep_delegating_overload
        && (needs_arguments(sig) || sig.access.is_some_and(|access| access < sig.old_access));
    takes_nothing && (changes_call || !introduced(db, sig).is_empty())
}

fn needs_arguments(sig: &ResolvedSignature<'_>) -> bool {
    sig.params
        .iter()
        .any(|param| matches!(param.source, ParamSource::Added { default: Some(_) }))
        || sig.params.iter().any(|param| !param.is_vararg)
}

/// Writes the `super(...)` that each constructor of a direct subclass leaves
/// out, where the changed constructor `entry` needs arguments, and checks that
/// the subclass can call it.
///
/// # Errors
/// Returns [`Refusal::InvalidOption`] for a subclass that declares no
/// constructor to write it in, and the refusals of a call that can't stay valid.
pub(super) fn rewrite_implicit_super_calls<'db>(
    db: &'db VlieDatabase,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    file_edits: &mut FileEditsMap,
) -> Result<(), TransactionError> {
    if !affects_implicit_calls(db, sig) {
        return Ok(());
    }
    for class in crate::hierarchy::subtypes(db, entry.owner) {
        db.unwind_if_revision_cancelled();
        // An anonymous class writes its arguments.
        let (DeclOrigin::Source(file) | DeclOrigin::Local { file, .. }) = class.origin(db) else {
            continue;
        };
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        let root = vlie_parse_queries::queries::full_cst(db, source).cst();
        let node = class_node(db, &root, class).ok_or(Refusal::NotACall)?;
        if source.language(db).is_kotlin() {
            if !sig.keep_delegating_overload && needs_arguments(sig) && leaves_out_delegation(&node)
            {
                return Err(implicit_call(&node).into());
            }
            continue;
        }
        rewrite_subclass(db, entry, sig, source, &root, &node, file_edits)?;
    }
    Ok(())
}

/// Whether `declaration`, a constructor without `super(...)` or a class with
/// no constructor, calls `entry`. It counts as a call where inference can't
/// say.
fn calls_implicitly(
    db: &dyn Db,
    file: SourceFile,
    declaration: &SyntaxNode,
    entry: &FamilyMember<'_>,
) -> bool {
    let func = if declaration.kind() == CONSTRUCTOR_DECL {
        crate::cursor_scope::bodies_at(db, file, declaration)
            .first()
            .copied()
    } else {
        // A default constructor has the place of its class.
        vlie_hir_queries::file_functions(db, file)
            .into_iter()
            .find(|&func| {
                vlie_hir_queries::is_default_constructor(db, func)
                    && vlie_hir_queries::body_base_offset(db, func)
                        == declaration.text_range().start()
            })
    };
    func.and_then(|func| implicit_super(db, func))
        .is_none_or(|called| called == entry.member)
}

/// Why the class `node`, which calls the constructor without saying so, keeps
/// it as it is.
fn implicit_call(node: &SyntaxNode) -> Refusal {
    let name = header_name(node)
        .map(|name| name.text().to_owned())
        .unwrap_or_default();
    Refusal::InvalidOption(format_smolstr!(
        "`{name}` calls the constructor without naming it; write that call first"
    ))
}

/// Whether some constructor of the Kotlin class `node` calls its superclass's
/// without naming it, as `constructor() {}` does.
fn leaves_out_delegation(node: &SyntaxNode) -> bool {
    let named = node
        .children()
        .filter(|c| c.kind() == KT_SUPER_TYPE_LIST)
        .flat_map(|list| list.children())
        .any(|c| {
            c.kind() == KT_DELEGATION_SPECIFIER
                && c.children().any(|part| part.kind() == KT_VALUE_ARG_LIST)
        });
    let mut secondary = node
        .children()
        .filter(|c| c.kind() == KT_CLASS_BODY)
        .flat_map(|body| body.children())
        .filter(|c| c.kind() == KT_SECONDARY_CONSTRUCTOR)
        .peekable();
    !named
        && (secondary.peek().is_none()
            || secondary.any(|constructor| {
                !constructor
                    .children()
                    .any(|c| c.kind() == KT_CONSTRUCTOR_DELEGATION_CALL)
            }))
}

/// [`rewrite_implicit_super_calls`] in the Java class `node`.
fn rewrite_subclass<'db>(
    db: &'db VlieDatabase,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    source: SourceFile,
    root: &SyntaxNode,
    node: &SyntaxNode,
    file_edits: &mut FileEditsMap,
) -> Result<(), TransactionError> {
    let body = node
        .children()
        .find(|c| c.kind() == CLASS_BODY)
        .ok_or(Refusal::SyntaxError)?;
    let constructors: Vec<SyntaxNode> = body
        .children()
        .filter(|c| c.kind() == CONSTRUCTOR_DECL)
        .collect();
    let family = std::slice::from_ref(entry);
    let kept = sig.keep_delegating_overload;
    if constructors.is_empty() {
        if !calls_implicitly(db, source, node, entry) {
            return Ok(());
        }
        // The default constructor calls `super()` and declares no exception.
        if needs_arguments(sig) && !kept {
            return Err(implicit_call(node).into());
        }
        if let Some((_, name)) = introduced(db, sig).into_iter().next() {
            return Err(Refusal::UnhandledException(name).into());
        }
        if !kept {
            check_caller_access(db, source, root, body.text_range().end(), family, sig, None)?;
        }
        return Ok(());
    }
    for constructor in constructors {
        let block = constructor
            .children()
            .find(|c| c.kind() == BLOCK)
            .ok_or(Refusal::SyntaxError)?;
        if explicit_delegation(&constructor).is_some()
            || !calls_implicitly(db, source, &constructor, entry)
        {
            continue;
        }
        check_java_checked_exceptions(db, source, &block, family, sig)?;
        if kept {
            continue;
        }
        let open = block
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| t.kind() == L_BRACE)
            .ok_or(Refusal::SyntaxError)?
            .text_range()
            .end();
        check_caller_access(db, source, root, open, family, sig, None)?;
        if !needs_arguments(sig) {
            continue;
        }
        let mut writer = TypeWriter::new(db, source, open);
        let mut args = Vec::new();
        for param in &sig.params {
            if let ParamSource::Added {
                default: Some(value),
            } = &param.source
            {
                args.push(value.render(db, source, open, &mut writer)?);
            }
        }
        let text = source.content(db);
        let written = &text[std::ops::Range::<usize>::from(block.text_range())];
        let space = if written.trim().contains('\n') {
            format!(
                "{}{}",
                vlie_formatter::line_ending(text),
                child_indent(text, open)
            )
        } else {
            " ".to_owned()
        };
        let (edits, imports) = file_edits.entry_for(source.file_id(db));
        let end = if text[usize::from(open)..].starts_with('}') {
            " "
        } else {
            ""
        };
        edits.insert(open, &format!("{space}super({});{end}", args.join(", ")));
        imports.extend(writer.imports().iter().cloned());
    }
    Ok(())
}

/// The declaration of the class `class` in the tree `root` of its file.
fn class_node(db: &dyn Db, root: &SyntaxNode, class: TypeId<'_>) -> Option<SyntaxNode> {
    let target = crate::navigation::def_target(db, &DefKind::Type(class))?;
    root.covering_element(target.focus_range)
        .ancestors()
        .find(|n| {
            matches!(
                n.kind(),
                CLASS_DECL | KT_CLASS_DECL | KT_OBJECT_DECL | KT_OBJECT_LITERAL
            )
        })
}

/// The indentation of what stands in the braces that end their line at
/// `after`.
fn child_indent(source: &str, after: TextSize) -> String {
    let line = source[..usize::from(after)]
        .rsplit('\n')
        .next()
        .unwrap_or_default();
    let base = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    let unit = if base.contains('\t') { "\t" } else { "    " };
    format!("{base}{unit}")
}
