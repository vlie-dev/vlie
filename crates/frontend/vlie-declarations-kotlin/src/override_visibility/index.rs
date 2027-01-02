// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syntax-node index used by override visibility consumers.

use rustc_hash::FxHashMap;
use std::sync::Arc;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::{DeclarationNodeTable, MemberItem, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, FileId, SourceFile};

use super::{Overriding, inherited_visibility};

/// Maps source override declarations to their owning class's member index.
/// Build once per CST consumer; the syntax nodes never enter a Salsa query
/// result. This avoids walking the complete declaration tree for each member.
pub struct OverrideVisibilityIndex {
    file: FileId,
    members: FxHashMap<SyntaxNode, (Arc<ItemLoc>, usize)>,
}

impl OverrideVisibilityIndex {
    /// Index the file's source Kotlin class members using collector AST IDs.
    pub fn new(db: &dyn Db, source: SourceFile, root: &SyntaxNode) -> Self {
        let declarations = DeclarationNodeTable::new(root, source.language(db));
        let tree = vlie_item_tree::queries::item_tree(db, source);
        let mut classes: Vec<_> = tree
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                vlie_item_tree::Item::Class(class) => Some((
                    class.as_ref(),
                    ItemLoc::top_level(u32::try_from(index).ok()?),
                )),
                _ => None,
            })
            .collect();
        let mut members = FxHashMap::default();
        while let Some((class, loc)) = classes.pop() {
            let loc = Arc::new(loc);
            for (index, member) in class.members.iter().enumerate() {
                if member.is_generated() {
                    continue;
                }
                let id = match member {
                    MemberItem::Method(f) => f.ast_id,
                    MemberItem::Property(p) => p.ast_id,
                    MemberItem::Nested(nested) => {
                        if let Ok(index) = u32::try_from(index) {
                            classes.push((nested.as_ref(), loc.as_ref().clone().nested(index)));
                        }
                        continue;
                    }
                    _ => continue,
                };
                if let Some(node) = declarations.get(id) {
                    members.insert(node.clone(), (loc.clone(), index));
                }
            }
        }
        Self {
            file: source.file_id(db),
            members,
        }
    }

    /// The Kotlin visibility of an override that writes none.
    /// An absent or recovered declaration defaults to public.
    pub fn visibility(&self, db: &dyn Db, declaration: &SyntaxNode) -> Visibility {
        let Some((loc, index)) = self.members.get(declaration) else {
            return Visibility::Public;
        };
        let Some(source) = db.lookup_file(self.file) else {
            return Visibility::Public;
        };
        let tree = vlie_item_tree::queries::item_tree(db, source);
        let Some(class) = vlie_declaration_index::navigate_class_item(tree, loc) else {
            return Visibility::Public;
        };
        let overriding = match class.members.get(*index) {
            Some(MemberItem::Method(f)) => Overriding::of_function(f),
            Some(MemberItem::Property(p)) => Overriding::of_property(p),
            _ => return Visibility::Public,
        };
        inherited_visibility(db, self.file, tree, loc, &overriding).member
    }
}
