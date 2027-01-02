// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration-directed Java annotation targets and receiver parameters.

use rowan::TextRange;
use vlie_core::type_record::{TypeRecord, TypeRole};
use vlie_declaration_index::declaration_resolver::class_named;
use vlie_declaration_index::{ClassWalkEvent, TypeScope, compute_fqn, type_decl_in, walk_class};
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_item_tree::{DeclarationNodeTable, Item, Name, java_named_type, java_type_ref};
use vlie_parse_queries::ast::java::{
    AnnotationElem, ElementValue, HasNameRef, HasType, MethodDecl, Param,
};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner;
use vlie_type_model::{Type, TypeKind};

use super::Collector;

impl<'db> Collector<'_, 'db> {
    pub(super) fn collect_java_annotation_types(&self, out: &mut Vec<TypeRecord>) {
        let db = self.db;
        let file = self.source.file_id(db);
        let root = vlie_parse_queries::queries::full_cst(db, self.source).cst();
        let tree = vlie_item_tree::queries::item_tree(db, self.source);
        let nodes = DeclarationNodeTable::new(&root, self.language);
        let imports = vlie_name_resolution::file_import_map(db, self.source);
        let mut classes = rustc_hash::FxHashMap::default();
        for (index, item) in tree.items.iter().enumerate() {
            let Item::Class(class) = item else { continue };
            for event in walk_class(class, vlie_hir_queries::ItemLoc::top_level(index as u32)) {
                let ClassWalkEvent::EnterClass(class, loc) = event else {
                    continue;
                };
                let Some(node) = nodes.get(class.ast_id) else {
                    continue;
                };
                let fqn = compute_fqn(file, tree, &loc);
                classes.insert(
                    node.text_range(),
                    TypeId::new(db, DeclOrigin::Source(file), fqn),
                );
            }
        }
        for node in root.descendants() {
            if !matches!(
                node.kind(),
                SyntaxKind::ANNOTATION | SyntaxKind::METHOD_DECL | SyntaxKind::PARAM
            ) {
                continue;
            }
            db.unwind_if_revision_cancelled();
            let enclosing: Vec<_> = node
                .ancestors()
                .filter(|node| node.kind() == SyntaxKind::CLASS_BODY)
                .filter_map(|body| classes.get(&body.parent()?.text_range()).copied())
                .collect();
            match node.kind() {
                SyntaxKind::ANNOTATION => {
                    let Some(reference) = java_named_type(&node) else {
                        continue;
                    };
                    let scope = TypeScope::in_classes(db, file, &enclosing);
                    let Some(annotation) = class_named(db, scope, &reference) else {
                        continue;
                    };
                    let decl = type_decl_in(db, self.view, annotation);
                    if decl.kind(db) != DeclKind::AnnotationDecl {
                        continue;
                    }
                    for elem in node.children().filter_map(AnnotationElem::cast) {
                        let name = match elem.eq_token() {
                            Some(_) => {
                                let Some(name) =
                                    elem.name_ref().and_then(|name| name.ident_token())
                                else {
                                    continue;
                                };
                                Name::new(name.text())
                            }
                            None => Name::new("value"),
                        };
                        let Some(target) = self.java_annotation_element_type(annotation, &name)
                        else {
                            continue;
                        };
                        self.collect_java_annotation_values(
                            elem.syntax(),
                            elem.values(),
                            target,
                            out,
                        );
                    }
                }
                SyntaxKind::METHOD_DECL => {
                    let Some(method) = MethodDecl::cast(node) else {
                        continue;
                    };
                    if method.default_token().is_none() {
                        continue;
                    }
                    let Some(&owner) = enclosing.first() else {
                        continue;
                    };
                    if type_decl_in(db, self.view, owner).kind(db) != DeclKind::AnnotationDecl {
                        continue;
                    }
                    let Some(item) =
                        vlie_item_tree::method_item_from_node(file, method.syntax(), self.language)
                    else {
                        continue;
                    };
                    let Some(target) = self.java_annotation_element_type(owner, &item.name) else {
                        continue;
                    };
                    self.collect_java_annotation_values(
                        method.syntax(),
                        method.default_values(),
                        target,
                        out,
                    );
                }
                SyntaxKind::PARAM => {
                    let Some(param) = Param::cast(node) else {
                        continue;
                    };
                    let (Some(this), Some(reference)) = (param.this_token(), param.type_()) else {
                        continue;
                    };
                    let Some(&owner) = enclosing.first() else {
                        continue;
                    };
                    let reference = java_type_ref(reference.syntax());
                    let ty = resolve_type_ref_with_owner(db, &imports, &reference, Some(owner));
                    if matches!(ty.kind(db), TypeKind::Error) {
                        continue;
                    }
                    let name_start = param
                        .syntax()
                        .children()
                        .find(|child| child.kind() == SyntaxKind::NAME_REF)
                        .map_or(this.text_range().start(), |name| name.text_range().start());
                    self.push(
                        out,
                        TextRange::new(name_start, this.text_range().end()),
                        TypeRole::Expression,
                        self.semantic(ty, &[]),
                    );
                }
                _ => {}
            }
        }
    }

    fn java_annotation_element_type(&self, owner: TypeId<'db>, name: &Name) -> Option<Type<'db>> {
        let db = self.db;
        let decl = type_decl_in(db, self.view, owner);
        let members = decl.members_by_name(db, name);
        let member = members.iter().find(|member| {
            matches!(&member.kind, MemberDeclKind::Method { params, .. } if params.is_empty())
        })?;
        let imports = vlie_name_resolution::file_import_map(db, self.source);
        vlie_type_relations::member_parameters::declared_return(
            db,
            &imports,
            owner,
            owner,
            member.member_index,
        )
    }

    /// In the Java grammar an annotation array initializer's braces belong to
    /// the element or method declaration, while its values have separate HIR
    /// expression identities. The element declaration supplies both targets.
    fn collect_java_annotation_values(
        &self,
        container: &SyntaxNode,
        values: impl Iterator<Item = ElementValue>,
        target: Type<'db>,
        out: &mut Vec<TypeRecord>,
    ) {
        let component = match target.kind(self.db) {
            TypeKind::Array(element) => Some(*element),
            _ => None,
        };
        if component.is_some() {
            let mut tokens = container
                .children_with_tokens()
                .filter_map(|child| child.into_token());
            if let Some(open) = tokens.find(|token| token.kind() == SyntaxKind::L_BRACE)
                && let Some(close) = tokens
                    .filter(|token| token.kind() == SyntaxKind::R_BRACE)
                    .last()
            {
                let range = TextRange::new(open.text_range().start(), close.text_range().end());
                self.push(out, range, TypeRole::Expression, self.semantic(target, &[]));
                self.push(out, range, TypeRole::Expected, self.semantic(target, &[]));
            }
        }
        for value in values {
            // A nested annotation is not a Java value expression. Its own
            // declaration determines the expected types of its elements.
            let ElementValue::Expr(expr) = value else {
                continue;
            };
            let ty = if expr.syntax().kind() == SyntaxKind::NEW_ARRAY_EXPR {
                target
            } else {
                component.unwrap_or(target)
            };
            self.push(
                out,
                expr.syntax().text_range(),
                TypeRole::Expected,
                self.semantic(ty, &[]),
            );
        }
    }
}
