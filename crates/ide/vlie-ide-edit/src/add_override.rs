// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java method header rewrites for missing `@Override` (REQ-8772).

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language};
use vlie_declaration_types::DeclKind;
use vlie_hir_queries::DefKind;
use vlie_item_tree::{MemberItem, Modifiers, Visibility};
use vlie_parse_queries::ast::java::{make, modifier_annotations};
use vlie_parse_queries::{AstNode, SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, FqName, SourceFile, VlieDatabase, WellKnownAnnotation};
use vlie_syntax_kind::SyntaxKind;

use crate::fixes::{CodeActionData, CodeActionKind, CodeActionProvider, LanguageLevel};
use crate::formatting::FormatOptions;
use crate::navigation;
use crate::refactor::types::scope::NameScope;
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, Splice, TransactionError};

pub struct AddOverride;

impl CodeActionProvider for AddOverride {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn min_level(&self) -> Option<LanguageLevel> {
        Some(LanguageLevel::Java(JavaVersion(5)))
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("add-override")
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        let Some(method) = at_header(db, file, range) else {
            return Vec::new();
        };
        vec![(
            "Add '@Override'".to_owned(),
            CodeActionData::AddOverride { method },
        )]
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let CodeActionData::AddOverride { method } = data else {
            return None;
        };
        Some(insert(db, file, method, options))
    }
}

fn at_header(db: &dyn Db, file: SourceFile, range: TextRange) -> Option<SymbolId> {
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    if !root.text_range().contains_range(range) {
        return None;
    }
    let method = vlie_parse_queries::positioning::token_at_offset(&root, range.start())
        .right_biased()?
        .parent_ancestors()
        .find(|node| node.kind() == SyntaxKind::METHOD_DECL)?;
    let header = header(&method)?;
    if !header.contains(range.start()) || !header.contains_range(range) {
        return None;
    }
    eligible(db, file, &method)
}

fn header(method: &SyntaxNode) -> Option<TextRange> {
    let start = method
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|token| !token.kind().is_trivia())?
        .text_range()
        .start();
    let end = method
        .children()
        .find(|n| n.kind() == SyntaxKind::PARAM_LIST)?
        .text_range()
        .end();
    Some(TextRange::new(start, end))
}

/// Match the declared method by its name range, so overloads and nested types stay distinct.
fn eligible(db: &dyn Db, file: SourceFile, method: &SyntaxNode) -> Option<SymbolId> {
    if file.language(db) != Language::Java || method.kind() != SyntaxKind::METHOD_DECL {
        return None;
    }
    let class = method.parent()?.parent()?;
    if !matches!(
        class.kind(),
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
    ) {
        return None;
    }
    let token = navigation::header_name(method)?;
    // No action where neither spelling of the annotation resolves.
    spelling(db, file, &token)?;
    let owner = navigation::source_type(db, file, &class)?;
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let item = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db))?;
    let names = vlie_hir_queries::decl_name_ranges(db, file);
    let index = item.members.iter().position(|m| {
        matches!(m, MemberItem::Method(f)
        if names.get(f.ast_id.0 as usize) == Some(&token.text_range()))
    })?;
    let MemberItem::Method(function) = &item.members[index] else {
        return None;
    };
    if function.modifiers.contains(Modifiers::STATIC)
        || function.visibility == Visibility::Private
        || (function.params.is_empty()
            && item
                .record_components
                .iter()
                .any(|c| c.name == function.name))
    {
        return None;
    }
    let enclosing = navigation::enclosing_class_path(&token);
    for annotation in modifier_annotations(method) {
        let segments = navigation::annotation_name(annotation.syntax());
        if segments
            .last()
            .is_some_and(|name| name.text() == "Override")
            && navigation::resolve_segments(db, file, &segments, &enclosing)
                .is_none_or(|ty| ty.fqn(db).is_annotation(WellKnownAnnotation::Override))
        {
            return None;
        }
    }
    let index = u32::try_from(index).ok()?;
    let overrides = vlie_inference_bodies::overridden_methods(db, file.file_id(db), owner)?;
    let overridden = overrides.get(&index)?;
    if overridden.is_empty() {
        return None;
    }
    // Java 5 permits @Override only for superclass methods. Java 6 also
    // permits it for interface implementations. A superclass match suffices.
    if vlie_salsa::resolve_target_versions(db, file.file_id(db)).java < JavaVersion(6)
        && overridden.iter().all(|(owner, _)| {
            let kind =
                vlie_declaration_index::type_decl_from(db, file.file_id(db), *owner).kind(db);
            kind.is_interface_like() || kind == DeclKind::AnnotationDecl
        })
    {
        return None;
    }
    SymbolId::of(
        db,
        &DefKind::Function(vlie_hir_queries::MemberId::new(owner, index)),
    )
}

/// The name that means `java.lang.Override` at the method `name` declares.
fn spelling(db: &dyn Db, file: SourceFile, name: &SyntaxToken) -> Option<SmolStr> {
    let names = NameScope::new(db, file, name.text_range().start());
    names.spelling(&FqName::from_segments("java.lang", &["Override"]))
}

fn current_method(db: &dyn Db, file: SourceFile, method: &SymbolId) -> Option<SyntaxNode> {
    let symbol = method.resolve(db)?;
    let location = navigation::def_location(db, &symbol)?;
    if !vlie_salsa::same_declaring_file(db, location.file, file.file_id(db)) {
        return None;
    }
    let node = navigation::declaration_node(db, location.file, location.ast_id)?;
    (eligible(db, file, &node)?.eq(method)).then_some(node)
}

fn insert(
    db: &dyn Db,
    file: SourceFile,
    method: &SymbolId,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let stale = || TransactionError::StaleContent(id);
    let declared = current_method(db, file, method).ok_or_else(stale)?;
    // A splice edits the written tree, not the expanded one declarations are
    // located in.
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let span = (declared.text_range(), declared.kind());
    let node = navigation::declaration_node_at(&root, span).ok_or_else(stale)?;
    let name = navigation::header_name(&node).ok_or_else(stale)?;
    let spelled = spelling(db, file, &name).ok_or_else(stale)?;
    let release = vlie_salsa::resolve_target_versions(db, id).java;
    let segments: Vec<&str> = spelled.split('.').collect();
    let segments = segments
        .iter()
        .map(|segment| make::Identifier::new(segment, release, make::NameContext::Ordinary))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| stale())?;
    let (first, rest) = segments.split_first().ok_or_else(stale)?;
    let annotation = make::annotation(first, rest, None);
    let modifiers = node
        .children()
        .find(|child| child.kind() == SyntaxKind::MODIFIER_LIST)
        .ok_or_else(stale)?;
    let first_modifier = modifiers
        .children_with_tokens()
        .find(|element| !element.kind().is_trivia());
    let splice = match first_modifier {
        Some(anchor) => Splice::InsertBefore(anchor, annotation.syntax().clone()),
        None => {
            let list = make::modifier_list(&[make::Modifier::Annotation(&annotation)]);
            Splice::Replace(modifiers, list.syntax().clone())
        }
    };
    let mut tx = RefactoringTransaction::new("Add '@Override'");
    // An annotation the formatter can't place is still valid where it is.
    let _ = tx.splice(db, id, &[splice], options)?;
    tx.validate(db)
}
