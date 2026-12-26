// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call-site safety checks and auxiliary rewrites for Java change signature:
//! access narrowing, checked-exception handling, static/Kotlin import updates,
//! constructor delegation/enum-constant discovery, and implicit `super()`.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_common::{FileId, SyntaxKind::*};
use vlie_def::{DeclKind, MemberDeclKind};
use vlie_hir::MemberId;
use vlie_infer::SubtypeChecker;
use vlie_parser::positioning::significant_range;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_types::{Type, TypeKind};

use super::FileEditsMap;
use super::clash::{ParamSource, ResolvedSignature, class_methods};
use super::declaration::effective_member_access;
use super::family::{FamilyMember, member_constructor_item, member_function_item};
use super::options::AccessModifier;
use crate::navigation::{file_package, header_name, type_decl};
use crate::refactor::change_signature::{Refusal, edits::Edits};
use crate::refactor::types::TypeWriter;
use crate::transaction::TransactionError;

/// Finds `this(...)` / `super(...)` / Kotlin delegation calls and Java
/// `ENUM_CONST` constructor calls for `entry` (which must be a constructor).
pub(super) fn constructor_extra_sites(
    db: &dyn Db,
    entry: &FamilyMember<'_>,
) -> Vec<(FileId, TextRange)> {
    let mut candidate_files: Vec<SourceFile> = vec![entry.file];
    let mut seen_files: FxHashSet<FileId> = FxHashSet::default();
    seen_files.insert(entry.file.file_id(db));

    for sub in crate::hierarchy::subtypes(db, entry.owner) {
        let (DeclOrigin::Source(fid)
        | DeclOrigin::Anonymous { file: fid, .. }
        | DeclOrigin::Local { file: fid, .. }) = sub.origin(db)
        else {
            continue;
        };
        if seen_files.insert(fid)
            && let Some(sf) = db.lookup_file(fid)
        {
            candidate_files.push(sf);
        }
    }

    let mut sites = Vec::new();
    for sf in candidate_files {
        let fid = sf.file_id(db);
        let root = vlie_parser::queries::full_cst(db, sf).cst();
        for node in root.descendants() {
            match node.kind() {
                CALL_EXPR => {
                    let Some(first) = node.first_child() else {
                        continue;
                    };
                    if !matches!(first.kind(), THIS_EXPR | SUPER_EXPR) {
                        continue;
                    }
                    let Some(tok) = first
                        .descendants_with_tokens()
                        .filter_map(rowan::NodeOrToken::into_token)
                        .find(|t| matches!(t.kind(), THIS_KW | SUPER_KW))
                    else {
                        continue;
                    };
                    if crate::navigation::delegation_symbol_at(db, sf, tok.text_range().start())
                        == Some(entry.symbol)
                    {
                        sites.push((fid, tok.text_range()));
                    }
                }
                KT_CONSTRUCTOR_DELEGATION_CALL => {
                    let Some(tok) = node
                        .descendants_with_tokens()
                        .filter_map(rowan::NodeOrToken::into_token)
                        .find(|t| matches!(t.kind(), KT_THIS_KW | KT_SUPER_KW))
                    else {
                        continue;
                    };
                    if crate::navigation::delegation_symbol_at(db, sf, tok.text_range().start())
                        == Some(entry.symbol)
                    {
                        sites.push((fid, tok.text_range()));
                    }
                }
                _ => {}
            }
        }
    }

    if type_decl(db, entry.view, entry.owner).kind(db) == DeclKind::Enum {
        collect_enum_const_sites(db, entry, &mut sites);
    }

    sites
}

fn collect_enum_const_sites(
    db: &dyn Db,
    entry: &FamilyMember<'_>,
    sites: &mut Vec<(FileId, TextRange)>,
) {
    let fid = entry.file.file_id(db);
    let Some(decl_node) = entry.cst_node(db) else {
        return;
    };
    let Some(enum_decl) = decl_node.ancestors().find(|a| a.kind() == ENUM_DECL) else {
        return;
    };
    let Some(body) = enum_decl.children().find(|c| c.kind() == ENUM_BODY) else {
        return;
    };
    let ctors: Vec<MemberId<'_>> = type_decl(db, entry.view, entry.owner)
        .members(db)
        .iter()
        .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
        .map(|m| MemberId::new(entry.owner, m.member_index))
        .collect();
    for constant in body.children().filter(|c| c.kind() == ENUM_CONSTANT) {
        let Some(name_tok) = header_name(&constant) else {
            continue;
        };
        let arg_count = constant
            .children()
            .find(|c| c.kind() == ARG_LIST)
            .map_or(0, |list| list.children().count());
        let matches_entry = crate::refactor::change_signature::conflicts::takes(
            db,
            entry.view,
            entry.member,
            arg_count,
            false,
        );
        if !matches_entry {
            continue;
        }
        // When the enum has multiple constructors, verify via `symbol_at` if
        // available, else rely on arity matching only this constructor.
        if ctors.len() > 1
            && let Some(sym) =
                crate::navigation::symbol_at(db, entry.file, name_tok.text_range().start())
            && matches!(sym, vlie_hir::DefKind::Constructor(_))
            && sym != entry.symbol
        {
            continue;
        }
        sites.push((fid, name_tok.text_range()));
    }
}

/// Handles implicit `super()` invocations in direct workspace subclasses when
/// a zero-argument (or zero-arg varargs) constructor gains required parameters.
pub(super) fn rewrite_implicit_super_calls<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    file_edits: &mut FileEditsMap,
) -> Result<(), TransactionError> {
    if !entry.is_constructor || sig.keep_delegating_overload {
        return Ok(());
    }
    let old_accepts_zero = sig.old_param_count == 0
        || (sig.old_param_count == 1 && sig.old_param_varargs.first().copied().unwrap_or(false));
    let new_requires_args = sig.params.iter().any(|p| !p.is_vararg);
    let access_narrowed = sig.access.is_some_and(|a| a < sig.old_access);
    let adds_checked = !sig.added_checked_exceptions.is_empty();

    if !old_accepts_zero || (!new_requires_args && !access_narrowed && !adds_checked) {
        return Ok(());
    }

    for sub in crate::hierarchy::subtypes(db, entry.owner) {
        let DeclOrigin::Source(fid) = sub.origin(db) else {
            continue;
        };
        let Some(sf) = db.lookup_file(fid) else {
            continue;
        };
        let sub_view = crate::navigation::symbol_view(db, sf);
        let sub_decl = type_decl(db, sub_view, sub);
        if sub_decl.kind(db) != DeclKind::Class {
            continue;
        }
        // Only check direct subclasses of `entry.owner`.
        let direct = vlie_infer::direct_supertypes(db, sub_view, sub);
        if !direct.contains(&entry.owner) {
            continue;
        }
        let root = vlie_parser::queries::full_cst(db, sf).cst();
        if sf.language(db).is_kotlin() {
            // Kotlin subclasses without explicit constructor delegation cannot
            // be synthesized automatically.
            if new_requires_args {
                return Err(Refusal::NotACall.into());
            }
            continue;
        }

        let Some(class_node) = find_java_class_node(db, sf, &root, sub) else {
            continue;
        };
        let Some(class_body) = class_node.children().find(|c| c.kind() == CLASS_BODY) else {
            continue;
        };
        let ctors: Vec<SyntaxNode> = class_body
            .children()
            .filter(|c| c.kind() == CONSTRUCTOR_DECL)
            .collect();
        if ctors.is_empty() {
            // Subclass relies on an implicit default constructor calling `super()`.
            return Err(Refusal::NotACall.into());
        }
        let source = sf.content(db);
        for ctor in ctors {
            let Some(block) = ctor.children().find(|c| c.kind() == BLOCK) else {
                continue;
            };
            if has_explicit_delegation(&block) {
                continue;
            }
            if access_narrowed {
                check_caller_access(
                    db,
                    sf,
                    &root,
                    block.text_range().start(),
                    std::slice::from_ref(entry),
                    sig,
                )?;
            }
            if adds_checked {
                check_java_checked_exceptions(db, sf, &root, &block, sig)?;
            }
            if new_requires_args {
                let open = block
                    .children_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .find(|t| t.kind() == L_BRACE)
                    .ok_or(Refusal::SyntaxError)?;
                let mut writer = TypeWriter::new(db, sf, open.text_range().end());
                let mut args = Vec::new();
                for param in &sig.params {
                    if let ParamSource::Added { default: Some(def) } = &param.source {
                        args.push(def.render(db, sf, open.text_range().end(), &mut writer)?);
                    }
                }
                let call_stmt = format!("super({});", args.join(", "));
                let block_text = &source[std::ops::Range::<usize>::from(block.text_range())];
                let insertion = if block_text.contains('\n') {
                    let indent = body_child_indent(source, open.text_range().end());
                    let nl = if source.contains("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    };
                    format!("{nl}{indent}{call_stmt}")
                } else {
                    format!(" {call_stmt}")
                };
                let (edits, imports) = file_edits.entry_for(fid);
                edits.insert(open.text_range().end(), &insertion);
                imports.extend(writer.imports().iter().cloned());
            }
        }
    }
    Ok(())
}

fn find_java_class_node(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    target: TypeId<'_>,
) -> Option<SyntaxNode> {
    let simple = target.fqn(db).class_path.last()?.clone();
    root.descendants()
        .filter(|n| n.kind() == CLASS_DECL)
        .find(|n| {
            header_name(n).is_some_and(|tok| {
                vlie_parser::identifier_name(tok.text()) == simple.as_str()
                    && crate::navigation::symbol_at(db, file, tok.text_range().start())
                        == Some(vlie_hir::DefKind::Type(target))
            })
        })
}

fn has_explicit_delegation(block: &SyntaxNode) -> bool {
    let Some(first_stmt) = block
        .children()
        .find(|c| matches!(c.kind(), EXPR_STMT | CALL_EXPR))
    else {
        return false;
    };
    first_stmt.descendants().any(|n| {
        n.kind() == CALL_EXPR
            && n.first_child()
                .is_some_and(|f| matches!(f.kind(), THIS_EXPR | SUPER_EXPR))
    })
}

fn body_child_indent(source: &str, after_brace: rowan::TextSize) -> String {
    let before = &source[..usize::from(after_brace)];
    let line = before.rsplit('\n').next().unwrap_or_default();
    let trimmed = line.trim_start_matches([' ', '\t']);
    let base = &line[..line.len() - trimmed.len()];
    format!("{base}    ")
}

/// Checks whether a caller at `offset` in `file` still has access to the
/// target member after narrowing access.
pub(super) fn check_caller_access<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    offset: rowan::TextSize,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    if sig.keep_delegating_overload {
        return Ok(());
    }
    let Some(requested) = sig.access else {
        return Ok(());
    };
    if requested >= sig.old_access {
        return Ok(());
    }
    // Determine the member being accessed (defaulting to primary/root).
    let target_member = crate::navigation::symbol_at(db, file, offset)
        .and_then(|sym| family.iter().find(|m| m.symbol == sym))
        .or_else(|| family.first())
        .ok_or(Refusal::InvalidAccess)?;
    let current_vis = if target_member.is_constructor {
        member_constructor_item(db, target_member.member)
            .map(|c| AccessModifier::from_visibility(c.visibility))
            .unwrap_or(sig.old_access)
    } else {
        member_function_item(db, target_member.member)
            .map(|f| AccessModifier::from_visibility(f.visibility))
            .unwrap_or(sig.old_access)
    };
    let effective = effective_member_access(target_member, current_vis, requested);
    if effective == AccessModifier::Public {
        return Ok(());
    }
    let owner_pkg = target_member.owner.fqn(db).package;
    let caller_pkg = file_package(db, file);

    match effective {
        AccessModifier::Public => Ok(()),
        AccessModifier::Package => {
            if caller_pkg == owner_pkg {
                Ok(())
            } else {
                Err(Refusal::InvalidAccess)
            }
        }
        AccessModifier::Protected => {
            if caller_pkg == owner_pkg {
                return Ok(());
            }
            let access = crate::access::Access::at(db, file, root, offset);
            let in_subclass = access.classes.iter().any(|&cls| {
                cls == target_member.owner
                    || crate::implementation::all_supertypes(db, access.view, cls)
                        .contains(&target_member.owner)
            });
            if in_subclass {
                Ok(())
            } else {
                Err(Refusal::InvalidAccess)
            }
        }
        AccessModifier::Private => {
            if file.file_id(db) != target_member.file.file_id(db) {
                return Err(Refusal::InvalidAccess);
            }
            let access = crate::access::Access::at(db, file, root, offset);
            let owner_top = target_member.owner.fqn(db).class_path.first().cloned();
            let same_top = access
                .classes
                .iter()
                .any(|&cls| cls.fqn(db).class_path.first().cloned() == owner_top);
            if same_top {
                Ok(())
            } else {
                Err(Refusal::InvalidAccess)
            }
        }
    }
}

/// Verifies that every newly added checked exception in `sig` is caught by an
/// enclosing `try`/`catch` or declared by the enclosing Java method/constructor
/// `throws` clause.
pub(super) fn check_java_checked_exceptions<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    site_node: &SyntaxNode,
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    if sig.added_checked_exceptions.is_empty() || file.language(db).is_kotlin() {
        return Ok(());
    }
    let view = crate::navigation::symbol_view(db, file);
    let fim = vlie_resolve::file_import_map(db, file);
    let mut checker = SubtypeChecker::new(db, view);

    for (exc_ty, exc_name) in &sig.added_checked_exceptions {
        if !is_exception_handled_at(db, &fim, root, site_node, *exc_ty, &mut checker) {
            return Err(Refusal::UnhandledException(exc_name.clone()));
        }
    }
    Ok(())
}

fn is_exception_handled_at<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    _root: &SyntaxNode,
    site_node: &SyntaxNode,
    exc_ty: Type<'db>,
    checker: &mut SubtypeChecker<'db>,
) -> bool {
    let mut prev = site_node.clone();
    let mut cur = site_node.parent();
    while let Some(anc) = cur {
        match anc.kind() {
            TRY_STMT => {
                // Only handled if the call is inside the `try` block or resource
                // list, NOT inside a `catch` or `finally` clause.
                if !matches!(prev.kind(), CATCH_CLAUSE | FINALLY_CLAUSE) {
                    for catch in anc.children().filter(|c| c.kind() == CATCH_CLAUSE) {
                        for ty_node in catch.descendants().filter(|n| n.kind() == CLASS_TYPE) {
                            if is_caught_or_declared(db, fim, &ty_node, exc_ty, checker) {
                                return true;
                            }
                        }
                    }
                }
            }
            LAMBDA_EXPR | INITIALIZER_BLOCK | FIELD_DECL => return false,
            METHOD_DECL | CONSTRUCTOR_DECL => {
                if let Some(throws_list) = anc.children().find(|c| c.kind() == THROWS_LIST) {
                    for ty_node in throws_list.children().filter(|c| c.kind() == CLASS_TYPE) {
                        if is_caught_or_declared(db, fim, &ty_node, exc_ty, checker) {
                            return true;
                        }
                    }
                }
                return false;
            }
            _ => {}
        }
        prev = anc.clone();
        cur = anc.parent();
    }
    false
}

fn is_caught_or_declared<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    ty_node: &SyntaxNode,
    exc_ty: Type<'db>,
    checker: &mut SubtypeChecker<'db>,
) -> bool {
    let tr = vlie_def::java_type_ref(ty_node);
    let caught = vlie_infer::resolve_type_ref_with_owner(db, fim, &tr, None);
    if matches!(caught.kind(db), TypeKind::Error) || caught.has_error(db) {
        return false;
    }
    checker.is_subtype(exc_ty, caught)
}

/// Renames or adds static Java and Kotlin imports for a renamed method across
/// `extra_tokens` (from `find_references`) and any matching import directives
/// in `root`.
pub(super) fn rewrite_file_imports<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    extra_tokens: &[SyntaxToken],
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
    edits: &mut Edits,
) {
    if !sig.name_changed || sig.is_constructor || sig.keep_delegating_overload {
        return;
    }
    let mut seen: FxHashSet<TextRange> = FxHashSet::default();
    let mut handle = |tok: &SyntaxToken| {
        if seen.insert(tok.text_range()) {
            rewrite_import_site(db, file, root, tok, family, sig, edits);
        }
    };
    for tok in extra_tokens {
        handle(tok);
    }

    let owner_targets: Vec<String> = family
        .iter()
        .map(|entry| {
            let fqn = entry.owner.fqn(db);
            let mut parts: Vec<&str> = Vec::new();
            if !fqn.package.is_empty() {
                parts.push(fqn.package.as_str());
            }
            for seg in &fqn.class_path {
                parts.push(seg.as_str());
            }
            parts.push(sig.old_name.as_str());
            parts.join(".")
        })
        .collect();

    for node in root
        .descendants()
        .filter(|n| matches!(n.kind(), IMPORT_DECL | KT_IMPORT_DIRECTIVE))
    {
        if node.kind() == IMPORT_DECL
            && !node
                .children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .any(|t| t.kind() == STATIC_KW)
        {
            continue;
        }
        let has_star = node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .any(|t| t.kind() == STAR);
        if has_star {
            continue;
        }
        // Collect identifier tokens of the imported path (skipping Kotlin's
        // soft `import` keyword and stopping before Kotlin `as Alias`).
        let mut path_tokens: Vec<SyntaxToken> = Vec::new();
        for tok in node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
        {
            if tok.kind() == KT_AS_KW {
                break;
            }
            if tok.kind() == IDENT {
                if path_tokens.is_empty() && tok.text() == "import" {
                    continue;
                }
                path_tokens.push(tok);
            }
        }
        let joined: String = path_tokens
            .iter()
            .map(|t| vlie_parser::identifier_name(t.text()))
            .collect::<Vec<_>>()
            .join(".");
        if owner_targets.iter().any(|target| target == &joined)
            && let Some(last_tok) = path_tokens.last()
        {
            handle(last_tok);
        }
    }
}

/// Renames or adds a static Java / Kotlin import for a renamed method.
fn rewrite_import_site<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    token: &SyntaxToken,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
    edits: &mut Edits,
) {
    if !sig.name_changed || sig.is_constructor || sig.keep_delegating_overload {
        return;
    }
    if vlie_parser::identifier_name(token.text()) != sig.old_name.as_str() {
        return;
    }
    let Some(import_node) = token
        .parent_ancestors()
        .find(|n| matches!(n.kind(), IMPORT_DECL | KT_IMPORT_DIRECTIVE))
    else {
        return;
    };
    let family_members: Vec<MemberId<'db>> = family.iter().map(|m| m.member).collect();
    let other_overload_exists = family.iter().any(|entry| {
        class_methods(db, entry.view, entry.owner, &sig.old_name)
            .into_iter()
            .any(|m| !family_members.contains(&m))
    });

    if !other_overload_exists {
        edits.replace(token.text_range(), sig.new_name.as_str());
        return;
    }

    // Keep the existing import for the remaining overload(s) and insert a new
    // import for `sig.new_name` right after the existing import line.
    let source = file.content(db);
    let import_range = significant_range(root, import_node.text_range());
    let mut local = Edits::default();
    local.replace(token.text_range(), sig.new_name.as_str());
    let new_import = local.text(source, import_range);
    if !source.contains(&new_import) {
        let nl = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        edits.insert(import_range.end(), &format!("{nl}{new_import}"));
    }
}
