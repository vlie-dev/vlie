// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Service type resolution and provider checks in module descriptors.

use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::syntax::{
    directive_operand_segments, directive_operands, first_operand_range, split_operands,
};
use super::{ModuleGraph, visibility};

/// `J06001` and `J06007` for each type a `uses` or `provides ... with`
/// directive names that resolves to no type, as javac attributes those names
/// (JLS 7.7.3, 7.7.4, 6.5.5): a simple name, a member type of a type that
/// exists, and a type of a package that exists are `J06007`, at the name
/// javac reports `cant.resolve` or `cant.resolve.location` for, and a
/// qualifier that is neither a type nor an existing package is `J06001`, at
/// the qualifier javac reports `doesnt.exist` for.
pub(super) fn emit_unresolved_service_types(
    db: &dyn Db,
    file: SourceFile,
    body: &SyntaxNode,
    out: &mut Vec<Diagnostic>,
) {
    let fim = vlie_name_resolution::import_map::file_import_map(db, file);
    let resolves = |segments: &[(SmolStr, rowan::TextRange)]| {
        let names: Vec<&str> = segments.iter().map(|(name, _)| name.as_str()).collect();
        vlie_name_resolution::resolve_type_ref_to_id(db, &fim, &named_ref(&names.join(".")))
            .is_some()
    };
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operand_segments(&directive);
        if !matches!(kw.as_deref(), Some("uses" | "provides")) {
            continue;
        }
        for segments in operands {
            let Some((last, qualifier)) = segments.split_last() else {
                continue;
            };
            if resolves(&segments) {
                continue;
            }
            let qualifier_is_type = (1..=qualifier.len()).any(|end| resolves(&qualifier[..end]));
            let package: Vec<&str> = qualifier.iter().map(|(name, _)| name.as_str()).collect();
            let package = package.join(".");
            // javac reports a qualified name at the `.` before its last
            // segment, the position of its field-access tree.
            let dot = directive
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::DOT && t.text_range().end() <= last.1.start())
                .last()
                .filter(|_| !qualifier.is_empty())
                .map(|t| t.text_range().start());
            // javac names a missing package only when no type of it has been
            // read, and never a package whose simple name is `java`
            // (`Resolve.SymbolNotFoundError.getDiagnostic`); attributing a
            // directive reads no subpackage first, so a package exists when
            // it declares a type itself.
            let package_exists = qualifier.last().is_some_and(|(simple, _)| simple == "java")
                || vlie_declaration_index::package_declares_types(db, &package);
            let diagnostic = if qualifier.is_empty() || qualifier_is_type || package_exists {
                Diagnostic::with_args(DiagnosticKind::UnresolvedTypeRef, last.1, [last.0.clone()])
            } else {
                let range = qualifier
                    .iter()
                    .map(|(_, range)| *range)
                    .reduce(|a, b| a.cover(b))
                    .unwrap_or(last.1);
                Diagnostic::with_args(
                    DiagnosticKind::UnresolvedQualifierSegment,
                    range,
                    [SmolStr::new(package)],
                )
            };
            out.push(match dot {
                Some(dot) => diagnostic.with_reported_at(dot),
                None => diagnostic,
            });
        }
    }
}

/// The service rules of JLS 7.7.3 and 7.7.4: a `uses` service is no enum
/// (J25028), and each `provides S with Impl` names a type of this module
/// (J25029) that, unless it declares a public static `provider()` method, is
/// a concrete subtype of `S` (J25010) and a public top-level or static
/// member class (J25032, J04008) with a public no-argument constructor
/// (J25030, J25031). An unresolved service or implementation is skipped,
/// and so is one the module can't see: javac reports the inaccessible
/// package where the name stands and checks no rule over the erroneous type.
pub(super) fn emit_invalid_service<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    body: &SyntaxNode,
    graph: &ModuleGraph,
    inaccessible: &visibility::ReportedVisibility<'db>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_inference_bodies::SubtypeChecker;
    let fim = vlie_name_resolution::import_map::file_import_map(db, file);
    let mut checker = SubtypeChecker::new(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db)),
    );

    let own_module = graph.owning_module_index(db, file);
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() == Some("uses") {
            // J25028 — a service is an interface or a class, never an enum.
            if let Some(service) = operands.first()
                && let Some(tid) =
                    vlie_name_resolution::resolve_type_ref_to_id(db, &fim, &named_ref(service))
                && !inaccessible.types.contains(&tid)
                && vlie_declaration_index::type_decl_from(db, file.file_id(db), tid).kind(db)
                    == DeclKind::Enum
            {
                let at = first_operand_range(&directive).unwrap_or_else(|| directive.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ServiceIsEnum,
                    at,
                    [service.clone()],
                ));
            }
            continue;
        }
        if kw.as_deref() != Some("provides") {
            continue;
        }
        let Some((service, impls)) = split_operands(&operands) else {
            continue;
        };
        let Some(svc_tid) =
            vlie_name_resolution::resolve_type_ref_to_id(db, &fim, &named_ref(&service))
        else {
            continue; // unresolved service → skip (conservative)
        };
        if inaccessible.types.contains(&svc_tid) {
            continue;
        }
        let impl_ranges = provided_implementation_ranges(&directive);
        for (index, impl_name) in impls.iter().enumerate() {
            let Some(impl_tid) =
                vlie_name_resolution::resolve_type_ref_to_id(db, &fim, &named_ref(impl_name))
            else {
                continue; // unresolved impl → skip
            };
            if inaccessible.types.contains(&impl_tid) {
                continue;
            }
            let at = impl_ranges
                .get(index)
                .copied()
                .unwrap_or_else(|| directive.text_range());
            // J25029 — a provider is a type of the module that provides it.
            // A source file in no module is a layout the compilation rejects
            // on its own, so only a class file or another named module's
            // file is reported.
            let in_module = match impl_tid.origin(db) {
                DeclOrigin::Source(impl_file) => db
                    .lookup_file(impl_file)
                    .and_then(|sf| graph.owning_module_index(db, sf))
                    .is_none_or(|owner| Some(owner) == own_module),
                _ => false,
            };
            if !in_module {
                let keyword = directive
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map_or_else(|| directive.text_range(), |t| t.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ServiceImplementationNotInModule,
                    keyword,
                    [impl_name.clone()],
                ));
            }
            let class = source_class_item(db, impl_tid);
            // A provider with a public static `provider()` method is created
            // through it, which waives the constructor and subtype rules for
            // the class, and asks instead that the method return a subtype of
            // the service (J25039).
            let provider_method = class.as_ref().and_then(|c| {
                c.members.iter().find_map(|m| match m {
                    vlie_item_tree::MemberItem::Method(f)
                        if f.name.as_str() == "provider"
                            && f.params.is_empty()
                            && f.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                            && f.visibility == vlie_item_tree::Visibility::Public =>
                    {
                        Some(f)
                    }
                    _ => None,
                })
            });
            if let Some(method) = provider_method {
                let returned = method.return_type.as_ref().and_then(|ret| {
                    let DeclOrigin::Source(impl_file) = impl_tid.origin(db) else {
                        return None;
                    };
                    let impl_sf = db.lookup_file(impl_file)?;
                    let impl_fim = vlie_name_resolution::import_map::file_import_map(db, impl_sf);
                    vlie_name_resolution::resolve_type_ref_to_id(db, &impl_fim, ret)
                });
                if let Some(returned) = returned
                    && returned != svc_tid
                    && !is_subtype_id(db, &mut checker, returned, svc_tid)
                {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::ProviderMethodReturnNotService,
                        at,
                        [impl_name.clone(), service.clone()],
                    ));
                }
                continue;
            }
            let decl = vlie_declaration_index::type_decl_from(db, file.file_id(db), impl_tid);
            let is_abstract_kind = matches!(
                decl.kind(db),
                DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
            ) || decl
                .modifiers(db)
                .contains(vlie_item_tree::Modifiers::ABSTRACT);
            let is_subtype =
                impl_tid == svc_tid || is_subtype_id(db, &mut checker, impl_tid, svc_tid);
            if is_abstract_kind || !is_subtype {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::InvalidServiceImplementation,
                    at,
                    [impl_name.clone(), service.clone()],
                ));
            }
            let Some(class) = class else {
                continue;
            };
            if is_abstract_kind || !in_module {
                continue;
            }
            // J25032, J04008, J25030, J25031 — the service loader creates a
            // provider through its public no-argument constructor, so the
            // provider is a public top-level or static member class that has
            // one, javac reporting the first rule broken.
            let fault = if decl.is_inner_class(db) {
                Some(DiagnosticKind::ServiceImplementationIsInner)
            } else if class.visibility != vlie_item_tree::Visibility::Public {
                Some(DiagnosticKind::ServiceImplementationNotPublic)
            } else {
                let constructors: Vec<&vlie_item_tree::ConstructorItem> = class
                    .members
                    .iter()
                    .filter_map(|m| match m {
                        vlie_item_tree::MemberItem::Constructor(c) => Some(c),
                        _ => None,
                    })
                    .collect();
                match constructors.iter().find(|c| c.params.is_empty()) {
                    _ if constructors.is_empty() => None,
                    None => Some(DiagnosticKind::ServiceImplementationWithoutNoArgsConstructor),
                    Some(c) if c.visibility != vlie_item_tree::Visibility::Public => {
                        Some(DiagnosticKind::ServiceImplementationConstructorNotPublic)
                    }
                    Some(_) => None,
                }
            };
            if let Some(kind) = fault {
                out.push(Diagnostic::with_args(kind, at, [impl_name.clone()]));
            }
        }
    }
}

/// The range of each implementation a `provides ... with` lists, in order.
fn provided_implementation_ranges(directive: &SyntaxNode) -> Vec<rowan::TextRange> {
    let mut ranges: Vec<rowan::TextRange> = Vec::new();
    let mut listing = false;
    let mut open = false;
    for child in directive.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "with" => {
                listing = true;
            }
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA => open = false,
            rowan::NodeOrToken::Node(n) if listing && n.kind() == SyntaxKind::NAME_REF => {
                match ranges.last_mut() {
                    Some(last) if open => *last = last.cover(n.text_range()),
                    _ => {
                        ranges.push(n.text_range());
                        open = true;
                    }
                }
            }
            _ => {}
        }
    }
    ranges
}

/// The item-tree class of `tid` when a source file declares it.
fn source_class_item(
    db: &dyn Db,
    tid: vlie_salsa::TypeId<'_>,
) -> Option<vlie_item_tree::ClassItem> {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return None;
    };
    let sf = db.lookup_file(file)?;
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let loc = vlie_declaration_index::locate_class_path(tree, &tid.fqn(db).class_path)?;
    vlie_declaration_index::navigate_class_item(tree, &loc).cloned()
}

/// A bare `TypeRef::Named` for resolution.
fn named_ref(name: &str) -> vlie_item_tree::TypeRef {
    // A directive names a type by its qualified name, `p.q.Impl`, so the
    // qualifier and the simple name go apart, as source lookup reads them.
    let mut segments: Vec<&str> = name.split('.').collect();
    let simple = segments.pop().unwrap_or(name);
    vlie_item_tree::TypeRef::named(
        segments
            .into_iter()
            .map(vlie_item_tree::Name::new)
            .collect::<Vec<_>>(),
        vlie_item_tree::Name::new(simple),
    )
}

/// Whether `sub` is a subtype of `sup`, comparing bare nominal types by id.
fn is_subtype_id<'db>(
    db: &'db dyn Db,
    checker: &mut vlie_inference_bodies::SubtypeChecker<'db>,
    sub: vlie_salsa::TypeId<'db>,
    sup: vlie_salsa::TypeId<'db>,
) -> bool {
    let mk = |t: vlie_salsa::TypeId<'db>| {
        vlie_type_model::Type::new(
            db,
            vlie_type_model::TypeKind::Applied {
                base: t,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        )
    };
    checker.is_subtype(mk(sub), mk(sup))
}
