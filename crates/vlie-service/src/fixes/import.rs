// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import candidates for unresolved names (`AddImport`, SPC-0370): types and
//! Kotlin typealiases in type positions (`K06001`), and additionally Kotlin
//! top-level functions, properties, and receiver-compatible extensions at
//! use sites (`K06004`), filtered by use-site shape and call applicability.

use rowan::TextRange;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{DiagnosticKind, SyntaxKind};
use vlie_hir::{ExprId, FunctionLoc};
use vlie_infer::ExtensionKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_types::{Nullability, Type};

use crate::callables::{CallableLookup, CallableTarget, KotlinCallable, kotlin_callables};
use crate::importable;
use crate::navigation::file_package;

/// One import candidate for an unresolved name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ImportCandidate {
    /// The qualified name to import or qualify with.
    pub(super) fqn: SmolStr,
    /// Whether the use site can be written as a qualified name on a clash.
    /// Kotlin extensions cannot be qualified at the call site.
    pub(super) qualifiable: bool,
}

/// The importable declarations named `name` that can resolve a diagnostic of
/// `kind` at `range` in `file`, sorted by qualified name without repeats.
pub(super) fn import_candidates(
    db: &dyn Db,
    file: SourceFile,
    root: Option<&SyntaxNode>,
    kind: DiagnosticKind,
    range: TextRange,
    name: &str,
) -> Vec<ImportCandidate> {
    let own_package = file_package(db, file);
    let kotlin = file.language(db).is_kotlin();
    let mut found: Vec<ImportCandidate> = Vec::new();

    if kotlin && kind == DiagnosticKind::KUnresolvedReference {
        if let Some(root) = root {
            let site = classify_site(db, file, root, range, name);
            match site.receiver {
                ReceiverSite::Explicit(Some((func, ty))) => {
                    collect_explicit_extensions(
                        db,
                        file,
                        &own_package,
                        func,
                        ty,
                        site.shape,
                        name,
                        &mut found,
                    );
                    return dedup_candidates(found);
                }
                ReceiverSite::Explicit(None) => {
                    // An explicit receiver whose type is unknown or a type name
                    // cannot be fixed by importing a top-level declaration.
                    return Vec::new();
                }
                ReceiverSite::Bare => {
                    collect_types(db, file, &own_package, name, &mut found);
                    collect_bare_callables(
                        db,
                        file,
                        Some(root),
                        &own_package,
                        range,
                        site.shape,
                        name,
                        &mut found,
                    );
                    return dedup_candidates(found);
                }
            }
        }
        collect_types(db, file, &own_package, name, &mut found);
        collect_bare_callables(
            db,
            file,
            None,
            &own_package,
            range,
            UseShape::Value,
            name,
            &mut found,
        );
        return dedup_candidates(found);
    }

    collect_types(db, file, &own_package, name, &mut found);
    if kotlin && kind == DiagnosticKind::KUnresolvedTypeRef {
        collect_typealiases(db, file, &own_package, name, &mut found);
    }
    dedup_candidates(found)
}

/// Sort candidates by qualified name and merge duplicates, keeping
/// `qualifiable = true` if any candidate for the same FQN is qualifiable.
fn dedup_candidates(mut found: Vec<ImportCandidate>) -> Vec<ImportCandidate> {
    found.sort_by(|a, b| a.fqn.cmp(&b.fqn));
    let mut deduped: Vec<ImportCandidate> = Vec::with_capacity(found.len());
    for candidate in found {
        if let Some(last) = deduped.last_mut()
            && last.fqn == candidate.fqn
        {
            last.qualifiable |= candidate.qualifiable;
        } else {
            deduped.push(candidate);
        }
    }
    deduped
}

/// Workspace and classpath types named `name` that `file` can import,
/// excluding unnamed packages and top-level types of `file`'s own package.
fn collect_types(
    db: &dyn Db,
    file: SourceFile,
    own_package: &str,
    name: &str,
    out: &mut Vec<ImportCandidate>,
) {
    for symbol in crate::workspace_symbols::workspace_types(db) {
        if symbol.name != name {
            continue;
        }
        let Some(source) = db.lookup_file(symbol.file) else {
            continue;
        };
        // A top-level type's container is its package.
        let package = file_package(db, source);
        let top_level = symbol.container == package;
        if package.is_empty()
            || (top_level && package == own_package)
            || !importable::workspace_type_is_importable(db, file, symbol, &package)
        {
            continue;
        }
        out.push(ImportCandidate {
            fqn: format_smolstr!("{}.{name}", symbol.container),
            qualifiable: true,
        });
    }
    let classpath = importable::classpath_types(db);
    let start = classpath.partition_point(|ty| ty.simple.as_str() < name);
    for ty in classpath[start..].iter().take_while(|ty| ty.simple == name) {
        if ty.package.is_empty() || (ty.is_top_level() && ty.package == own_package) {
            continue;
        }
        if importable::classpath_type_is_nameable(db, file, &ty.fqn) {
            out.push(ImportCandidate {
                fqn: ty.fqn.clone(),
                qualifiable: true,
            });
        }
    }
}

/// Top-level Kotlin typealiases named `name` in other packages.
fn collect_typealiases(
    db: &dyn Db,
    file: SourceFile,
    own_package: &str,
    name: &str,
    out: &mut Vec<ImportCandidate>,
) {
    for found in kotlin_callables(db, file, CallableLookup::Name(name)) {
        if !matches!(found.target, CallableTarget::TypeAlias(_))
            || found.package.is_empty()
            || found.package == own_package
        {
            continue;
        }
        out.push(ImportCandidate {
            fqn: format_smolstr!("{}.{}", found.package, found.name),
            qualifiable: true,
        });
    }
}

/// Top-level Kotlin functions, properties, typealiases, and implicit-receiver
/// extensions named `name` for a bare `K06004` site, filtered by `shape`.
#[expect(
    clippy::too_many_arguments,
    reason = "carries database, file, syntax root, package, site range, shape, name, and output"
)]
fn collect_bare_callables<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: Option<&SyntaxNode>,
    own_package: &str,
    range: TextRange,
    shape: UseShape<'db>,
    name: &str,
    out: &mut Vec<ImportCandidate>,
) {
    let mut non_extensions = Vec::new();
    let mut extensions = Vec::new();
    for found in kotlin_callables(db, file, CallableLookup::Name(name)) {
        if found.package.is_empty() || found.package == own_package {
            continue;
        }
        if matches!(found.target, CallableTarget::TypeAlias(_)) {
            out.push(ImportCandidate {
                fqn: format_smolstr!("{}.{}", found.package, found.name),
                qualifiable: true,
            });
            continue;
        }
        let Some(target) = extension_target(&found) else {
            continue;
        };
        if !shape.allows_kind(target.1) {
            continue;
        }
        if found.is_extension {
            extensions.push((found, target));
        } else {
            non_extensions.push((found, target));
        }
    }

    if !non_extensions.is_empty() {
        match shape {
            UseShape::Call(Some((func, call))) => {
                let targets: Vec<_> = non_extensions.iter().map(|(_, target)| *target).collect();
                let accepted =
                    vlie_infer::callables_applicable_to_call(db, func, call, None, &targets);
                for ((found, _), matched) in non_extensions.into_iter().zip(accepted) {
                    if matched {
                        out.push(ImportCandidate {
                            fqn: format_smolstr!("{}.{}", found.package, found.name),
                            qualifiable: true,
                        });
                    }
                }
            }
            _ => {
                for (found, _) in non_extensions {
                    out.push(ImportCandidate {
                        fqn: format_smolstr!("{}.{}", found.package, found.name),
                        qualifiable: true,
                    });
                }
            }
        }
    }

    if extensions.is_empty() {
        return;
    }
    let Some(root) = root else {
        return;
    };
    let Some((func, receivers)) = implicit_receivers_at(db, file, root, range) else {
        return;
    };
    let targets: Vec<_> = extensions.iter().map(|(_, target)| *target).collect();
    let mut accepted = vec![false; extensions.len()];
    for receiver in receivers {
        let matches = match shape {
            UseShape::Call(Some((call_func, call))) if call_func == func => {
                vlie_infer::callables_applicable_to_call(db, func, call, Some(receiver), &targets)
            }
            _ => vlie_infer::extensions_accepting(db, func, receiver, &targets),
        };
        for (slot, matched) in accepted.iter_mut().zip(matches) {
            *slot |= matched;
        }
    }
    for ((found, _), matched) in extensions.into_iter().zip(accepted) {
        if matched {
            out.push(ImportCandidate {
                fqn: format_smolstr!("{}.{}", found.package, found.name),
                qualifiable: false,
            });
        }
    }
}

/// Extensions named `name` whose receiver (and call shape when invoked)
/// accepts `ty` at an explicit-receiver `K06004` site.
#[expect(
    clippy::too_many_arguments,
    reason = "carries database, file, package, body, receiver type, site shape, name, and output"
)]
fn collect_explicit_extensions<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    own_package: &str,
    func: FunctionLoc<'db>,
    ty: Type<'db>,
    shape: UseShape<'db>,
    name: &str,
    out: &mut Vec<ImportCandidate>,
) {
    let extensions: Vec<_> =
        kotlin_callables(db, file, CallableLookup::Extension { receiver: ty, name })
            .into_iter()
            .filter(|found| {
                found.is_extension && !found.package.is_empty() && found.package != own_package
            })
            .filter_map(|found| {
                let target = extension_target(&found)?;
                shape.allows_kind(target.1).then_some((found, target))
            })
            .collect();
    if extensions.is_empty() {
        return;
    }
    let targets: Vec<_> = extensions.iter().map(|(_, target)| *target).collect();
    let accepted = match shape {
        UseShape::Call(Some((call_func, call))) if call_func == func => {
            vlie_infer::callables_applicable_to_call(db, func, call, Some(ty), &targets)
        }
        _ => vlie_infer::extensions_accepting(db, func, ty, &targets),
    };
    for ((found, _), matched) in extensions.into_iter().zip(accepted) {
        if matched {
            out.push(ImportCandidate {
                fqn: format_smolstr!("{}.{}", found.package, found.name),
                qualifiable: false,
            });
        }
    }
}

fn extension_target<'db>(
    found: &KotlinCallable<'db>,
) -> Option<(vlie_hir::MemberId<'db>, ExtensionKind)> {
    match found.target {
        CallableTarget::Function(member) => Some((member, ExtensionKind::Function)),
        CallableTarget::Property(member) => Some((member, ExtensionKind::Property)),
        CallableTarget::TypeAlias(_) => None,
    }
}

/// How the unresolved reference at a `K06004` site is used.
#[derive(Copy, Clone)]
enum UseShape<'db> {
    /// Invoked as a call (`f(...)`, `f {}`, `r.f(...)`, `a f b`, `a + b`, `a[i]`).
    Call(Option<(FunctionLoc<'db>, ExprId<'db>)>),
    /// Read as a value or property (`x`, `r.x`), not invoked.
    Value,
    /// Referenced via `::` (`::f`, `r::f`).
    CallableRef,
}

impl UseShape<'_> {
    /// Whether a callable of `kind` is syntactically eligible for this use shape.
    fn allows_kind(self, kind: ExtensionKind) -> bool {
        match self {
            // A plain function cannot be read as a bare value without `()` or `::`.
            UseShape::Value => kind == ExtensionKind::Property,
            UseShape::Call(_) | UseShape::CallableRef => true,
        }
    }
}

/// Whether a `K06004` site has an explicit receiver expression.
enum ReceiverSite<'db> {
    /// No explicit receiver (bare call or bare name).
    Bare,
    /// Explicit receiver (`recv.name`, `recv?.name`, `recv infix rhs`,
    /// `recv + rhs`, `recv[i]`, `recv::name`), with its enclosing body and
    /// effective receiver type when known.
    Explicit(Option<(FunctionLoc<'db>, Type<'db>)>),
}

struct UseSite<'db> {
    receiver: ReceiverSite<'db>,
    shape: UseShape<'db>,
}

/// Classify `range` in `root` by its receiver and use-site shape.
///
/// Real `K06004` diagnostics span either the whole call/dot expression
/// (`list.toList()`, `helper()`, `text.head`) or a single name token.
fn classify_site<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    range: TextRange,
    name: &str,
) -> UseSite<'db> {
    let node = match root.covering_element(range) {
        rowan::NodeOrToken::Node(node) => node,
        rowan::NodeOrToken::Token(token) => match token.parent() {
            Some(parent) => parent,
            None => {
                return UseSite {
                    receiver: ReceiverSite::Bare,
                    shape: UseShape::Value,
                };
            }
        },
    };
    let mut node = node;
    if node.kind() == SyntaxKind::KT_NAME_REF
        && let Some(parent) = node.parent()
    {
        node = parent;
    }

    // For a safe-navigated call (`recv?.name()`), inference may report the
    // unresolved member `name` on the receiver's range because the inner
    // `Expr::Call` carries no CST pointer of its own. Step up to the
    // enclosing `KT_SAFE_ACCESS_EXPR` when its member name matches `name`.
    let mut stepped_to_member = false;
    if let Some(parent) = node.parent()
        && matches!(
            parent.kind(),
            SyntaxKind::KT_SAFE_ACCESS_EXPR | SyntaxKind::KT_DOT_EXPR
        )
        && parent.first_child().as_ref() == Some(&node)
        && parent
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            .is_some_and(|member| member.text() == name)
        && node.text() != name
    {
        node = parent;
        stepped_to_member = true;
    }

    // If the covering node is a `KT_CALL_EXPR` (e.g. `list.toList()` or
    // `helper()`), unwrap to its callee node for receiver inspection while
    // keeping the outer call node for call-applicability checking.
    if node.kind() == SyntaxKind::KT_CALL_EXPR {
        let mut outer_call = node;
        while let Some(parent) = outer_call.parent() {
            if parent.kind() == SyntaxKind::KT_CALL_EXPR
                && parent.first_child().as_ref() == Some(&outer_call)
            {
                outer_call = parent;
            } else {
                break;
            }
        }
        let mut callee = outer_call.clone();
        while callee.kind() == SyntaxKind::KT_CALL_EXPR {
            match callee.first_child() {
                Some(child) => callee = child,
                None => break,
            }
        }
        let receiver = explicit_receiver_of_node(db, file, &callee, None);
        let shape = UseShape::Call(lowered_expr_in_file(db, file, &outer_call));
        return UseSite { receiver, shape };
    }

    let token_range = (!stepped_to_member).then_some(range);
    let receiver = explicit_receiver_of_node(db, file, &node, token_range);
    let shape = use_shape(db, file, &node);
    UseSite { receiver, shape }
}

/// Inspect `node` for an explicit receiver (`recv.name`, `recv?.name`,
/// `recv infix rhs`, `recv + rhs`, `recv[i]`, `recv::name`).
///
/// When `token_range` is `Some` (a token-level range), verify that the
/// receiver ends at or before `token_range.start()` so a diagnostic on the
/// receiver itself (`missing.foo()`) stays `Bare`.
fn explicit_receiver_of_node<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
    token_range: Option<TextRange>,
) -> ReceiverSite<'db> {
    let is_receiver_expr = matches!(
        node.kind(),
        SyntaxKind::KT_DOT_EXPR
            | SyntaxKind::KT_SAFE_ACCESS_EXPR
            | SyntaxKind::KT_INFIX_EXPR
            | SyntaxKind::KT_BINARY_EXPR
            | SyntaxKind::KT_INDEX_EXPR
            | SyntaxKind::KT_CALLABLE_REF
    );
    if !is_receiver_expr {
        return ReceiverSite::Bare;
    }
    let Some(receiver) = node.first_child() else {
        return ReceiverSite::Bare;
    };
    if let Some(range) = token_range
        && range.end() <= receiver.text_range().end()
    {
        return ReceiverSite::Bare;
    }
    if receiver.kind() == SyntaxKind::KT_SUPER_EXPR {
        return ReceiverSite::Explicit(None);
    }
    let is_safe = node.kind() == SyntaxKind::KT_SAFE_ACCESS_EXPR;
    ReceiverSite::Explicit(infer_receiver_type(db, file, &receiver, is_safe))
}

fn use_shape<'db>(db: &'db dyn Db, file: SourceFile, node: &SyntaxNode) -> UseShape<'db> {
    match node.kind() {
        SyntaxKind::KT_CALLABLE_REF => UseShape::CallableRef,
        SyntaxKind::KT_INFIX_EXPR
        | SyntaxKind::KT_BINARY_EXPR
        | SyntaxKind::KT_INDEX_EXPR
        | SyntaxKind::KT_UNARY_EXPR => UseShape::Call(lowered_expr_in_file(db, file, node)),
        _ => {
            let mut current = node.clone();
            let mut call_node = None;
            while let Some(parent) = current.parent() {
                if parent.kind() == SyntaxKind::KT_CALL_EXPR
                    && parent.first_child().as_ref() == Some(&current)
                {
                    call_node = Some(parent.clone());
                    current = parent;
                } else {
                    break;
                }
            }
            match call_node {
                Some(call) => UseShape::Call(lowered_expr_in_file(db, file, &call)),
                None => UseShape::Value,
            }
        }
    }
}

/// Infer the effective type of an explicit receiver expression, unwrapping
/// top-level nullability for safe-access (`?.`) calls.
fn infer_receiver_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    is_safe: bool,
) -> Option<(FunctionLoc<'db>, Type<'db>)> {
    let (func, expr) = lowered_expr_in_file(db, file, receiver)?;
    let inference = vlie_infer::inference(db, func);
    if inference.named_type(expr).is_some() {
        return None;
    }
    let ty = inference.expr_types.get(expr)?;
    if ty.has_error(db) {
        return None;
    }
    let ty = if is_safe {
        ty.with_top_nullability(db, Nullability::NotNull)
    } else {
        ty
    };
    Some((func, ty))
}

/// The authoritative implicit receivers in scope at a bare `K06004` site,
/// obtained from `vlie_infer::implicit_receivers_at`.
fn implicit_receivers_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    range: TextRange,
) -> Option<(FunctionLoc<'db>, Vec<Type<'db>>)> {
    let gap = TextRange::empty(range.start());
    let cursor = crate::cursor_scope::cursor_scope(db, file, root, gap)?;
    let inferred = vlie_infer::inference(db, cursor.func);
    let receivers = vlie_infer::implicit_receivers_at(db, cursor.func, cursor.scope, &inferred);
    (!receivers.is_empty()).then_some((cursor.func, receivers))
}

pub(crate) fn lowered_expr_in_file<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Option<(FunctionLoc<'db>, ExprId<'db>)> {
    let core = core_range(node);
    for func in crate::cursor_scope::bodies_at(db, file, node) {
        if let Some(expr) = lowered_expr(db, func, core) {
            return Some((func, expr));
        }
    }
    None
}

/// The source range of `node` without leading trivia.
fn core_range(node: &SyntaxNode) -> TextRange {
    let start = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or(node.text_range().start(), |t| t.text_range().start());
    TextRange::new(start, node.text_range().end())
}

/// The lowered expression of `func` matching `core`.
fn lowered_expr<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    core: TextRange,
) -> Option<ExprId<'db>> {
    let body = vlie_hir::function_body(db, func);
    let body_base = vlie_hir::body_base_offset(db, func);
    body.source_map
        .expr_sources()
        .filter(|(ptr, _)| {
            ptr.file_range(body_base).end() == core.end()
                && ptr.file_range(body_base).contains_range(core)
        })
        .min_by_key(|(ptr, _)| ptr.file_range(body_base).len())
        .map(|(_, &expr)| expr)
}
