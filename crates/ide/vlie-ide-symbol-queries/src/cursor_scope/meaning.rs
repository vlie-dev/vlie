// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a name means at one place of a file, so an edit writes a simple or a
//! qualified name only where it reads as the declaration it stands for.

use rowan::TextRange;
use vlie_analysis::body_classes::{enclosing_body_class_at, is_class_body};
use vlie_name_resolution::{FileImportMap, Namespace, ResolvedName};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::TypeKind;

use super::{CursorScope, cursor_scope};
use crate::navigation::{header_name, is_type_declaration, source_type, type_parameters};

/// A place of a file that names something.
pub struct NamePlace<'a, 'db> {
    pub db: &'db dyn Db,
    pub file: SourceFile,
    /// The imports in force, which can be others than the file has.
    pub map: &'a FileImportMap<'db>,
    pub root: &'a SyntaxNode,
    /// The token at the place.
    pub token: &'a SyntaxToken,
}

impl<'db> NamePlace<'_, 'db> {
    /// Whether `name`, written first in a dotted name here, still names a
    /// package. A type of the name obscures the package, and so does a
    /// variable, except where the dotted name can only be a type's
    /// (`type_position`). In Java a type parameter is a type as well (JLS
    /// 6.4.2, 6.5.2); in Kotlin it has no members to select and obscures no
    /// package.
    pub fn names_package(&self, name: &str, type_position: bool) -> bool {
        self.meaning(name, Namespace::Type).is_empty()
            && (type_position || self.meaning(name, Namespace::Value).is_empty())
            && (self.file.language(self.db).is_kotlin() || !self.is_type_parameter(name))
    }

    /// Whether `name`, written alone here, names the type `id`: no type
    /// parameter shadows it, and no variable obscures it (JLS 6.4.1, 6.4.2).
    pub fn names_type(&self, name: &str, id: TypeId<'db>) -> bool {
        self.meaning(name, Namespace::Value).is_empty()
            && self.meaning(name, Namespace::Type).as_slice() == [ResolvedName::Type(id)]
            && !self.is_type_parameter(name)
    }

    /// Whether `name`, written alone here, can name the type `fqn`: it does so
    /// already, or it means nothing until an import brings the type.
    pub fn leaves_name_to(&self, name: &str, fqn: &str) -> bool {
        let is_type = |found: &ResolvedName<'db>| matches!(found, ResolvedName::Type(id) if id.fqn(self.db).display() == fqn);
        self.meaning(name, Namespace::Value).is_empty()
            && self.meaning(name, Namespace::Type).iter().all(is_type)
            && !self.is_type_parameter(name)
    }

    /// The declarations that the simple `name` means here. Type parameters
    /// are none of them.
    fn meaning(&self, name: &str, ns: Namespace) -> Vec<ResolvedName<'db>> {
        let (db, file, map) = (self.db, self.file, self.map);
        let gap = TextRange::empty(self.token.text_range().end());
        let cursor = cursor_scope(db, file, self.root, gap);
        if ns == Namespace::Type
            && let Some(class) = self.body_class(cursor.as_ref(), name)
        {
            return vec![ResolvedName::Type(class)];
        }
        if let Some(cursor) = cursor {
            return vlie_name_resolution::resolve_name_in_body(
                db,
                map,
                cursor.func,
                &cursor.body,
                cursor.scope,
                name,
                ns,
                &vlie_inference_bodies::InferredFacts,
            )
            .into_vec();
        }
        // Outside every body, the enclosing classes' members and the imports
        // answer.
        let enclosing: Vec<_> = self
            .token
            .parent_ancestors()
            .filter(|node| is_type_declaration(node.kind()))
            .filter_map(|node| source_type(db, file, &node))
            .collect();
        vlie_name_resolution::resolve_name_in_class(db, map, file.file_id(db), &enclosing, name, ns)
            .into_vec()
    }

    /// The class `name` that the classes declared in code put in scope here,
    /// which name resolution leaves to inference. `cursor` is the body around
    /// the place.
    fn body_class(&self, cursor: Option<&CursorScope<'db>>, name: &str) -> Option<TypeId<'db>> {
        let (db, file) = (self.db, self.file);
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
        let at = self.token.text_range().start();
        let members = self
            .token
            .parent_ancestors()
            .find(|node| is_class_body(node.kind()))
            .filter(is_declared_in_code);
        // The body the place is in, unless a class in that body is nearer.
        let cursor = cursor.and_then(|cursor| {
            let base = vlie_hir_queries::body_base_offset(db, cursor.func);
            let nearest = members
                .as_ref()
                .is_none_or(|members| members.text_range().start() < base);
            let at = at.checked_sub(base)?;
            nearest.then_some((cursor, at))
        });
        if let Some((cursor, at)) = cursor {
            let body = &cursor.body.body;
            return vlie_inference_bodies::body_class_named(db, view, cursor.func, body, name, at);
        }
        members?;
        let class = enclosing_body_class_at(db, file, at)?;
        let written = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(name));
        let ty = vlie_inference_bodies::resolve_body_class_member_type(
            db, view, self.map, class, &written,
        );
        match ty.kind(db) {
            TypeKind::Applied { base, .. } if !ty.has_error(db) => Some(*base),
            _ => None,
        }
    }

    /// Whether a declaration around the place has a type parameter `name`. Its
    /// scope is the whole declaration with its modifiers (JLS 6.3), and a
    /// static member that can't use it still finds it by its name.
    fn is_type_parameter(&self, name: &str) -> bool {
        self.token
            .parent_ancestors()
            .filter(|node| node.kind().owns_type_param_list())
            .any(|declaration| {
                type_parameters(&declaration)
                    .filter_map(|parameter| header_name(&parameter))
                    .any(|token| vlie_parse_queries::identifier_name(token.text()) == name)
            })
    }
}

/// Whether the class with the body `members` is a local or an anonymous one, or
/// a member of one: something other than classes is between it and the file.
fn is_declared_in_code(members: &SyntaxNode) -> bool {
    let mut members = members.clone();
    while let Some(class) = members.parent() {
        let Some(outer) = class.parent().filter(|_| is_type_declaration(class.kind())) else {
            return true;
        };
        if !is_class_body(outer.kind()) {
            return outer.parent().is_some();
        }
        members = outer;
    }
    false
}
