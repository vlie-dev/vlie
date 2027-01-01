// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places in one Java file that name a type or package by an import or a
//! package-qualified name, which the JPMS visibility checks inspect
//! (JLS 7.7.1, 7.7.2, 7.7.5), and the bodies whose expressions the
//! member-access checks walk.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::{directive_operand_segments, nameref_ident};

/// One import or package-qualified reference checked for JPMS visibility.
pub(super) enum VisibilitySite<'db> {
    /// An import or package-qualified reference resolved to a concrete type.
    Type {
        tid: TypeId<'db>,
        display_name: SmolStr,
        span: rowan::TextRange,
    },
    /// A package-on-demand import (`import sun.nio.ch.*;`).
    PackageStar {
        package: SmolStr,
        span: rowan::TextRange,
    },
}

/// Every body of `file` whose expressions are inferred: its functions, its
/// field initializers and its annotation bodies, which the qualified-name
/// pass and the member-access checks both walk.
pub(super) fn file_bodies<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> Vec<vlie_hir_queries::FunctionLoc<'db>> {
    vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, file))
        .chain(vlie_hir_queries::file_annotation_bodies(db, file))
        .collect()
}

/// Whether `segments` starts with the segments of `package` followed by at
/// least one type segment (`sun.nio.ch.DirectBuffer` for `sun.nio.ch`),
/// distinguishing unimported package-qualified references from simple or
/// imported-type-qualified references (`DirectBuffer`, `Outer.Inner`).
fn is_package_qualified(segments: &[SmolStr], package: &str) -> bool {
    if package.is_empty() {
        return false;
    }
    let mut matched = 0usize;
    for part in package.split('.') {
        if segments.get(matched).map(SmolStr::as_str) != Some(part) {
            return false;
        }
        matched += 1;
    }
    segments.len() > matched
}

/// The segments of `node` when it is a pure dotted name chain (`a.b.C`),
/// with no value primary such as `this`, `super` or a method call, in
/// source order, ignoring type-use annotations; `None` for any other
/// expression.
///
/// A chain nests one `FIELD_ACCESS_EXPR` per segment, so the walk follows
/// the qualifier in a loop: a recursion per segment would spend one stack
/// frame per name in the chain (REQ-9889).
fn dotted_name(node: &SyntaxNode) -> Option<Vec<SmolStr>> {
    let mut reversed: Vec<SmolStr> = Vec::new();
    let mut current = node.clone();
    loop {
        match current.kind() {
            SyntaxKind::FIELD_ACCESS_EXPR => {
                let mut qualifier = None;
                let mut selected = None;
                for child in current.children() {
                    match child.kind() {
                        SyntaxKind::ANNOTATION => {}
                        SyntaxKind::NAME_REF => selected = Some(nameref_ident(&child)?),
                        _ if qualifier.is_none() => qualifier = Some(child),
                        _ => return None,
                    }
                }
                reversed.push(selected?);
                current = qualifier?;
            }
            SyntaxKind::NAME_EXPR => {
                let mut names = Vec::new();
                for child in current.children() {
                    match child.kind() {
                        SyntaxKind::ANNOTATION => {}
                        SyntaxKind::NAME_REF => names.push(nameref_ident(&child)?),
                        _ => return None,
                    }
                }
                reversed.extend(names.into_iter().rev());
                break;
            }
            _ => return None,
        }
    }
    reversed.reverse();
    Some(reversed)
}

/// Collects the `NAME_REF` identifier segments of an `ANNOTATION` before `(`.
fn annotation_name_segments(node: &SyntaxNode) -> Vec<SmolStr> {
    let mut segments = Vec::new();
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_PAREN => break,
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(ident) = nameref_ident(&n) {
                    segments.push(ident);
                }
            }
            _ => {}
        }
    }
    segments
}

/// Resolve a slice of dotted `SmolStr` segments to a `TypeId` when it has at
/// least two segments.
fn resolve_segments<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    segments: &[SmolStr],
) -> Option<TypeId<'db>> {
    let (last, qualifier) = segments.split_last()?;
    if qualifier.is_empty() {
        return None;
    }
    let type_ref = vlie_item_tree::TypeRef::named(
        qualifier
            .iter()
            .map(|s| vlie_item_tree::Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        vlie_item_tree::Name::new(last.as_str()),
    );
    vlie_name_resolution::resolve_type_ref_to_id(db, fim, &type_ref)
}

/// The type a package-qualified name `segments` names, when it names one.
fn package_qualified_type<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    segments: &[SmolStr],
) -> Option<TypeId<'db>> {
    let tid = resolve_segments(db, fim, segments)?;
    is_package_qualified(segments, &tid.fqn(db).package).then_some(tid)
}

/// Build a `TypeRef::Named` from an import path (`[a, b, C]` → qualifier `a.b`,
/// name `C`) for resolution; `None` for an empty path.
fn import_type_ref(path: &[vlie_item_tree::Name]) -> Option<vlie_item_tree::TypeRef> {
    let (name, qualifier) = path.split_last()?;
    Some(vlie_item_tree::TypeRef::named(qualifier, name.clone()))
}

/// The type an import of `path` names, when it has a qualifier and resolves.
fn imported_type<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    path: &[vlie_item_tree::Name],
) -> Option<TypeId<'db>> {
    if path.len() < 2 {
        return None;
    }
    vlie_name_resolution::resolve_type_ref_to_id(db, fim, &import_type_ref(path)?)
}

/// Every import and package-qualified reference in `file` that JPMS
/// visibility checks inspect: single-type, static, and star imports;
/// package-qualified `CLASS_TYPE`, `ANNOTATION`, and `CLASS_LITERAL_EXPR`
/// nodes and constructor references, whose names JLS 6.5.1 classifies as
/// type names wherever they stand; the package-qualified services and
/// implementations a module declaration's `uses` and `provides` directives
/// name; and the package-qualified expression type
/// qualifiers inference finds in bodies, field initializers, and annotation
/// values (`InferenceResult::type_names`). A method reference's receiver is
/// an ambiguous name, which a local variable can shadow, so only inference
/// decides that it names a type.
pub(super) fn collect_visibility_sites<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    bodies: &[vlie_hir_queries::FunctionLoc<'db>],
) -> Vec<VisibilitySite<'db>> {
    let mut sites = Vec::new();
    let mut seen_starts: FxHashSet<rowan::TextSize> = FxHashSet::default();
    // Nested and overlapping names (`sun.nio.ch.Outer`, `sun.nio.ch.Outer.Inner`,
    // `sun.nio.ch.Outer.class`) start at one significant offset and are one site.
    let mut push_site = |site: VisibilitySite<'db>| {
        let span = match &site {
            VisibilitySite::Type { span, .. } | VisibilitySite::PackageStar { span, .. } => *span,
        };
        let start = vlie_parse_queries::positioning::significant_range(root, span).start();
        if seen_starts.insert(start) {
            sites.push(site);
        }
    };
    let last_name = |segments: &[SmolStr]| segments.last().cloned().unwrap_or_default();

    // 1. Imports: single-type, single-static, static-star, and type/package star.
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let spans = vlie_item_tree::LazyImportSpans::new(db, file);
    for (position, import) in tree.imports.iter().enumerate() {
        let span = || spans.get(position).span;
        match import {
            vlie_item_tree::ImportItem::Named { path, .. }
            | vlie_item_tree::ImportItem::StaticNamed { path, .. }
            | vlie_item_tree::ImportItem::StaticStar { path } => {
                if let Some(tid) = imported_type(db, fim, path) {
                    push_site(VisibilitySite::Type {
                        tid,
                        display_name: SmolStr::new(path.last().map_or("", |n| n.as_str())),
                        span: span(),
                    });
                }
            }
            vlie_item_tree::ImportItem::Star { path } => {
                if let Some(tid) = imported_type(db, fim, path) {
                    push_site(VisibilitySite::Type {
                        tid,
                        display_name: SmolStr::new(path.last().map_or("", |n| n.as_str())),
                        span: span(),
                    });
                } else if !path.is_empty() {
                    let package = path
                        .iter()
                        .map(|n| n.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    push_site(VisibilitySite::PackageStar {
                        package: SmolStr::new(package),
                        span: span(),
                    });
                }
            }
            vlie_item_tree::ImportItem::Module { .. } => {}
        }
    }

    // 2. Names JLS 6.5.1 classifies as type names by where they stand.
    for node in root.descendants() {
        let site = match node.kind() {
            SyntaxKind::CLASS_TYPE => {
                if node
                    .parent()
                    .is_some_and(|p| p.kind() == SyntaxKind::CLASS_TYPE)
                {
                    continue;
                }
                let type_ref = vlie_item_tree::java_type_ref(&node);
                let vlie_item_tree::TypeRef::Named {
                    qualifier, name, ..
                } = type_ref.unannotated()
                else {
                    continue;
                };
                if qualifier.is_empty() {
                    continue;
                }
                let mut segments: Vec<SmolStr> =
                    qualifier.iter().map(|n| SmolStr::new(n.as_str())).collect();
                segments.push(SmolStr::new(name.as_str()));
                Some((segments, node.text_range()))
            }
            SyntaxKind::ANNOTATION => Some((annotation_name_segments(&node), node.text_range())),
            SyntaxKind::CLASS_LITERAL_EXPR => node
                .children()
                .find(|c| c.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
                .and_then(|qualifier| dotted_name(&qualifier))
                .map(|segments| (segments, node.text_range())),
            // `a.b.C::new` names a class type (JLS 15.13); a method
            // reference's receiver is left to inference.
            SyntaxKind::METHOD_REF_EXPR if is_constructor_reference(&node) => node
                .children_with_tokens()
                .take_while(|e| e.kind() != SyntaxKind::COLON_COLON)
                .filter_map(|e| e.into_node())
                .find(|n| n.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
                .and_then(|qualifier| {
                    let range = qualifier.text_range();
                    dotted_name(&qualifier).map(|segments| (segments, range))
                }),
            _ => None,
        };
        let Some((segments, span)) = site else {
            continue;
        };
        if let Some(tid) = package_qualified_type(db, fim, &segments) {
            push_site(VisibilitySite::Type {
                tid,
                display_name: last_name(&segments),
                span,
            });
        }
    }

    // 3. The services and implementations a module declaration's `uses` and
    //    `provides ... with` directives name by a qualified name
    //    (JLS 7.7.3, 7.7.4), each of which javac attributes as a type name.
    for directive in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (keyword, operands) = directive_operand_segments(&directive);
        if !matches!(keyword.as_deref(), Some("uses" | "provides")) {
            continue;
        }
        for operand in operands {
            let Some(span) = operand
                .iter()
                .map(|(_, range)| *range)
                .reduce(|a, b| a.cover(b))
            else {
                continue;
            };
            let segments: Vec<SmolStr> = operand.into_iter().map(|(name, _)| name).collect();
            if let Some(tid) = package_qualified_type(db, fim, &segments) {
                push_site(VisibilitySite::Type {
                    tid,
                    display_name: last_name(&segments),
                    span,
                });
            }
        }
    }

    // 4. Body, field-initializer, and annotation-body expression qualifiers
    //    inference resolves to a type (e.g. `jdk.internal.misc.Unsafe.getUnsafe()`,
    //    a static field read, a method reference's receiver, or a class
    //    literal inside an annotation value).
    for &func in bodies {
        let inference = vlie_inference_bodies::inference(db, func);
        if !inference.has_extras() {
            continue;
        }
        let bwsm = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        for (id, _) in bwsm.body.exprs.iter() {
            let Some(type_name) = inference.type_name(id) else {
                continue;
            };
            let tid = type_name.type_id();
            let Some(Some(ptr)) = bwsm.source_map.expr_source(id) else {
                continue;
            };
            let Some(node) = ptr.node_in_file(root, body_base) else {
                continue;
            };
            let qualifier = match (type_name, node.kind()) {
                (vlie_hir_queries::TypeName::Type(_), SyntaxKind::FIELD_ACCESS_EXPR) => {
                    node.clone()
                }
                (vlie_hir_queries::TypeName::ClassLiteral(_), SyntaxKind::CLASS_LITERAL_EXPR) => {
                    let Some(q) = node
                        .children()
                        .find(|c| c.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
                    else {
                        continue;
                    };
                    q
                }
                _ => continue,
            };
            let Some(segments) = dotted_name(&qualifier) else {
                continue;
            };
            let fqn = tid.fqn(db);
            if is_package_qualified(&segments, &fqn.package) {
                let display_name = fqn
                    .class_path
                    .last()
                    .cloned()
                    .unwrap_or_else(|| last_name(&segments));
                push_site(VisibilitySite::Type {
                    tid,
                    display_name,
                    span: node.text_range(),
                });
            }
        }
    }

    sites
}

/// Whether a method reference is a constructor reference, `T::new`.
fn is_constructor_reference(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .skip_while(|c| c.kind() != SyntaxKind::COLON_COLON)
        .any(|c| c.kind() == SyntaxKind::NEW_KW)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain `a.a. ... .a` of `depth` field accesses over one name, built
    /// without the parser, whose own nesting budget would stop far sooner.
    fn chain(depth: usize) -> rowan::GreenNode {
        let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
        let mut builder = rowan::GreenNodeBuilder::new();
        for _ in 0..depth {
            builder.start_node(raw(SyntaxKind::FIELD_ACCESS_EXPR));
        }
        builder.start_node(raw(SyntaxKind::NAME_EXPR));
        builder.start_node(raw(SyntaxKind::NAME_REF));
        builder.token(raw(SyntaxKind::IDENT), "a");
        builder.finish_node();
        builder.finish_node();
        for _ in 0..depth {
            builder.token(raw(SyntaxKind::DOT), ".");
            builder.start_node(raw(SyntaxKind::NAME_REF));
            builder.token(raw(SyntaxKind::IDENT), "a");
            builder.finish_node();
            builder.finish_node();
        }
        builder.finish()
    }

    /// REQ-9889: the walk of a dotted name spends no stack per segment, so a
    /// chain ten thousand names long, five times the nesting the parser
    /// allows, reads on a thread with a 256 KiB stack, a fraction of a
    /// default thread's.
    #[test]
    fn a_deep_dotted_name_reads_without_recursion() {
        const DEPTH: usize = 10_000;
        // Building and dropping a green tree recurse once per level inside
        // `rowan`, so both run on a thread with the stack analysis threads
        // get, and only the walk runs on the small one.
        let analysis = |job: Box<dyn FnOnce() -> Option<rowan::GreenNode> + Send>| {
            std::thread::Builder::new()
                .stack_size(vlie_runtime::depth::stack_size())
                .spawn(job)
                .unwrap()
                .join()
                .unwrap()
        };
        let green = analysis(Box::new(|| Some(chain(DEPTH)))).unwrap();
        let green = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let root = SyntaxNode::new_root(green.clone());
                let segments = dotted_name(&root).map(|s| s.len());
                drop(root);
                (green, segments)
            })
            .unwrap()
            .join()
            .map(|(green, segments)| {
                assert_eq!(segments, Some(DEPTH + 1));
                green
            })
            .unwrap();
        analysis(Box::new(move || {
            drop(green);
            None
        }));
    }

    /// A chain with a value primary in it, a call or `this`, is no name.
    #[test]
    fn a_chain_through_a_value_is_no_dotted_name() {
        let parsed = vlie_parse_queries::parse_java(
            "class C { Object o = this.a.b; Object p = a.b.c; }",
            vlie_parse_queries::ParseMode::Full,
        );
        let names: Vec<Option<Vec<SmolStr>>> = SyntaxNode::new_root(parsed.green().clone())
            .descendants()
            .filter(|n| {
                n.kind() == SyntaxKind::FIELD_ACCESS_EXPR
                    && n.parent()
                        .is_some_and(|p| p.kind() != SyntaxKind::FIELD_ACCESS_EXPR)
            })
            .map(|n| dotted_name(&n))
            .collect();
        assert_eq!(
            names,
            [
                None,
                Some(vec![
                    SmolStr::new("a"),
                    SmolStr::new("b"),
                    SmolStr::new("c")
                ])
            ]
        );
    }
}
