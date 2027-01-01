// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Go to definition (SPC-0280): from the name at an offset to the
//! declaration it names.
//!
//! The answer comes from results the analysis already has. Inside a body,
//! inference records a definition for every call, path, field access and
//! method reference, and the body's source map leads from the offset to the
//! expression. In a declaration header or an import, the qualified name at
//! the offset resolves in the enclosing class scope, as JLS §6.5.5.1 orders
//! it, as does an annotation's name and a class literal among its
//! arguments, and an annotation element's name names the annotation type's
//! method. On a declaration's own name, the declaration is its own
//! definition.

use rowan::TextRange;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

pub use vlie_analysis::navigation::*;

/// Where a navigation request leads: a declaration in a workspace file, or
/// one in a library class's read-only document (ADR-0448).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A declaration in a workspace file.
    Workspace(NavTarget),
    /// A declaration in a library or JDK class.
    Library(crate::archive::LibraryLocation),
}

/// Recover the declaration represented by a workspace navigation result.
/// A local class is found at its name. The focus of an anonymous class names
/// its supertype, so the complete declaration range also participates in
/// identifying it.
pub fn declaration_for_target<'db>(db: &'db VlieDatabase, nav: &NavTarget) -> Option<DefKind<'db>> {
    let file = db.lookup_file(nav.file)?;
    if let Some(symbol) = symbols_at(db, file, nav.focus_range.start())
        .into_iter()
        .find(|symbol| def_target(db, symbol).as_ref() == Some(nav))
    {
        return Some(symbol);
    }
    let body_classes = [nav.focus_range.start(), nav.full_range.start()]
        .into_iter()
        .filter_map(|offset| crate::hierarchy::body_class_at(db, file, offset));
    unnamed_companion_at(db, file, nav.full_range.start())
        .into_iter()
        .chain(body_classes)
        .map(DefKind::Type)
        .find(|symbol| def_target(db, symbol).as_ref() == Some(nav))
}

/// Every type and member declaration of `file` by the range of its name, as
/// [`declared_here`] finds one, in one walk over the file.
pub fn declared_names<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> FxHashMap<TextRange, DefKind<'db>> {
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_item_tree::declaration_nodes(&root, file.language(db));
    let view = symbol_view(db, file);
    let here = vlie_salsa::declaring_file(db, file.file_id(db));
    let mut out = FxHashMap::default();
    let mut owners = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        if node.kind() == SyntaxKind::KT_TYPEALIAS_DECL {
            let location = vlie_declaration_types::SourceLocation {
                file: here,
                ast_id: vlie_item_tree::FileAstId(index as u32),
            };
            if let Some(name) = header_name(node)
                && let Some(symbol) = declared_at(db, file, &location, node)
            {
                out.insert(name.text_range(), symbol);
            }
            continue;
        }
        if !is_type_declaration(node.kind()) {
            continue;
        }
        let Some(tid) = source_type(db, file, node) else {
            continue;
        };
        let declares = type_decl(db, view, tid)
            .source_location(db)
            .is_some_and(|l| l.file == here && l.ast_id.0 as usize == index);
        if declares {
            if let Some(name) = header_name(node) {
                out.insert(name.text_range(), DefKind::Type(tid));
            }
            owners.push((tid, Some(node)));
        }
    }
    owners.extend(vlie_declaration_index::source_facade(db, file).map(|facade| (facade, None)));
    for (owner, class) in owners {
        let mut parameters: FxHashMap<SmolStr, SyntaxToken> = FxHashMap::default();
        for token in class
            .into_iter()
            .flat_map(header_parameters)
            .filter_map(|parameter| header_name(&parameter))
        {
            let name = vlie_parse_queries::identifier_name(token.text()).into();
            parameters.entry(name).or_insert(token);
        }
        for member in type_decl(db, view, owner).members(db).iter() {
            let stored = matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Field { .. } | vlie_declaration_types::MemberDeclKind::Property { .. }
            );
            let parameter = parameters.get(member.name.as_str()).filter(|_| stored);
            let name = parameter.cloned().or_else(|| {
                let location = member.source_location.as_ref().filter(|l| l.file == here)?;
                let node = nodes.get(location.ast_id.0 as usize)?;
                // A member a class implies shares its location or its
                // parameter's, and has no name of its own.
                (!is_type_declaration(node.kind()) && node.kind() != SyntaxKind::KT_CLASS_PARAM)
                    .then(|| crate::structure::name_token(node, member.name.as_str()))?
            });
            if let Some(name) = name {
                out.entry(name.text_range())
                    .or_insert_with(|| crate::symbol::member_symbol(owner, member));
            }
        }
    }
    out
}

#[cfg(any(test, feature = "test-utils"))]
/// Test-fixture snippets shared across IDE crate tests.
pub mod tests {
    pub use crate::test_fixtures::ELEMENT_VALUES;
}
