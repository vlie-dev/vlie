// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library-aware resolution of source documentation targets.

use rowan::TextRange;
use vlie_analysis_documentation::documentation::{DocTarget, references};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_parse_queries::SyntaxToken;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use crate::Destination;

/// Resolve only the requested doc link against the source file's imports,
/// enclosing types and compilation. Stale and malformed ranges name nothing.
pub fn document_link_destination(
    db: &dyn Db,
    file: SourceFile,
    range: TextRange,
) -> Option<Destination> {
    if file.language(db) == vlie_core::Language::Java {
        let target =
            vlie_analysis_documentation::documentation::java_reference_at(db, file, range)?;
        return destination_of(db, file, target);
    }
    let reference = file
        .content(db)
        .get(usize::from(range.start())..usize::from(range.end()))?;
    let root = SyntaxDocument::File(file).root(db);
    let token =
        vlie_parse_queries::positioning::token_at_offset(&root, range.start()).right_biased()?;
    if token.kind() != SyntaxKind::DOC_COMMENT
        || !references(&token, file.language(db)).contains(&range)
    {
        return None;
    }
    resolve_reference(db, file, &token, reference)
}

/// Where a documentation reference in a source file leads.
pub fn resolve_reference(
    db: &dyn Db,
    file: SourceFile,
    doc: &SyntaxToken,
    reference: &str,
) -> Option<Destination> {
    let target = vlie_analysis_documentation::documentation::resolve_reference(
        db, file, doc, reference, accepts,
    )?;
    destination_of(db, file, target)
}

fn destination_of(db: &dyn Db, file: SourceFile, target: DocTarget<'_>) -> Option<Destination> {
    match target {
        DocTarget::Symbol(symbol) => {
            crate::library::destination(db, Some(file.file_id(db)), &symbol)
        }
        DocTarget::Local(target) => Some(Destination::Workspace(target)),
    }
}

/// Whether member `m` takes the parameter types `args` writes, or any when
/// none are written.
fn accepts(
    db: &dyn Db,
    decl: &vlie_declaration_index::TypeDecl,
    m: &vlie_declaration_types::MemberDecl,
    args: Option<&str>,
) -> bool {
    let Some(args) = args else { return true };
    let (vlie_declaration_types::MemberDeclKind::Method { params, .. }
    | vlie_declaration_types::MemberDeclKind::Constructor { params, .. }) = &m.kind
    else {
        return false;
    };
    let written = args.split(',').map(str::trim).filter(|s| !s.is_empty());
    if params.len() != written.clone().count() {
        return false;
    }
    let types = decl.member_param_type_refs(db, m.member_index);
    types.iter().zip(written).all(|(ty, expected)| {
        let actual = vlie_ide_symbol_queries::type_text::type_ref_text(ty, false);
        let simple = expected.rsplit('.').next().unwrap_or(expected);
        actual.split('<').next() == Some(simple)
    })
}
