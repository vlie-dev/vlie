// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java ItemTree extraction.

use std::sync::Arc;

use rowan::NodeOrToken;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::ast::java::{HasNameRefs, ImportDecl, ImportModuleDecl};
use vlie_parser::{AstNode, SyntaxNode};

use crate::ImportSpan;
use crate::collector::{
    ClassKind, ImportItem, Item, ItemTreeCollector, Name, PackageName, collect_qualified_name,
};

pub(super) mod attr;
pub(crate) mod class;
pub(super) mod module;

use self::class::*;
use self::module::*;

/// Walk a Java `SOURCE_FILE` CST root and populate the collector.
pub(super) fn collect_java(col: &mut ItemTreeCollector, root: &SyntaxNode) {
    for child in root.children() {
        match child.kind() {
            SyntaxKind::PACKAGE_DECL => collect_package(col, &child),
            SyntaxKind::IMPORT_DECL => collect_import(col, &child),
            SyntaxKind::IMPORT_MODULE_DECL => collect_module_import(col, &child),
            SyntaxKind::CLASS_DECL => {
                if let Some(item) = collect_class(col, &child, ClassKind::Class) {
                    col.items.push(Item::Class(Arc::new(item)));
                }
            }
            SyntaxKind::INTERFACE_DECL => {
                if let Some(item) = collect_class(col, &child, ClassKind::Interface) {
                    col.items.push(Item::Class(Arc::new(item)));
                }
            }
            SyntaxKind::ENUM_DECL => {
                if let Some(item) = collect_class(col, &child, ClassKind::Enum) {
                    col.items.push(Item::Class(Arc::new(item)));
                }
            }
            SyntaxKind::RECORD_DECL => {
                if let Some(item) = collect_class(col, &child, ClassKind::Record) {
                    col.items.push(Item::Class(Arc::new(item)));
                }
            }
            SyntaxKind::ANNOTATION_DECL => {
                if let Some(item) = collect_class(col, &child, ClassKind::AnnotationDecl) {
                    col.items.push(Item::Class(Arc::new(item)));
                }
            }
            SyntaxKind::MODULE_DECL => {
                if let Some(item) = collect_module(col, &child) {
                    col.items.push(Item::Module(item));
                }
            }
            _ => {}
        }
    }
    fill_implicit_permits(&mut col.items);
}

// ── Implicit permits ─────────────────────────────────────────────────────────

/// JLS 8.1.6 and 9.1.4: a sealed class or interface with no `permits` clause
/// permits exactly the classes of its compilation unit that name it as a
/// direct supertype. Computed here, once, so every later check reads one
/// permitted list whether it was written or implied.
///
/// A supertype names the sealed type when its simple name matches and its
/// qualifier, if any, is a trailing part of the sealed type's enclosing path;
/// each permitted class is listed by its path from the top-level class, which
/// resolves from anywhere in the file.
pub(crate) fn fill_implicit_permits(items: &mut [Item]) {
    if !needs_implicit_permits(items) {
        return;
    }
    let subtypes = SubtypeIndex::build(items);
    for item in items.iter_mut() {
        if let Item::Class(class) = item
            && class_needs_implicit_permits(class)
        {
            fill_class_permits(Arc::make_mut(class), &mut Vec::new(), &subtypes);
        }
    }
}

fn needs_implicit_permits(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Class(class) => class_needs_implicit_permits(class),
        _ => false,
    })
}

fn class_needs_implicit_permits(class: &crate::ClassItem) -> bool {
    if class.name.is_none() {
        return false;
    }
    if (class.modifiers.is_sealed() || class.is_implicitly_sealed_enum())
        && class.permits.is_empty()
    {
        return true;
    }
    class.members.iter().any(|member| match member {
        crate::MemberItem::Nested(nested) => class_needs_implicit_permits(nested),
        _ => false,
    })
}

/// The classes of `tree`'s compilation unit that name the class or interface
/// at `class_path` as a direct supertype, which is what a sealed one permits
/// when it writes no `permits` clause, or none that its release reads.
pub fn implied_permits(tree: &crate::ItemTree, class_path: &[SmolStr]) -> Box<[crate::TypeRef]> {
    let path: Vec<Name> = class_path.iter().cloned().map(Name::new).collect();
    let mut out = Vec::new();
    for item in &tree.items {
        if let Item::Class(class) = item {
            collect_direct_subtypes(class, &mut Vec::new(), &path, &mut out);
        }
    }
    out.into_boxed_slice()
}

fn collect_direct_subtypes(
    class: &crate::ClassItem,
    current_path: &mut Vec<Name>,
    target: &[Name],
    out: &mut Vec<crate::TypeRef>,
) {
    let Some(name) = &class.name else {
        return;
    };
    current_path.push(name.clone());
    let matches = class
        .superclass
        .iter()
        .chain(class.interfaces.iter())
        .any(|s| names_class(s, target));
    if matches {
        let (simple, enclosing) = current_path.split_last().expect("a class path is non-empty");
        out.push(crate::TypeRef::named(enclosing, simple.clone()));
    }
    for member in class.members.iter() {
        if let crate::MemberItem::Nested(nested) = member {
            collect_direct_subtypes(nested, current_path, target, out);
        }
    }
    current_path.pop();
}

/// Compilation-unit classes indexed by each direct supertype's simple name,
/// keeping declaration order so implicit `permits` resolution is `O(C + S)`.
struct SubtypeIndex {
    classes: Vec<Vec<Name>>,
    by_super: FxHashMap<Name, Vec<(usize, Box<[Name]>)>>,
}

impl SubtypeIndex {
    fn build(items: &[Item]) -> Self {
        let mut index = Self {
            classes: Vec::new(),
            by_super: FxHashMap::default(),
        };
        for item in items {
            if let Item::Class(class) = item {
                index.gather(class, &mut Vec::new());
            }
        }
        index
    }

    fn gather(&mut self, class: &crate::ClassItem, path: &mut Vec<Name>) {
        let Some(name) = &class.name else {
            return;
        };
        path.push(name.clone());
        let idx = self.classes.len();
        self.classes.push(path.clone());
        for supertype in class.superclass.iter().chain(class.interfaces.iter()) {
            if let crate::TypeRef::Named {
                qualifier, name, ..
            } = supertype.unannotated()
            {
                self.by_super
                    .entry(name.clone())
                    .or_default()
                    .push((idx, qualifier.clone()));
            }
        }
        for member in class.members.iter() {
            if let crate::MemberItem::Nested(nested) = member {
                self.gather(nested, path);
            }
        }
        path.pop();
    }

    fn direct_subtypes(&self, path: &[Name]) -> Box<[crate::TypeRef]> {
        let Some((simple, enclosing)) = path.split_last() else {
            return Box::default();
        };
        let Some(candidates) = self.by_super.get(simple) else {
            return Box::default();
        };
        let mut out = Vec::new();
        let mut last_idx = None;
        for (idx, qualifier) in candidates {
            if last_idx == Some(*idx) {
                continue;
            }
            if enclosing.ends_with(qualifier) {
                last_idx = Some(*idx);
                let sub_path = &self.classes[*idx];
                let (sub_simple, sub_enclosing) =
                    sub_path.split_last().expect("a class path is non-empty");
                out.push(crate::TypeRef::named(sub_enclosing, sub_simple.clone()));
            }
        }
        out.into_boxed_slice()
    }
}

fn fill_class_permits(
    class: &mut crate::ClassItem,
    path: &mut Vec<Name>,
    subtypes: &SubtypeIndex,
) {
    let Some(name) = class.name.clone() else {
        return;
    };
    path.push(name);
    // An enum with a constant body is sealed with no `permits` clause (JLS
    // 8.9), so it permits its compilation unit's subclasses as well, as
    // javac reads it: a subclass there then breaks only the sealed rules.
    if (class.modifiers.is_sealed() || class.is_implicitly_sealed_enum())
        && class.permits.is_empty()
    {
        class.permits = subtypes.direct_subtypes(path);
    }
    for member in class.members.iter_mut() {
        if let crate::MemberItem::Nested(nested) = member
            && class_needs_implicit_permits(nested)
        {
            fill_class_permits(Arc::make_mut(nested), path, subtypes);
        }
    }
    path.pop();
}

/// Whether the supertype reference `supertype` names the class at `path`.
fn names_class(supertype: &crate::TypeRef, path: &[Name]) -> bool {
    let crate::TypeRef::Named {
        qualifier, name, ..
    } = supertype.unannotated()
    else {
        return false;
    };
    let Some((simple, enclosing)) = path.split_last() else {
        return false;
    };
    name == simple && enclosing.ends_with(qualifier)
}

// ── Package ──────────────────────────────────────────────────────────────────

fn collect_package(col: &mut ItemTreeCollector, node: &SyntaxNode) {
    let segs = collect_qualified_name(node);
    if !segs.is_empty() {
        col.package = Some(PackageName(segs));
    }
    col.file_annotations.extend(attr::java_annotations(node));
}

// ── Imports ──────────────────────────────────────────────────────────────────

/// The name of the import `node` as javac's parser reads it, and whether it
/// ends in `*`: an identifier, then `.` and an identifier or `*` at least
/// once, up to the first token that breaks that shape. `None` when no such
/// name stands before it, as in `import foo @bar;` or `import foo.;`: javac
/// enters no import whose name it couldn't read, so that import declares
/// nothing and reports nothing past its syntax error (ADR-0530). A fault
/// after a whole name, such as a missing `;` or `import java.lang @A;`,
/// leaves the name standing, and javac still resolves it. The offsets are
/// those of the `.` before each identifier after the first, where javac's
/// `JCFieldAccess` for the name up to there sits.
fn import_name(node: &SyntaxNode) -> Option<(Vec<Name>, bool, Vec<rowan::TextSize>)> {
    let mut segments: Vec<Name> = Vec::new();
    let mut selectors = Vec::new();
    let mut after_dot = false;
    let mut star = false;
    for element in node.children_with_tokens() {
        let kind = element.kind();
        if kind.is_trivia() {
            continue;
        }
        if segments.is_empty() && matches!(kind, SyntaxKind::IMPORT_KW | SyntaxKind::STATIC_KW) {
            continue;
        }
        if star {
            break;
        }
        let ident = match &element {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => n
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| Name::new(t.text())),
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(Name::new(t.text())),
            _ => None,
        };
        match (ident, kind) {
            (Some(name), _) if segments.is_empty() || after_dot => {
                segments.push(name);
                after_dot = false;
            }
            (None, SyntaxKind::DOT) if !segments.is_empty() && !after_dot => {
                after_dot = true;
                selectors.push(element.text_range().start());
            }
            (None, SyntaxKind::STAR) if after_dot => {
                star = true;
                after_dot = false;
                selectors.pop();
            }
            _ => break,
        }
    }
    (!after_dot && segments.len() + usize::from(star) >= 2).then_some((segments, star, selectors))
}

fn collect_import(col: &mut ItemTreeCollector, node: &SyntaxNode) {
    if let Some((item, _)) = import_decl(node) {
        col.imports.push(item);
    }
}

/// The import the `IMPORT_DECL` node `node` declares and where it is
/// written, or `None` when javac enters no import for it.
pub(crate) fn import_decl(node: &SyntaxNode) -> Option<(ImportItem, ImportSpan)> {
    let import = ImportDecl::cast(node.clone())?;
    let (mut path_segs, is_star, selectors) = import_name(node)?;
    let is_static = import.static_token().is_some();

    let item = if is_static {
        if is_star {
            ImportItem::StaticStar {
                path: path_segs.into_boxed_slice(),
            }
        } else {
            let member = path_segs
                .pop()
                .expect("invariant: an import name has at least two segments");
            ImportItem::StaticNamed {
                path: path_segs.into_boxed_slice(),
                member,
                alias: None,
            }
        }
    } else if is_star {
        ImportItem::Star {
            path: path_segs.into_boxed_slice(),
        }
    } else {
        ImportItem::Named {
            path: path_segs.into_boxed_slice(),
            alias: None,
        }
    };
    let span = node.text_range();
    // javac reports at the `.` before a single-type import's last name, and
    // at the declaration's start for every other import.
    let selected_at = match selectors.last() {
        Some(&last) if matches!(item, ImportItem::Named { .. }) => last,
        _ => span.start(),
    };
    let selectors = selectors.into_boxed_slice();
    Some((
        item,
        ImportSpan {
            span,
            selected_at,
            selectors,
        },
    ))
}

/// Collect an `import module M;` declaration (JEP 511) into
/// [`ImportItem::Module`].
fn collect_module_import(col: &mut ItemTreeCollector, node: &SyntaxNode) {
    if let Some((item, _)) = module_import(node) {
        col.imports.push(item);
    }
}

/// The `import module M;` declaration (JEP 511) the `IMPORT_MODULE_DECL`
/// node `node` writes, as an [`ImportItem::Module`], and where it is
/// written. The `module` restricted keyword is bumped as a bare token by the
/// parser and is not wrapped in a `NAME_REF`, so only the dotted module-name
/// segments are gathered here.
pub(crate) fn module_import(node: &SyntaxNode) -> Option<(ImportItem, ImportSpan)> {
    let import = ImportModuleDecl::cast(node.clone())?;
    let name_segs: Vec<Name> = import
        .name_refs()
        .filter_map(|name| name_node_text(name.syntax()))
        .collect();
    if name_segs.is_empty() {
        return None;
    }
    let span = node.text_range();
    Some((
        ImportItem::Module {
            name: name_segs.into_boxed_slice(),
        },
        ImportSpan {
            span,
            selected_at: span.start(),
            selectors: Box::default(),
        },
    ))
}

// ── Name helpers ──────────────────────────────────────────────────────────────

pub(super) fn java_name(node: &SyntaxNode) -> Option<Name> {
    // A binding name is wrapped in a NAME node; fall back to a bare IDENT token.
    if let Some(name) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| name_node_text(&n))
    {
        return Some(name);
    }
    node.children_with_tokens()
        .filter_map(|c| match c {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(Name::new(t.text())),
            _ => None,
        })
        .next()
}

/// Text of the IDENT inside a NAME (or NAME_REF) node.
pub(super) fn name_node_text(node: &SyntaxNode) -> Option<Name> {
    node.children_with_tokens().find_map(|c| match c {
        NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(Name::new(t.text())),
        _ => None,
    })
}

pub(super) fn java_name_at(node: &SyntaxNode, n: usize) -> Option<Name> {
    node.children_with_tokens()
        .filter_map(|c| match c {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(Name::new(t.text())),
            _ => None,
        })
        .nth(n)
}

pub(super) fn java_name_or_error(node: &SyntaxNode) -> Name {
    java_name(node).unwrap_or_else(|| Name::new(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn permit_names(class: &crate::ClassItem) -> Vec<String> {
        class
            .permits
            .iter()
            .map(|ty| match ty {
                crate::TypeRef::Named {
                    qualifier, name, ..
                } => {
                    if qualifier.is_empty() {
                        name.as_str().to_owned()
                    } else {
                        let prefix = qualifier
                            .iter()
                            .map(Name::as_str)
                            .collect::<Vec<_>>()
                            .join(".");
                        format!("{prefix}.{name}")
                    }
                }
                other => panic!("expected named permit, got {other:?}"),
            })
            .collect()
    }

    #[test]
    fn fill_implicit_permits_handles_sealed_and_enum_and_skips_plain_classes() {
        let mut db = TestDb::new();
        let (plain_sf, _) = db.add_java("class Base {} class Child extends Base {} enum Plain { A }");
        let (sealed_sf, _) = db.add_java(
            "sealed interface Shape {} \
             final class Circle implements Shape {} \
             class Outer { sealed class Inner {} final class Sub extends Outer.Inner {} } \
             enum WithBody { A { void f() {} }; } \
             class EnumSub extends WithBody {}",
        );
        db.seal_workspace();

        // Plain classes are skipped without cloning their Arc<ClassItem>.
        let plain_tree = crate::queries::item_tree(db.db(), plain_sf);
        let mut plain_items = plain_tree.items.clone();
        let Item::Class(before_ptr) = &plain_items[0] else {
            panic!("expected Base");
        };
        let saved = Arc::clone(before_ptr);
        fill_implicit_permits(&mut plain_items);
        let Item::Class(after_ptr) = &plain_items[0] else {
            panic!("expected Base");
        };
        assert!(Arc::ptr_eq(&saved, after_ptr));

        // Sealed interface, nested sealed class, and enum with constant body all
        // receive their direct subtypes in declaration order.
        let sealed_tree = crate::queries::item_tree(db.db(), sealed_sf);
        let Item::Class(shape) = &sealed_tree.items[0] else {
            panic!("expected Shape");
        };
        assert_eq!(permit_names(shape), vec!["Circle"]);

        let Item::Class(outer) = &sealed_tree.items[2] else {
            panic!("expected Outer");
        };
        let crate::MemberItem::Nested(inner) = &outer.members[0] else {
            panic!("expected Inner");
        };
        assert_eq!(permit_names(inner), vec!["Outer.Sub"]);

        let Item::Class(with_body) = &sealed_tree.items[3] else {
            panic!("expected WithBody");
        };
        assert_eq!(permit_names(with_body), vec!["EnumSub"]);
    }
}
