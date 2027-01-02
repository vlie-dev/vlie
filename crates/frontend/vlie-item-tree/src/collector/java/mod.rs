// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java ItemTree extraction.

use std::sync::Arc;

use rowan::NodeOrToken;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_parse_queries::ast::java::ImportDecl;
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
pub fn fill_implicit_permits(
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

/// What resolving the supertypes of one compilation unit has found so far.
#[derive(Default)]
struct SuperSearch {
    /// The classes whose supertype clauses are being resolved, whose own
    /// supertypes no lookup reads (JLS 8.1.4).
    active: FxHashSet<Vec<Name>>,
    /// The active classes a lookup passed over since the last clear.
    skipped: FxHashSet<Vec<Name>>,
    /// The direct supertypes of each class resolved without passing over
    /// another one, so they don't depend on where the search began. Without
    /// them each nesting level would resolve every level around it again.
    resolved: FxHashMap<Vec<Name>, Vec<Vec<Name>>>,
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
        let mut search = SuperSearch::default();
        for item in items {
            if let Item::Class(class) = item {
                gather_direct_subtypes(class, &mut path, &cu, &mut search, &mut by_super);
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
    search: &mut SuperSearch,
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
    // Exclude `Sub`'s own supertypes from hierarchy member lookup when
    // resolving `Sub`'s direct supertype clauses (JLS 8.1.4).
    search.active.insert(sub_path.clone());
    for full_ref in written_super_paths(class) {
        if let Some(target) = cu.resolve_cu_supertype(&full_ref, enclosing, search)
            && !seen_targets.contains(&target)
        {
            seen_targets.push(target.clone());
            by_super.entry(target).or_default().push(sub_ref.clone());
        }
    }
    search.active.remove(&sub_path);
    search.skipped.clear();
    enclosing.push(name.clone());
    for member in class.members.iter() {
        if let crate::MemberItem::Nested(nested) = member {
            gather_direct_subtypes(nested, enclosing, cu, search, by_super);
        }
    }
    enclosing.pop();
}

impl CuClassIndex<'_> {
    /// Resolve member type `seg` declared directly in `owner` or inherited
    /// through `owner`'s transitive compilation-unit supertypes (BFS, cycle-
    /// guarded via [`SuperSearch::active`]). A direct member `[owner..., seg]` wins
    /// over inherited ones.
    fn resolve_member_in_hierarchy(
        &self,
        owner: &[Name],
        seg: &Name,
        search: &mut SuperSearch,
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
            for sup in self.direct_supers(&curr, search) {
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

    /// The compilation-unit classes `class` names as direct supertypes, or
    /// none while its own clauses are being resolved.
    fn direct_supers(&self, class: &[Name], search: &mut SuperSearch) -> Vec<Vec<Name>> {
        let Some(written) = self.raw_supers.get(class) else {
            return Vec::new();
        };
        if search.active.contains(class) {
            search.skipped.insert(class.to_vec());
            return Vec::new();
        }
        if let Some(found) = search.resolved.get(class) {
            return found.clone();
        }
        search.active.insert(class.to_vec());
        let skipped_before = std::mem::take(&mut search.skipped);
        let enclosing = &class[..class.len().saturating_sub(1)];
        let supers: Vec<Vec<Name>> = written
            .iter()
            .filter_map(|full_ref| self.resolve_cu_supertype(full_ref, enclosing, search))
            .collect();
        search.active.remove(class);
        let skipped_any = !search.skipped.is_empty();
        search.skipped.remove(class);
        if !skipped_any {
            search.resolved.insert(class.to_vec(), supers.clone());
        }
        search.skipped.extend(skipped_before);
        supers
    }

    /// Follow a chain of member-type segments `rest` starting from `current`,
    /// resolving each step directly or through inherited CU supertypes.
    fn resolve_member_chain(
        &self,
        mut current: Vec<Name>,
        rest: &[Name],
        search: &mut SuperSearch,
    ) -> Option<Vec<Name>> {
        for seg in rest {
            current = self.resolve_member_in_hierarchy(&current, seg, search)?;
        }
        Some(current)
    }

    /// The class of this compilation unit the package-qualified `path` names.
    /// No qualified name, so no import either, reaches a class of the unnamed
    /// package (JLS 7.5).
    fn resolve_package_path(&self, path: &[Name], search: &mut SuperSearch) -> Option<Vec<Name>> {
        if self.pkg_segs.is_empty() {
            return None;
        }
        let (top, rest) = path.strip_prefix(self.pkg_segs)?.split_first()?;
        let start = vec![top.clone()];
        if !self.declared.contains(&start) {
            return None;
        }
        self.resolve_member_chain(start, rest, search)
    }

    /// Resolve a written supertype reference `full_ref` from `sub_enclosing` to
    /// a class declared in the same compilation unit.
    fn resolve_cu_supertype(
        &self,
        full_ref: &[Name],
        sub_enclosing: &[Name],
        search: &mut SuperSearch,
    ) -> Option<Vec<Name>> {
        let (first, rest) = full_ref.split_first()?;

        // 1. Innermost-to-outermost lexical scope walk. Binding `first` stops
        //    the walk without falling through to outer scopes or imports.
        for len in (0..=sub_enclosing.len()).rev() {
            let resolved_first = if len > 0 {
                self.resolve_member_in_hierarchy(&sub_enclosing[..len], first, search)
            } else {
                let top = vec![first.clone()];
                self.declared.contains(&top).then_some(top)
            };
            if let Some(start) = resolved_first {
                return self.resolve_member_chain(start, rest, search);
            }
        }

        // 2. Package-qualified reference matching this compilation unit's package.
        if let Some(target) = self.resolve_package_path(full_ref, search) {
            return Some(target);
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
            if let Some(target) = self.resolve_package_path(&expanded, search) {
                return Some(target);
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
            if let Some(target) = self.resolve_package_path(&expanded, search) {
                return Some(target);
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
/// ends in `*`: an identifier, then any number of `.` and an identifier or
/// `*`, up to the first token that breaks that shape. `None` when a `.` ends
/// it, as in `import foo.;`, or nothing starts it: javac enters no import
/// whose name it couldn't read, so that import declares nothing and reports
/// nothing past its syntax error (ADR-0530). A fault after a whole name,
/// such as a missing `;` or `import java.lang @A;`, leaves the name standing,
/// and javac still resolves it. The offsets are those of the `.` before each
/// identifier after the first, where javac's `JCFieldAccess` for the name up
/// to there sits.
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
        // The restricted keyword of `import module M;` is the one identifier
        // that stands outside a `NAME_REF`.
        if segments.is_empty()
            && matches!(
                kind,
                SyntaxKind::IMPORT_KW | SyntaxKind::STATIC_KW | SyntaxKind::IDENT
            )
        {
            continue;
        }
        if star {
            break;
        }
        let ident = match &element {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => name_node_text(n),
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
    (!after_dot && !segments.is_empty()).then_some((segments, star, selectors))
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
    // A type is imported from a package and a member from a type, so one
    // name alone is never enough (JLS 7.5).
    if path_segs.len() + usize::from(is_star) < 2 {
        return None;
    }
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
/// written, or `None` when its name can't be read.
pub(crate) fn module_import(node: &SyntaxNode) -> Option<(ImportItem, ImportSpan)> {
    let (name_segs, false, _) = import_name(node)? else {
        return None;
    };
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

/// The name the declaration `node` binds, `None` where none is written or a
/// keyword stands in its place. A contextual keyword such as `permits` is an
/// identifier token of its own, so only the `NAME` node tells the name.
pub(super) fn java_name(node: &SyntaxNode) -> Option<Name> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| name_node_text(&n))
}

/// Text of the IDENT inside a NAME (or NAME_REF) node.
pub(super) fn name_node_text(node: &SyntaxNode) -> Option<Name> {
    node.children_with_tokens().find_map(|c| match c {
        NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(Name::new(t.text())),
        _ => None,
    })
}

pub(super) fn java_name_or_error(node: &SyntaxNode) -> Name {
    java_name(node).unwrap_or_else(|| Name::new(""))
}
