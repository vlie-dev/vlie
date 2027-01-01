// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parts of a declaration's header: its parameters or record components,
//! its type parameters and its annotations, and the imports of its file.
//!
//! The extension data model lists each kind in source order. A part has no
//! symbol of its own in every case, so its declaration and its index in that
//! list name it, and this module says where it is written.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_item_tree::decl_syntax::{annotation_nodes, class_parameter_annotation_nodes, parameter_nodes};
use vlie_item_tree::{ClassParameterRole, ImportItem};
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use crate::navigation::{
    NavTarget, declaration_node_at, declaration_spans, declared_at, def_location, header_name,
    header_parameter, name_segments, type_parameters,
};

/// What kind of part an index counts.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PartKind {
    /// A parameter of a callable, or a component of a record.
    Parameter,
    /// A type parameter.
    TypeParameter,
    /// An annotation.
    Annotation,
    /// An import of the file that declares a class, leaving out Java's
    /// module imports, which the data model doesn't list.
    Import,
}

/// One part: its kind and its index among the parts of that kind.
pub type Part = (PartKind, u32);

/// A header's syntax, with the declaration it is read as where one node
/// makes two.
struct Header {
    node: SyntaxNode,
    role: Option<ClassParameterRole>,
}

impl Header {
    /// The parts of `kind`, in source order.
    fn parts(&self, kind: PartKind, language: Language) -> Vec<Header> {
        let nodes = match (kind, self.role) {
            (PartKind::Parameter, _) => parameter_nodes(&self.node, language),
            (PartKind::TypeParameter, _) => type_parameters(&self.node).collect(),
            (PartKind::Annotation, Some(role)) => {
                class_parameter_annotation_nodes(&self.node, role)
            }
            (PartKind::Annotation, None) => annotation_nodes(&self.node, language),
            (PartKind::Import, _) => Vec::new(),
        };
        nodes
            .into_iter()
            .map(|node| {
                let role = (node.kind() == SyntaxKind::KT_CLASS_PARAM)
                    .then_some(ClassParameterRole::Parameter);
                Header { node, role }
            })
            .collect()
    }
}

/// Where the part `way` leads to from `symbol` is written, its own name as
/// the focus: a parameter's, or the last name an annotation or an import
/// spells. `way` has a second step for a parameter's annotation. `None` for
/// a library declaration and for one an extension adds, which writes none.
pub fn declaration_part(db: &dyn Db, symbol: &DefKind<'_>, way: &[Part]) -> Option<NavTarget> {
    let location = def_location(db, symbol)?;
    let source = db.lookup_file(location.file)?;
    if let [(PartKind::Import, index)] = way {
        return import(db, source, *index);
    }
    let parameter = match symbol {
        DefKind::Function(member) | DefKind::Field(member) | DefKind::Property(member) => {
            header_parameter(db, *member, &location)
        }
        _ => None,
    };
    let node = match parameter {
        Some(node) => node,
        None => crate::navigation::declaration_node(db, location.file, location.ast_id)?,
    };
    // A symbol whose own node is a class parameter is the property it
    // declares: the constructor lists the parameter.
    let role = (node.kind() == SyntaxKind::KT_CLASS_PARAM).then_some(ClassParameterRole::Property);
    let mut header = Header { node, role };
    let language = source.language(db);
    let (&(last, _), _) = way.split_last()?;
    for &(kind, index) in way {
        header = header
            .parts(kind, language)
            .into_iter()
            .nth(index as usize)?;
    }
    let name = match last {
        PartKind::Annotation => annotated_name(&header.node)?,
        _ => header_name(&header.node)?,
    };
    Some(NavTarget {
        file: location.file,
        full_range: header.node.text_range(),
        focus_range: name.text_range(),
    })
}

/// The last name of the annotation type `annotation` spells, before its type
/// arguments and values.
fn annotated_name(annotation: &SyntaxNode) -> Option<SyntaxToken> {
    annotation
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .take_while(|token| !matches!(token.kind(), SyntaxKind::L_PAREN | SyntaxKind::LT))
        .filter(|token| token.kind() == SyntaxKind::IDENT)
        .last()
}

fn import(db: &dyn Db, source: SourceFile, index: u32) -> Option<NavTarget> {
    let tree = vlie_item_tree::queries::item_tree(db, source);
    let spans = vlie_item_tree::queries::import_spans(db, source);
    // Both lists hold one entry per import.
    let (_, written) = tree
        .imports
        .iter()
        .zip(spans.iter())
        .filter(|(item, _)| !matches!(item, ImportItem::Module { .. }))
        .nth(index as usize)?;
    let parse = vlie_parse_queries::queries::diet_cst(db, source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let node = root
        .children()
        .find(|node| node.text_range() == written.span)?;
    Some(NavTarget {
        file: source.file_id(db),
        full_range: node.text_range(),
        focus_range: name_segments(&node).last()?.text_range(),
    })
}

/// The parameter or type parameter whose name is at `offset`, by the
/// declaration that lists it. A lambda's parameter, which is part of an
/// expression, is none.
pub fn part_at(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<(DefKind<'_>, Part)> {
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let language = file.language(db);
    let is_here = |range: TextRange| range.contains(offset);
    for (index, &span) in declaration_spans(db, file).iter().enumerate() {
        if !is_here(span.0) {
            continue;
        }
        let Some(node) = declaration_node_at(&root, span) else {
            continue;
        };
        let header = Header {
            node: node.clone(),
            role: None,
        };
        for kind in [PartKind::Parameter, PartKind::TypeParameter] {
            let at = header
                .parts(kind, language)
                .iter()
                .position(|part| header_name(&part.node).is_some_and(|n| is_here(n.text_range())));
            if let Some(at) = at {
                let location = vlie_declaration_types::SourceLocation {
                    file: vlie_salsa::declaring_file(db, file.file_id(db)),
                    ast_id: vlie_item_tree::FileAstId(u32::try_from(index).ok()?),
                };
                let symbol = declared_at(db, file, &location, &node)?;
                return Some((symbol, (kind, u32::try_from(at).ok()?)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    fn at(text: &str, needle: &str) -> TextSize {
        TextSize::from(text.find(needle).unwrap() as u32)
    }

    #[test]
    fn declaration_part_and_part_at_cover_java_headers_and_imports() {
        let text = "package p;\n\
                    import module java.base;\n\
                    import java.util.List;\n\
                    @interface Ann {}\n\
                    @Ann class Box<T> {\n\
                      void put(@Ann int count) {\n\
                        Runnable r = (int ignored) -> {};\n\
                      }\n\
                    }\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        db.seal_workspace();
        let db = db.db();

        let box_sym = crate::symbol_at(db, file, at(text, "Box")).unwrap();
        let tp = declaration_part(db, &box_sym, &[(PartKind::TypeParameter, 0)]).unwrap();
        assert_eq!(&text[tp.focus_range], "T");
        let ann = declaration_part(db, &box_sym, &[(PartKind::Annotation, 0)]).unwrap();
        assert_eq!(&text[ann.focus_range], "Ann");
        // Module import is excluded so index 0 is `import java.util.List;`.
        let imp = declaration_part(db, &box_sym, &[(PartKind::Import, 0)]).unwrap();
        assert_eq!(&text[imp.focus_range], "List");
        assert!(declaration_part(db, &box_sym, &[]).is_none());
        assert!(declaration_part(db, &box_sym, &[(PartKind::Parameter, 9)]).is_none());

        let put_sym = crate::symbol_at(db, file, at(text, "put")).unwrap();
        let param = declaration_part(db, &put_sym, &[(PartKind::Parameter, 0)]).unwrap();
        assert_eq!(&text[param.focus_range], "count");
        let param_ann = declaration_part(
            db,
            &put_sym,
            &[(PartKind::Parameter, 0), (PartKind::Annotation, 0)],
        )
        .unwrap();
        assert_eq!(&text[param_ann.focus_range], "Ann");

        let (owner, part) = part_at(db, file, at(text, "count")).unwrap();
        assert!(owner == put_sym);
        assert_eq!(part, (PartKind::Parameter, 0));
        let (owner, part) = part_at(db, file, at(text, "T>")).unwrap();
        assert!(owner == box_sym);
        assert_eq!(part, (PartKind::TypeParameter, 0));
        assert!(part_at(db, file, at(text, "ignored")).is_none());
    }

    #[test]
    fn java_declarator_and_record_component_parts_align_with_declaration_nodes() {
        let text = "@interface Ann {} class C { @Ann int first, second; }\n\
                    enum E { @Ann ITEM }\n\
                    record Pair(@Ann int left, int right) {}";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        db.seal_workspace();
        let db = db.db();
        for name in ["first", "second", "ITEM"] {
            let symbol = crate::symbol_at(db, file, at(text, name)).unwrap();
            let annotation = declaration_part(db, &symbol, &[(PartKind::Annotation, 0)]).unwrap();
            assert_eq!(&text[annotation.focus_range], "Ann", "{name}");
        }
        let pair = crate::symbol_at(db, file, at(text, "Pair")).unwrap();
        for (index, name) in [(0, "left"), (1, "right")] {
            let component = declaration_part(db, &pair, &[(PartKind::Parameter, index)]).unwrap();
            assert_eq!(&text[component.focus_range], name);
            let (owner, part) = part_at(db, file, at(text, name)).unwrap();
            assert!(owner == pair);
            assert_eq!(part, (PartKind::Parameter, index));
        }
    }

    #[test]
    fn declaration_part_splits_kotlin_class_parameter_annotation_roles() {
        let text = "package p\n\
                    annotation class PropAnn\n\
                    annotation class ParamAnn\n\
                    class Box(@property:PropAnn @param:ParamAnn val size: Int)\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(text);
        db.seal_workspace();
        let db = db.db();

        let prop = crate::symbol_at(db, file, at(text, "size")).unwrap();
        let prop_ann = declaration_part(db, &prop, &[(PartKind::Annotation, 0)]).unwrap();
        assert_eq!(&text[prop_ann.focus_range], "PropAnn");
        assert!(declaration_part(db, &prop, &[(PartKind::Annotation, 1)]).is_none());
    }
}
