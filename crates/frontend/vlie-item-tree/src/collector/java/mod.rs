// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java ItemTree extraction.

use std::sync::Arc;

use rowan::NodeOrToken;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_parse_queries::ast::java::{HasNameRefs, ImportDecl, ImportModuleDecl};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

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
    fill_implicit_permits(col.package.as_ref(), &col.imports, &mut col.items);
}

// ── Implicit permits ─────────────────────────────────────────────────────────

/// JLS 8.1.6 and 9.1.4: a sealed class or interface with no `permits` clause
/// permits exactly the classes of its compilation unit that name it as a
/// direct supertype. Computed here, once, so every later check reads one
/// permitted list whether it was written or implied.
///
/// Each direct supertype reference is resolved against the compilation unit's
/// declared classes using lexical scope, package qualification, explicit
/// single-type/static imports, and on-demand wildcard imports; each permitted
/// class is listed by its path from the top-level class, which resolves from
/// anywhere in the file.
pub(crate) fn fill_implicit_permits(
    package: Option<&PackageName>,
    imports: &[ImportItem],
    items: &mut [Item],
) {
    if !needs_implicit_permits(items) {
        return;
    }
    let subtypes = SubtypeIndex::build(package, imports, items);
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
    let subtypes = SubtypeIndex::build(tree.package.as_ref(), &tree.imports, &tree.items);
    subtypes.direct_subtypes(&path)
}

/// Compilation-unit classes indexed by resolved direct supertype path,
/// keeping declaration order so implicit `permits` resolution is `O(C + S)`.
struct SubtypeIndex {
    by_super: FxHashMap<Vec<Name>, Vec<crate::TypeRef>>,
}

struct CuClassIndex<'a> {
    pkg_segs: &'a [Name],
    imports: &'a [ImportItem],
    declared: FxHashSet<Vec<Name>>,
    raw_supers: FxHashMap<Vec<Name>, Vec<Vec<Name>>>,
}

impl SubtypeIndex {
    fn build(package: Option<&PackageName>, imports: &[ImportItem], items: &[Item]) -> Self {
        let mut declared = FxHashSet::default();
        let mut raw_supers = FxHashMap::default();
        let mut path = Vec::new();
        for item in items {
            if let Item::Class(class) = item {
                collect_declared_classes(class, &mut path, &mut declared, &mut raw_supers);
            }
        }
        let cu = CuClassIndex {
            pkg_segs: package.map_or(&[][..], PackageName::segments),
            imports,
            declared,
            raw_supers,
        };
        let mut by_super: FxHashMap<Vec<Name>, Vec<crate::TypeRef>> = FxHashMap::default();
        for item in items {
            if let Item::Class(class) = item {
                gather_direct_subtypes(class, &mut path, &cu, &mut by_super);
            }
        }
        Self { by_super }
    }

    fn direct_subtypes(&self, path: &[Name]) -> Box<[crate::TypeRef]> {
        self.by_super
            .get(path)
            .map(|subtypes| subtypes.clone().into_boxed_slice())
            .unwrap_or_default()
    }
}

fn written_super_paths(class: &crate::ClassItem) -> Vec<Vec<Name>> {
    class
        .superclass
        .iter()
        .chain(class.interfaces.iter())
        .filter_map(|supertype| {
            let crate::TypeRef::Named {
                qualifier, name, ..
            } = supertype.unannotated()
            else {
                return None;
            };
            let mut full_ref = Vec::with_capacity(qualifier.len() + 1);
            full_ref.extend(qualifier.iter().cloned());
            full_ref.push(name.clone());
            Some(full_ref)
        })
        .collect()
}

fn collect_declared_classes(
    class: &crate::ClassItem,
    path: &mut Vec<Name>,
    declared: &mut FxHashSet<Vec<Name>>,
    raw_supers: &mut FxHashMap<Vec<Name>, Vec<Vec<Name>>>,
) {
    let Some(name) = &class.name else {
        return;
    };
    path.push(name.clone());
    declared.insert(path.clone());
    let supers = written_super_paths(class);
    if !supers.is_empty() {
        raw_supers.insert(path.clone(), supers);
    }
    for member in class.members.iter() {
        if let crate::MemberItem::Nested(nested) = member {
            collect_declared_classes(nested, path, declared, raw_supers);
        }
    }
    path.pop();
}

fn gather_direct_subtypes(
    class: &crate::ClassItem,
    enclosing: &mut Vec<Name>,
    cu: &CuClassIndex<'_>,
    by_super: &mut FxHashMap<Vec<Name>, Vec<crate::TypeRef>>,
) {
    let Some(name) = &class.name else {
        return;
    };
    let sub_ref = crate::TypeRef::named(enclosing.as_slice(), name.clone());
    let mut sub_path = Vec::with_capacity(enclosing.len() + 1);
    sub_path.extend_from_slice(enclosing);
    sub_path.push(name.clone());
    let mut seen_targets: Vec<Vec<Name>> = Vec::new();
    for full_ref in written_super_paths(class) {
        // Exclude `Sub`'s own supertypes from hierarchy member lookup when
        // resolving `Sub`'s direct supertype clauses (JLS 8.1.4).
        let mut active_supers = FxHashSet::default();
        active_supers.insert(sub_path.clone());
        if let Some(target) = cu.resolve_cu_supertype(&full_ref, enclosing, &mut active_supers)
            && !seen_targets.contains(&target)
        {
            seen_targets.push(target.clone());
            by_super.entry(target).or_default().push(sub_ref.clone());
        }
    }
    enclosing.push(name.clone());
    for member in class.members.iter() {
        if let crate::MemberItem::Nested(nested) = member {
            gather_direct_subtypes(nested, enclosing, cu, by_super);
        }
    }
    enclosing.pop();
}

impl CuClassIndex<'_> {
    /// Resolve member type `seg` declared directly in `owner` or inherited
    /// through `owner`'s transitive compilation-unit supertypes (BFS, cycle-
    /// guarded via `active_supers`). A direct member `[owner..., seg]` wins
    /// over inherited ones.
    fn resolve_member_in_hierarchy(
        &self,
        owner: &[Name],
        seg: &Name,
        active_supers: &mut FxHashSet<Vec<Name>>,
    ) -> Option<Vec<Name>> {
        let mut direct = Vec::with_capacity(owner.len() + 1);
        direct.extend_from_slice(owner);
        direct.push(seg.clone());
        if self.declared.contains(&direct) {
            return Some(direct);
        }

        let owner_vec = owner.to_vec();
        let mut visited = FxHashSet::default();
        let mut queue = std::collections::VecDeque::new();
        visited.insert(owner_vec.clone());
        queue.push_back(owner_vec);

        while let Some(curr) = queue.pop_front() {
            let Some(raw_supers) = self.raw_supers.get(&curr) else {
                continue;
            };
            if !active_supers.insert(curr.clone()) {
                continue;
            }
            let curr_enclosing = &curr[..curr.len().saturating_sub(1)];
            let mut resolved_supers = Vec::new();
            for raw_sup in raw_supers {
                if let Some(sup) = self.resolve_cu_supertype(raw_sup, curr_enclosing, active_supers)
                {
                    resolved_supers.push(sup);
                }
            }
            active_supers.remove(&curr);

            for sup in resolved_supers {
                let mut candidate = Vec::with_capacity(sup.len() + 1);
                candidate.extend_from_slice(&sup);
                candidate.push(seg.clone());
                if self.declared.contains(&candidate) {
                    return Some(candidate);
                }
                if visited.insert(sup.clone()) {
                    queue.push_back(sup);
                }
            }
        }
        None
    }

    /// Follow a chain of member-type segments `rest` starting from `current`,
    /// resolving each step directly or through inherited CU supertypes.
    fn resolve_member_chain(
        &self,
        mut current: Vec<Name>,
        rest: &[Name],
        active_supers: &mut FxHashSet<Vec<Name>>,
    ) -> Option<Vec<Name>> {
        for seg in rest {
            current = self.resolve_member_in_hierarchy(&current, seg, active_supers)?;
        }
        Some(current)
    }

    /// Resolve a written supertype reference `full_ref` from `sub_enclosing` to
    /// a class declared in the same compilation unit.
    fn resolve_cu_supertype(
        &self,
        full_ref: &[Name],
        sub_enclosing: &[Name],
        active_supers: &mut FxHashSet<Vec<Name>>,
    ) -> Option<Vec<Name>> {
        let (first, rest) = full_ref.split_first()?;

        // 1. Innermost-to-outermost lexical scope walk. Binding `first` stops
        //    the walk without falling through to outer scopes or imports.
        for len in (0..=sub_enclosing.len()).rev() {
            let resolved_first = if len > 0 {
                self.resolve_member_in_hierarchy(&sub_enclosing[..len], first, active_supers)
            } else {
                let top = vec![first.clone()];
                self.declared.contains(&top).then_some(top)
            };
            if let Some(start) = resolved_first {
                return self.resolve_member_chain(start, rest, active_supers);
            }
        }

        // 2. Package-qualified reference matching this compilation unit's package.
        if !self.pkg_segs.is_empty()
            && let Some(local) = full_ref.strip_prefix(self.pkg_segs)
            && let Some((top, tail)) = local.split_first()
        {
            let start = vec![top.clone()];
            if self.declared.contains(&start) {
                return self.resolve_member_chain(start, tail, active_supers);
            }
        }

        // 3. Explicit single-type or single-static import matching `first`.
        //    An explicit external import shadows on-demand imports and stops.
        let mut matched_explicit = false;
        for import in self.imports {
            let expanded = match import {
                ImportItem::Named { path, .. } if path.last() == Some(first) => {
                    let mut v = Vec::with_capacity(path.len() + rest.len());
                    v.extend_from_slice(path);
                    v.extend_from_slice(rest);
                    v
                }
                ImportItem::StaticNamed { path, member, .. } if member == first => {
                    let mut v = Vec::with_capacity(path.len() + 1 + rest.len());
                    v.extend_from_slice(path);
                    v.push(member.clone());
                    v.extend_from_slice(rest);
                    v
                }
                _ => continue,
            };
            matched_explicit = true;
            if let Some(local) = expanded.strip_prefix(self.pkg_segs)
                && let Some((top, tail)) = local.split_first()
            {
                let start = vec![top.clone()];
                if self.declared.contains(&start)
                    && let Some(target) = self.resolve_member_chain(start, tail, active_supers)
                {
                    return Some(target);
                }
            }
        }
        if matched_explicit {
            return None;
        }

        // 4. On-demand wildcard import matching `[package..., declared]`.
        for import in self.imports {
            let (ImportItem::Star { path: prefix } | ImportItem::StaticStar { path: prefix }) =
                import
            else {
                continue;
            };
            let mut expanded = Vec::with_capacity(prefix.len() + full_ref.len());
            expanded.extend_from_slice(prefix);
            expanded.extend_from_slice(full_ref);
            if let Some(local) = expanded.strip_prefix(self.pkg_segs)
                && let Some((top, tail)) = local.split_first()
            {
                let start = vec![top.clone()];
                if self.declared.contains(&start)
                    && let Some(target) = self.resolve_member_chain(start, tail, active_supers)
                {
                    return Some(target);
                }
            }
        }
        None
    }
}

fn fill_class_permits(class: &mut crate::ClassItem, path: &mut Vec<Name>, subtypes: &SubtypeIndex) {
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
        let (plain_sf, _) =
            db.add_java("class Base {} class Child extends Base {} enum Plain { A }");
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
        fill_implicit_permits(
            plain_tree.package.as_ref(),
            &plain_tree.imports,
            &mut plain_items,
        );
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

    #[test]
    fn implicit_permits_respects_package_lexical_scope_and_imports() {
        let mut db = TestDb::new();
        let (pkg_qualified_sf, _) = db.add_java(
            "package p;\n\
             sealed interface Shape {}\n\
             final class Circle implements p.Shape {}\n\
             class Outer { sealed interface Inner {} }\n\
             final class Sub implements p.Outer.Inner {}\n",
        );
        let (siblings_sf, _) = db.add_java(
            "package p;\n\
             class A {\n\
                 sealed interface Node {}\n\
                 final class SubA implements Node {}\n\
             }\n\
             class B {\n\
                 sealed interface Node {}\n\
                 final class SubB implements Node {}\n\
             }\n\
             class C { final class SubC implements Node {} }\n\
             class D { final class SubD implements A.Node {} }\n\
             class Shadow {\n\
                 class A {}\n\
                 final class SubShadow implements A.Node {}\n\
             }\n",
        );
        let (external_import_sf, _) = db.add_java(
            "package p;\n\
             import other.Node;\n\
             import p.A.*;\n\
             class A { sealed interface Node {} }\n\
             final class Sub implements Node {}\n",
        );
        let (explicit_import_sf, _) = db.add_java(
            "package p;\n\
             import p.Outer.Inner;\n\
             class Outer { sealed interface Inner {} }\n\
             final class Sub implements Inner {}\n",
        );
        let (wildcard_import_sf, _) = db.add_java(
            "package p;\n\
             import p.Outer.*;\n\
             class Outer { sealed interface Inner {} }\n\
             final class Sub implements Inner {}\n",
        );
        db.seal_workspace();

        // 1. Package-qualified `p.Shape` and `p.Outer.Inner`.
        let pkg_tree = crate::queries::item_tree(db.db(), pkg_qualified_sf);
        let Item::Class(shape) = &pkg_tree.items[0] else {
            panic!("expected Shape");
        };
        assert_eq!(permit_names(shape), vec!["Circle"]);
        let Item::Class(outer) = &pkg_tree.items[2] else {
            panic!("expected Outer");
        };
        let crate::MemberItem::Nested(inner) = &outer.members[0] else {
            panic!("expected Inner");
        };
        assert_eq!(permit_names(inner), vec!["Sub"]);
        assert_eq!(
            implied_permits(pkg_tree, &[SmolStr::new("Outer"), SmolStr::new("Inner")]).len(),
            1
        );

        // 2. Sibling nested sealed interfaces with the same simple name + lexical shadowing.
        let sib_tree = crate::queries::item_tree(db.db(), siblings_sf);
        let Item::Class(a) = &sib_tree.items[0] else {
            panic!("expected A");
        };
        let crate::MemberItem::Nested(a_node) = &a.members[0] else {
            panic!("expected A.Node");
        };
        assert_eq!(permit_names(a_node), vec!["A.SubA", "D.SubD"]);

        let Item::Class(b) = &sib_tree.items[1] else {
            panic!("expected B");
        };
        let crate::MemberItem::Nested(b_node) = &b.members[0] else {
            panic!("expected B.Node");
        };
        assert_eq!(permit_names(b_node), vec!["B.SubB"]);

        // 3. Explicit external import `import other.Node` shadows `import p.A.*`.
        let ext_tree = crate::queries::item_tree(db.db(), external_import_sf);
        let Item::Class(ext_a) = &ext_tree.items[0] else {
            panic!("expected A");
        };
        let crate::MemberItem::Nested(ext_node) = &ext_a.members[0] else {
            panic!("expected A.Node");
        };
        assert!(permit_names(ext_node).is_empty());

        // 4. Explicit `import p.Outer.Inner` and wildcard `import p.Outer.*`.
        for sf in [explicit_import_sf, wildcard_import_sf] {
            let tree = crate::queries::item_tree(db.db(), sf);
            let Item::Class(outer) = &tree.items[0] else {
                panic!("expected Outer");
            };
            let crate::MemberItem::Nested(inner) = &outer.members[0] else {
                panic!("expected Inner");
            };
            assert_eq!(permit_names(inner), vec!["Sub"]);
        }
    }

    #[test]
    fn implicit_permits_resolves_inherited_cu_member_types() {
        let mut db = TestDb::new();
        let (inherited_sf, _) = db.add_java(
            "class Base { sealed interface S {} }\n\
             class Derived extends Base {\n\
                 final class Sub1 implements S {}\n\
                 final class Sub2 implements Derived.S {}\n\
             }\n\
             final class Top implements Derived.S {}\n\
             final class OwnSuper extends Base implements S {}\n\
             final class OwnQualified extends Base implements OwnQualified.S {}\n",
        );
        let (forward_and_multilevel_sf, _) = db.add_java(
            "package p;\n\
             final class Top implements C.S {}\n\
             final class PkgQualified implements p.C.S {}\n\
             class C extends B {\n\
                 final class Sub implements S {}\n\
             }\n\
             class B extends A {}\n\
             class A { sealed interface S {} }\n",
        );
        let (cyclic_sf, _) = db.add_java(
            "class A extends B { sealed interface S {} }\n\
             class B extends A { final class Sub implements S {} }\n\
             class Cyc1 extends Cyc2 {}\n\
             class Cyc2 extends Cyc1 { final class Sub implements Missing {} }\n",
        );
        let (shadow_sf, _) = db.add_java(
            "class Base { sealed interface S {} }\n\
             class Derived extends Base {\n\
                 sealed interface S {}\n\
                 final class Sub implements S {}\n\
             }\n\
             class Outer {\n\
                 sealed interface T {}\n\
                 class Parent { sealed interface T {} }\n\
                 class Child extends Parent {\n\
                     final class Sub implements T {}\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();

        // 1. Direct inherited member type (unqualified in Derived, qualified in Derived and top-level),
        //    while excluding Sub's own supertypes.
        let inh_tree = crate::queries::item_tree(db.db(), inherited_sf);
        let Item::Class(base) = &inh_tree.items[0] else {
            panic!("expected Base");
        };
        let crate::MemberItem::Nested(base_s) = &base.members[0] else {
            panic!("expected Base.S");
        };
        assert_eq!(
            permit_names(base_s),
            vec!["Derived.Sub1", "Derived.Sub2", "Top"]
        );

        // 2. Forward declarations and multi-level inheritance (including package-qualified).
        let fwd_tree = crate::queries::item_tree(db.db(), forward_and_multilevel_sf);
        let Item::Class(a_cls) = &fwd_tree.items[4] else {
            panic!("expected A");
        };
        let crate::MemberItem::Nested(a_s) = &a_cls.members[0] else {
            panic!("expected A.S");
        };
        assert_eq!(permit_names(a_s), vec!["Top", "PkgQualified", "C.Sub"]);

        // 3. Cyclic classes terminate cleanly and resolve inherited member types.
        let cyc_tree = crate::queries::item_tree(db.db(), cyclic_sf);
        let Item::Class(cyc_a) = &cyc_tree.items[0] else {
            panic!("expected A");
        };
        let crate::MemberItem::Nested(cyc_s) = &cyc_a.members[0] else {
            panic!("expected A.S");
        };
        assert_eq!(permit_names(cyc_s), vec!["B.Sub"]);

        // 4. Lexical shadowing: direct member beats inherited; inherited member of
        //    inner enclosing class beats member of outer enclosing class.
        let sh_tree = crate::queries::item_tree(db.db(), shadow_sf);
        let Item::Class(sh_base) = &sh_tree.items[0] else {
            panic!("expected Base");
        };
        let crate::MemberItem::Nested(sh_base_s) = &sh_base.members[0] else {
            panic!("expected Base.S");
        };
        assert!(permit_names(sh_base_s).is_empty());

        let Item::Class(sh_derived) = &sh_tree.items[1] else {
            panic!("expected Derived");
        };
        let crate::MemberItem::Nested(sh_derived_s) = &sh_derived.members[0] else {
            panic!("expected Derived.S");
        };
        assert_eq!(permit_names(sh_derived_s), vec!["Derived.Sub"]);

        let Item::Class(outer) = &sh_tree.items[2] else {
            panic!("expected Outer");
        };
        let crate::MemberItem::Nested(outer_t) = &outer.members[0] else {
            panic!("expected Outer.T");
        };
        assert!(permit_names(outer_t).is_empty());

        let crate::MemberItem::Nested(parent) = &outer.members[1] else {
            panic!("expected Outer.Parent");
        };
        let crate::MemberItem::Nested(parent_t) = &parent.members[0] else {
            panic!("expected Outer.Parent.T");
        };
        assert_eq!(permit_names(parent_t), vec!["Outer.Child.Sub"]);
    }
}
