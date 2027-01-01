// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The static Java and the member Kotlin imports of a renamed method.

use std::borrow::Cow;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_declaration_types::MemberDecl;
use vlie_parse_queries::positioning::significant_range;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind::*;

use super::clash::ResolvedSignature;
use super::family::FamilyMember;
use crate::navigation::type_decl;
use crate::refactor::change_signature::edits::Edits;
use crate::rename::kotlin_name;

/// One import of a name: the names of its path, and its last name's token.
struct Import {
    node: SyntaxNode,
    path: Vec<String>,
    name: SyntaxToken,
    /// Whether it has a Kotlin alias.
    aliased: bool,
}

impl Import {
    fn of(node: SyntaxNode) -> Option<Self> {
        let tokens = || {
            node.descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
        };
        if tokens().any(|token| token.kind() == STAR)
            || node.kind() == IMPORT_DECL && !tokens().any(|token| token.kind() == STATIC_KW)
        {
            return None;
        }
        // Kotlin's `import` is an identifier of its own.
        let names: Vec<SyntaxToken> = tokens()
            .take_while(|token| token.kind() != KT_AS_KW)
            .filter(|token| token.kind() == IDENT)
            .skip_while(|token| token.text() == "import")
            .collect();
        Some(Self {
            path: names
                .iter()
                .map(|name| vlie_parse_queries::identifier_name(name.text()).to_owned())
                .collect(),
            name: names.last()?.clone(),
            aliased: tokens().any(|token| token.kind() == KT_AS_KW),
            node,
        })
    }
}

/// Makes the imports of the changed method in `root` name `sig.new_name`. An
/// import that names something else too stays and gets a second one behind it.
pub(super) fn rewrite_file_imports<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    family: &[FamilyMember<'db>],
    references: &[SyntaxToken],
    sig: &ResolvedSignature<'db>,
    edits: &mut Edits,
) {
    if !sig.name_changed || sig.is_constructor || sig.keep_delegating_overload {
        return;
    }
    let imports: Vec<Import> = root
        .descendants()
        .filter(|n| matches!(n.kind(), IMPORT_DECL | KT_IMPORT_DIRECTIVE))
        .filter_map(Import::of)
        .collect();
    let paths: FxHashSet<&[String]> = imports
        .iter()
        .filter(|import| !import.aliased)
        .map(|import| import.path.as_slice())
        .collect();
    let owners: Vec<Vec<String>> = family
        .iter()
        .map(|entry| {
            let fqn = entry.owner.fqn(db);
            fqn.package
                .split('.')
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .chain(fqn.class_path.iter().map(ToString::to_string))
                .collect()
        })
        .collect();
    let referenced: FxHashSet<TextRange> = references.iter().map(SyntaxToken::text_range).collect();
    let shared = names_others(db, family, &sig.old_name);
    let source = file.content(db);
    for import in &imports {
        let Some((name, owner)) = import.path.split_last() else {
            continue;
        };
        if name != sig.old_name.as_str()
            || !(owners.iter().any(|path| path == owner)
                || referenced.contains(&import.name.text_range()))
        {
            continue;
        }
        let written = if import.node.kind() == KT_IMPORT_DIRECTIVE {
            kotlin_name(&sig.new_name)
        } else {
            Cow::Borrowed(sig.new_name.as_str())
        };
        if !shared {
            edits.replace(import.name.text_range(), &*written);
            continue;
        }
        let mut path = owner.to_vec();
        path.push(sig.new_name.to_string());
        if !import.aliased && paths.contains(path.as_slice()) {
            continue;
        }
        let range = significant_range(root, import.node.text_range());
        let mut second = Edits::default();
        second.replace(import.name.text_range(), &*written);
        let second = second.text(source, range);
        edits.insert(
            range.end(),
            &format!("{}{second}", vlie_formatter::line_ending(source)),
        );
    }
}

/// Whether a class of `family` has something else named `name`: another
/// method, a field or a class, which an import of the name brings too.
fn names_others<'db>(db: &'db dyn Db, family: &[FamilyMember<'db>], name: &str) -> bool {
    family.iter().any(|entry| {
        let decl = type_decl(db, entry.view, entry.owner);
        let other = |member: &MemberDecl| {
            !family
                .iter()
                .any(|m| m.owner == entry.owner && m.member.index == member.member_index)
        };
        decl.members_by_name(db, &vlie_item_tree::Name::new(name))
            .iter()
            .any(other)
            || vlie_declaration_index::declared_nested_type_id_in(db, entry.view, entry.owner, name)
                .is_some()
    })
}
