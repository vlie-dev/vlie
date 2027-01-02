// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Redeclaration & conflict semantic checks (theme `EJ05`).
//!
//! Most decisions are structural over the CST: type declarations sharing
//! an enclosing scope and simple name collide. The signature comparison
//! pairs written declarations with their resolved member parameter types.

mod members;
mod signatures;

pub use members::{MemberRedeclarationCheck, bound_cycle_roots};
pub use signatures::{DeclarationSignatures, written_signature};

use std::collections::hash_map::Entry;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_header;
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::common::ident_text;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The Java type-declaration syntax kinds that introduce a named type into
/// their enclosing scope.
pub(super) const TYPE_DECL_KINDS: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
];

/// J05002 — two type declarations in the same enclosing scope share a simple
/// name (`class A {} class A {}`, or two nested types named `Inner` in one
/// body, JLS 8.1, 9.1).
pub struct RedeclarationCheck;

impl SemanticCheck for RedeclarationCheck {
    fn name(&self) -> &'static str {
        "RedeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::TypeAlreadyDefinedInUnit]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RedeclarationVisitor::default())
    }
}

#[derive(Default)]
struct RedeclarationVisitor {
    first: FxHashMap<(u32, String), rowan::TextRange>,
}

impl SemanticVisitor for RedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        TYPE_DECL_KINDS
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            return;
        };
        let Some(name) = ident_text(&name_node) else {
            return;
        };
        let scope = node
            .parent()
            .map(|p| u32::from(p.text_range().start()))
            .unwrap_or(0);
        match self.first.entry((scope, name.clone())) {
            Entry::Vacant(slot) => {
                slot.insert(name_node.text_range());
            }
            Entry::Occupied(first) => {
                out.push(
                    Diagnostic::with_args(
                        DiagnosticKind::TypeAlreadyDefinedInUnit,
                        declaration_header(node),
                        [SmolStr::new(&name)],
                    )
                    .with_related(
                        cx.file().file_id(cx.db()),
                        *first.get(),
                        "first declared here",
                    ),
                );
            }
        }
    }
}

/// J05013 — two member or top-level types of a file whose binary names
/// (JLS 13.1) are one, `Foo$Bar` beside `Foo { Bar }`.
pub struct SameBinaryNameCheck;

impl SemanticCheck for SameBinaryNameCheck {
    fn name(&self) -> &'static str {
        "SameBinaryNameCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SameBinaryName]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SameBinaryNameVisitor)
    }
}

struct SameBinaryNameVisitor;

impl SemanticVisitor for SameBinaryNameVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut seen: FxHashMap<String, String> = FxHashMap::default();
        let mut work: Vec<(SyntaxNode, String)> = node
            .children()
            .filter(|c| TYPE_DECL_KINDS.contains(&c.kind()))
            .map(|c| (c, String::new()))
            .collect();
        work.reverse();
        while let Some((decl, outer)) = work.pop() {
            let Some(name_node) = decl.children().find(|c| c.kind() == SyntaxKind::NAME) else {
                continue;
            };
            let Some(name) = ident_text(&name_node) else {
                continue;
            };
            let binary = if outer.is_empty() {
                name.clone()
            } else {
                format!("{outer}${name}")
            };
            if let Some(first) = seen.get(&binary) {
                if *first != name {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::SameBinaryName,
                        declaration_header(&decl),
                        [SmolStr::new(&binary), SmolStr::new(&name)],
                    ));
                }
            } else {
                seen.insert(binary.clone(), name);
            }
            let members: Vec<_> = decl
                .children()
                .filter(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
                .flat_map(|body| body.children())
                .filter(|c| TYPE_DECL_KINDS.contains(&c.kind()))
                .collect();
            for member in members.into_iter().rev() {
                work.push((member, binary.clone()));
            }
        }
    }
}

/// J05009, J05010, and package-annotation file-name validation (JLS 7.3, 7.6).
pub struct FileNameCheck;

impl SemanticCheck for FileNameCheck {
    fn name(&self) -> &'static str {
        "FileNameCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::PublicTypeInWrongFile,
            DiagnosticKind::BadSourceFileName,
            DiagnosticKind::PackageAnnotationOutsidePackageInfo,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(FileNameVisitor)
    }
}

struct FileNameVisitor;

impl SemanticVisitor for FileNameVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
            SyntaxKind::PACKAGE_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.parent().map(|p| p.kind()) != Some(SyntaxKind::SOURCE_FILE) {
            return;
        }
        let path = cx.file().path(cx.db()).to_string();
        let Some(stem) = path
            .rsplit('/')
            .next()
            .and_then(|file| file.strip_suffix(".java"))
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        if node.kind() == SyntaxKind::PACKAGE_DECL {
            if stem != "package-info"
                && let Some(annotation) = node
                    .descendants()
                    .find(|d| d.kind() == SyntaxKind::ANNOTATION)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::PackageAnnotationOutsidePackageInfo,
                    annotation.text_range(),
                ));
            }
            return;
        }
        if stem == "module-info" || stem == "package-info" {
            return;
        }
        if super::is_implicit_class(node) {
            if !(vlie_core::is_java_identifier(stem) && vlie_salsa::is_java_name(stem)) {
                let at = node
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| !t.kind().is_trivia())
                    .map_or_else(|| node.text_range(), |t| t.text_range());
                out.push(Diagnostic::new(DiagnosticKind::BadSourceFileName, at));
            }
            return;
        }
        if let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) {
            let public = node
                .children()
                .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .is_some_and(|ml| {
                    ml.children_with_tokens()
                        .any(|t| t.kind() == SyntaxKind::PUBLIC_KW)
                });
            if public
                && let Some(name) = ident_text(&name_node)
                && name != stem
            {
                let keyword = node
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| !t.kind().is_trivia())
                    .map_or_else(|| name_node.text_range(), |t| t.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::PublicTypeInWrongFile,
                    keyword,
                    [SmolStr::new(&name)],
                ));
            }
        }
    }
}

/// Cross-unit conflicts detected against the workspace type index (`J05001`,
/// `J05003`, `J05015`).
pub struct CrossUnitDuplicateCheck;

impl SemanticCheck for CrossUnitDuplicateCheck {
    fn name(&self) -> &'static str {
        "CrossUnitDuplicateCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::DuplicateClass,
            DiagnosticKind::DuplicatePackageInfo,
            DiagnosticKind::TypePackageNameClash,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CrossUnitDuplicateVisitor)
    }
}

struct CrossUnitDuplicateVisitor;

impl SemanticVisitor for CrossUnitDuplicateVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
            SyntaxKind::PACKAGE_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::PACKAGE_DECL {
            let package = current_package(cx);
            let kind = DiagnosticKind::DuplicatePackageInfo;
            let enabled = cx.check_enabled(kind);
            if enabled {
                vlie_runtime::counters::record_check(kind);
            }
            if enabled && package_info_seen_before(cx, &package) {
                let name_tokens: Vec<_> = node
                    .children_with_tokens()
                    .skip_while(|e| e.kind() != SyntaxKind::PACKAGE_KW)
                    .skip(1)
                    .take_while(|e| e.kind() != SyntaxKind::SEMICOLON)
                    .filter(|e| !e.kind().is_trivia())
                    .collect();
                let name = match (name_tokens.first(), name_tokens.last()) {
                    (Some(first), Some(last)) => first.text_range().cover(last.text_range()),
                    _ => node.text_range(),
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::DuplicatePackageInfo,
                    name,
                    [SmolStr::new(&package)],
                ));
            }
            if let Some((outer, simple)) = package.rsplit_once('.')
                && vlie_declaration_index::workspace_type_index(cx.db())
                    .lookup(outer, simple)
                    .iter()
                    .any(|tid| matches!(tid.origin(cx.db()), vlie_salsa::DeclOrigin::Source(_)))
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::TypePackageNameClash,
                    node.text_range(),
                ));
            }
            return;
        }
        if node.parent().map(|p| p.kind()) != Some(SyntaxKind::SOURCE_FILE) {
            return;
        }
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            return;
        };
        let Some(name) = ident_text(&name_node) else {
            return;
        };
        let package = current_package(cx);
        let index = vlie_declaration_index::workspace_type_index(cx.db());

        let is_java = |f: vlie_salsa::FileId| {
            cx.db()
                .lookup_file(f)
                .is_some_and(|sf| sf.language(cx.db()) == vlie_salsa::Language::Java)
        };
        let mut files: Vec<vlie_salsa::FileId> = Vec::new();
        for tid in index.lookup(&package, &name) {
            if let vlie_salsa::DeclOrigin::Source(f) = tid.origin(cx.db())
                && !files.contains(&f)
                && is_java(f)
            {
                files.push(f);
            }
        }
        let files = filter_same_compilation(cx, &files);
        if files.len() >= 2 && !is_first_in_workspace_order(cx, &files) {
            out.push(Diagnostic::new(
                DiagnosticKind::DuplicateClass,
                declaration_header(node),
            ));
        }

        let fqn = if package.is_empty() {
            name
        } else {
            format!("{package}.{name}")
        };
        let compiled = |tid: &vlie_salsa::TypeId<'_>| match tid.origin(cx.db()) {
            vlie_salsa::DeclOrigin::Source(f) => !vlie_salsa::is_source_path_file(cx.db(), f),
            _ => true,
        };
        if index
            .types_in_package(&fqn)
            .iter()
            .any(|(_, tid)| compiled(tid))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::TypePackageNameClash,
                declaration_header(node),
            ));
        }
    }
}

fn is_first_in_workspace_order(cx: &SemanticContext<'_>, files: &[vlie_salsa::FileId]) -> bool {
    let db = cx.db();
    let own = cx.file().file_id(db);
    let Some(workspace) = db.workspace() else {
        return false;
    };
    workspace
        .files(db)
        .iter()
        .find(|f| files.contains(f))
        .is_some_and(|&first| first == own)
}

#[salsa::tracked(returns(clone))]
fn package_info_files(db: &dyn vlie_salsa::Db) -> std::sync::Arc<[(SmolStr, vlie_salsa::FileId)]> {
    let Some(workspace) = db.workspace() else {
        return Default::default();
    };
    let mut found = Vec::new();
    for &file_id in workspace.files(db).iter() {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        if sf.language(db) != vlie_core::Language::Java
            || sf.path(db).rsplit('/').next() != Some("package-info.java")
        {
            continue;
        }
        let package = vlie_item_tree::queries::item_tree(db, sf)
            .package
            .as_ref()
            .map(|p| {
                p.segments()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .unwrap_or_default();
        found.push((SmolStr::new(package), file_id));
    }
    std::sync::Arc::from(found)
}

fn package_info_seen_before(cx: &SemanticContext<'_>, package: &str) -> bool {
    let db = cx.db();
    let file = cx.file();
    if file.path(db).rsplit('/').next() != Some("package-info.java") {
        return false;
    }
    let own = file.file_id(db);
    let earlier: Vec<vlie_salsa::FileId> = package_info_files(db)
        .iter()
        .take_while(|(_, f)| *f != own)
        .filter(|(p, _)| p == package)
        .map(|(_, f)| *f)
        .collect();
    if earlier.is_empty() {
        return false;
    }
    let graph = crate::module_graph::module_graph(db);
    let module_of = |f: vlie_salsa::FileId| {
        db.lookup_file(f)
            .and_then(|sf| graph.owning_module_index(db, sf))
    };
    let own_module = module_of(own);
    filter_same_compilation(cx, &earlier)
        .into_iter()
        .any(|f| module_of(f) == own_module)
}

fn filter_same_compilation(
    cx: &SemanticContext<'_>,
    files: &[vlie_salsa::FileId],
) -> Vec<vlie_salsa::FileId> {
    let db = cx.db();
    let own_file = cx.file().file_id(db);
    files
        .iter()
        .copied()
        .filter(|&f| !vlie_salsa::is_source_path_file(db, f))
        .filter(|&f| vlie_item_tree::same_compilation(db, own_file, f))
        .collect()
}

fn current_package(cx: &SemanticContext<'_>) -> String {
    cx.import_map()
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default()
}
