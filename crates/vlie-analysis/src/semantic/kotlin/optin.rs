// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K15001 `KOptInUsageError` — Kotlin opt-in enforcement (theme 15, Annotations).
//!
//! Flags a resolved use site — an unqualified call or single-segment bare
//! reference — whose target carries an `ERROR`-level `@RequiresOptIn` (or the
//! deprecated `@Experimental`) marker that is neither opted into via an
//! enclosing `@OptIn(Marker::class)` nor propagated (the caller itself
//! carrying the same marker). See
//! `project/specs/SPC-1660-kotlin-annotation-diagnostics.md` for the full
//! card, including the sound-subset boundary this check implements:
//! explicit-receiver use sites (`obj.unstableApi()`) need the receiver's
//! inferred type, which is the Kotlin L3 inference walk (not landed) — this
//! check only resolves receiver-less use sites via the scope tower
//! (`resolve_name_in_body`), exactly like `KUnresolvedTypeRefCheck`'s
//! declaration-position subset of theme 06.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{Annotation, DeclKind, Item, MemberItem, TypeRef, queries::item_tree};
use vlie_hir::{Expr, FunctionLoc, Path};
use vlie_parser::SyntaxNode;
use vlie_resolve::{
    FileImportMap, Namespace, ResolvedName, resolve_name_in_body, resolve_type_ref_to_id,
};
use vlie_salsa::{Db, DeclOrigin};

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// K15001 — a receiver-less use site (an unqualified call or a single-segment
/// bare reference) resolves to a declaration carrying an `ERROR`-level
/// `@RequiresOptIn`/`@Experimental` marker that the use site does not opt into.
pub struct KotlinOptInUsageCheck;

impl SemanticCheck for KotlinOptInUsageCheck {
    fn name(&self) -> &'static str {
        "KotlinOptInUsageCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KOptInUsageError]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinOptInUsageVisitor)
    }
}

/// This rule reasons over whole function bodies (HIR expression arenas), not
/// individual CST nodes, so `visit` is a no-op; all work happens in `finish`,
/// which the driver calls unconditionally once per file regardless of
/// `interested_kinds`. The kind here is arbitrary (never dispatched to).
struct KotlinOptInUsageVisitor;

impl SemanticVisitor for KotlinOptInUsageVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let fim = cx.import_map();
        for func in cx.functions() {
            check_function(cx, &fim, func, out);
        }
    }
}

fn check_function<'db>(
    cx: &SemanticContext<'db>,
    caller_fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let db = cx.db();
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return;
    };
    let tree = item_tree(db, sf);
    let allowed = allowed_markers(db, tree, func);

    let bwsm = vlie_hir::function_body(db, func);
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let (name, is_call): (&SmolStr, bool) = match expr {
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } => (method_name, true),
            Expr::Path(Path { segments }) if segments.len() == 1 => (&segments[0], false),
            _ => continue,
        };
        let scope = bwsm
            .scopes
            .expr_scopes
            .get(&expr_id)
            .copied()
            .unwrap_or(bwsm.scopes.root);
        let Some(resolved) = resolve_use_site(db, caller_fim, func, &bwsm, scope, name, is_call)
        else {
            continue;
        };
        let Some((annotations, callee_name)) = target_annotations(db, &resolved) else {
            continue;
        };
        let Some(declaring_file) = declaring_file(db, &resolved) else {
            continue;
        };
        let Some(declaring_sf) = db.lookup_file(declaring_file) else {
            continue;
        };
        let declaring_fim = vlie_resolve::file_import_map(db, declaring_sf);
        let owner = match resolved {
            vlie_resolve::ResolvedName::Member { owner, .. } => Some(owner),
            _ => None,
        };
        let Some(marker_name) = error_marker(cx, &annotations, &declaring_fim, owner) else {
            continue;
        };
        if allowed.iter().any(|m| m.as_str() == marker_name.as_str()) {
            continue;
        }
        let Some(range) = bwsm
            .source_map
            .expr_map_back
            .get(expr_id)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
        else {
            continue;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::KOptInUsageError,
            range,
            [callee_name, marker_name],
        ));
    }
}

/// Resolve a receiver-less use site (`name` or `name(...)`) to its target
/// declaration, trying the value namespace first (functions, properties,
/// extensions) and — for a call — falling back to the type namespace, since
/// Kotlin constructor calls (`Marker()`) lower as `Expr::Call` (Kotlin has no
/// `new`/`Expr::New`).
fn resolve_use_site<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &vlie_hir::BodyWithSourceMap<'db>,
    scope: vlie_hir::ScopeIdx<'db>,
    name: &str,
    is_call: bool,
) -> Option<ResolvedName<'db>> {
    let supertypes = &vlie_infer::InferredSupertypes;
    let value_candidates = resolve_name_in_body(
        db,
        fim,
        func,
        body,
        scope,
        name,
        Namespace::Value,
        supertypes,
    );
    if let Some(resolved) = value_candidates.into_iter().next() {
        return Some(resolved);
    }
    if is_call {
        let type_candidates = resolve_name_in_body(
            db,
            fim,
            func,
            body,
            scope,
            name,
            Namespace::Type,
            supertypes,
        );
        return type_candidates.into_iter().next();
    }
    None
}

/// The resolved target's own declared annotations and simple name, or `None`
/// when the target has no item-tree-backed declaration to read annotations
/// from (a local binding, an unresolved name, a package prefix, or a
/// classpath/bytecode declaration — `BytecodeTypeDecl`/`KotlinBuiltinDecl`
/// never carry annotation-argument text, so under-reporting there is sound).
fn target_annotations<'db>(
    db: &'db dyn Db,
    resolved: &ResolvedName<'db>,
) -> Option<(Vec<Annotation>, SmolStr)> {
    match resolved {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            let decl = vlie_def::type_decl(db, *owner);
            let members = decl.members(db);
            let member = members.get(*member_index as usize)?;
            Some((
                member.annotations.to_vec(),
                SmolStr::new(member.name.as_str()),
            ))
        }
        ResolvedName::TopLevelFn { file, item_index } => {
            let sf = db.lookup_file(*file)?;
            let tree = item_tree(db, sf);
            let Item::Function(f) = tree.items.get(*item_index as usize)? else {
                return None;
            };
            Some((f.annotations.to_vec(), SmolStr::new(f.name.as_str())))
        }
        ResolvedName::Type(tid) => {
            let decl = vlie_def::type_decl(db, *tid);
            let name = tid
                .fqn(db)
                .class_path
                .last()
                .map(|s| SmolStr::new(s.as_str()))
                .unwrap_or_default();
            Some((decl.annotations(db).to_vec(), name))
        }
        _ => None,
    }
}

/// The source file that declares `resolved`'s target, or `None` for a
/// classpath/builtin/error declaration (no source to resolve the marker's own
/// annotations from).
fn declaring_file<'db>(
    db: &'db dyn Db,
    resolved: &ResolvedName<'db>,
) -> Option<vlie_common::FileId> {
    let origin = match resolved {
        ResolvedName::Member { owner, .. }
        | ResolvedName::Extension {
            receiver: owner, ..
        } => owner.origin(db),
        ResolvedName::TopLevelFn { file, .. } => return Some(*file),
        ResolvedName::Type(tid) => tid.origin(db),
        _ => return None,
    };
    match origin {
        DeclOrigin::Source(file) => Some(file),
        _ => None,
    }
}

/// The simple name of the first `ERROR`-level `@RequiresOptIn`/`@Experimental`
/// marker among `annotations`, resolving each annotation name against
/// `declaring_fim` (the *target's own* file's import map — the marker may not
/// be imported in the caller's file at all).
/// `owner` is the class declaring the annotated member, whose member types
/// are in scope for its annotation names; a top-level declaration has none.
fn error_marker<'db>(
    cx: &SemanticContext<'db>,
    annotations: &[Annotation],
    declaring_fim: &FileImportMap<'db>,
    owner: Option<vlie_salsa::TypeId<'db>>,
) -> Option<SmolStr> {
    let db = cx.db();
    for ann in annotations {
        let marker_type_ref = TypeRef::Named {
            qualifier: ann
                .qualifier
                .as_deref()
                .map(|q| q.to_vec().into_boxed_slice())
                .unwrap_or_default(),
            name: ann.name.clone(),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_types::Nullability::NotNull,
        };
        let marker = match owner {
            Some(owner) => {
                vlie_resolve::resolve_type_ref_in_class_in(db, cx.view(), owner, &marker_type_ref)
            }
            None => resolve_type_ref_to_id(db, declaring_fim, &marker_type_ref)
                .map(|marker| vlie_def::canonical_in_view(db, cx.view(), marker)),
        };
        let Some(marker_tid) = marker else {
            continue;
        };
        let marker_decl = vlie_def::type_decl(db, marker_tid);
        if marker_decl.kind(db) != DeclKind::AnnotationDecl {
            continue;
        }
        let marker_annotations = marker_decl.annotations(db);
        let Some(requires_optin) = marker_annotations
            .iter()
            .find(|a| a.simple_name_is("RequiresOptIn") || a.simple_name_is("Experimental"))
        else {
            continue;
        };
        if optin_level_is_error(requires_optin) {
            return Some(SmolStr::new(ann.name.as_str()));
        }
    }
    None
}

/// Whether a `@RequiresOptIn`/`@Experimental` annotation's `level` argument is
/// the `ERROR` enum constant. `level` may be passed named (`level = ...`) or
/// positional (the sole argument); when absent, Kotlin defaults it to
/// `WARNING` — so a bare `@RequiresOptIn` is never treated as `ERROR` here,
/// matching the errors-only theme's literal scope.
fn optin_level_is_error(requires_optin: &Annotation) -> bool {
    let level_arg = requires_optin
        .arguments
        .iter()
        .find(|a| a.name.as_ref().map(|n| n.as_str()) == Some("level"))
        .or_else(|| {
            (requires_optin.arguments.len() == 1 && requires_optin.arguments[0].name.is_none())
                .then(|| &requires_optin.arguments[0])
        });
    matches!(
        level_arg
            .and_then(|a| a.enum_constant.as_ref())
            .map(|n| n.as_str()),
        Some("ERROR")
    )
}

/// The set of opt-in marker simple names allowed at a use site inside `func`:
/// every simple name of every annotation on the enclosing function/method,
/// every class enclosing it, and the file — covering both
/// `@OptIn(Marker::class)` targets and direct propagation (the enclosing
/// declaration itself carries the marker annotation).
fn allowed_markers<'db>(
    db: &'db dyn Db,
    tree: &vlie_def::ItemTree,
    func: FunctionLoc<'db>,
) -> Vec<SmolStr> {
    let mut allowed = Vec::new();
    collect_markers(&tree.file_annotations, &mut allowed);

    let Some(loc) = func.item_loc(db) else {
        return allowed;
    };
    match tree.items.get(loc.top_level as usize) {
        Some(Item::Class(top)) => {
            let mut cls: &vlie_def::ClassItem = top;
            collect_markers(&cls.annotations, &mut allowed);
            for &idx in loc.nesting.iter() {
                let Some(MemberItem::Nested(inner)) = cls.members.get(idx as usize) else {
                    break;
                };
                cls = inner;
                collect_markers(&cls.annotations, &mut allowed);
            }
            let member_annotations: &[Annotation] = match func.class_member(db, tree) {
                Some(MemberItem::Method(m)) => &m.annotations,
                Some(MemberItem::Constructor(c)) => &c.annotations,
                _ => &[],
            };
            collect_markers(member_annotations, &mut allowed);
        }
        Some(Item::Function(f)) => {
            collect_markers(&f.annotations, &mut allowed);
        }
        _ => {}
    }
    allowed
}

/// Push every annotation's own simple name (propagation) and every
/// `@OptIn(Marker::class, ...)` class-literal target's simple name
/// (suppression) from `annotations` onto `out`.
fn collect_markers(annotations: &[Annotation], out: &mut Vec<SmolStr>) {
    for ann in annotations {
        out.push(SmolStr::new(ann.name.as_str()));
        for segments in ann.class_literal_args() {
            if let Some(last) = segments.last() {
                out.push(SmolStr::new(last.as_str()));
            }
        }
    }
}
