// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a simple type name means at a place in a file, and how to name a
//! class there.

use std::sync::Arc;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_analysis::body_classes::is_class_body;
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_item_tree::{MemberItem, Name, TypeRef, Visibility};
use vlie_name_resolution::FileImportMap;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::TypeKind;

use super::Unrepresentable;
use crate::imports::ImportBlock;
use vlie_ide_symbol_queries::navigation;

/// What a simple name in a type position refers to at the place.
enum Binding<'db> {
    /// Nothing, so an import can take the name.
    Free,
    /// A class of a file, package or enclosing class.
    Class(TypeId<'db>),
    /// A local class, declared by this node.
    Local(SyntaxNode),
    /// A type parameter this declaration declares.
    TypeParam(SyntaxNode),
    /// Something that no class of the name is.
    Other,
}

/// The names in scope where types are written, and the imports the names
/// written so far ask for.
pub struct NameScope<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    at: TextSize,
    /// The innermost node around `at`.
    node: SyntaxNode,
    map: Arc<FileImportMap<'db>>,
    block: ImportBlock,
    /// The qualified names to import.
    pub(super) imports: Vec<SmolStr>,
    /// The first package segment of each qualified name written, which no
    /// import may take over.
    heads: Vec<SmolStr>,
}

impl<'db> NameScope<'db> {
    pub fn new(db: &'db dyn Db, file: SourceFile, at: TextSize) -> Self {
        let parse = vlie_parse_queries::queries::full_cst(db, file);
        let root = SyntaxNode::new_root(parse.green().clone());
        let at = at.min(root.text_range().end());
        let node = vlie_parse_queries::positioning::token_at_offset(&root, at)
            .right_biased()
            .and_then(|token| token.parent())
            .unwrap_or(root);
        Self {
            db,
            file,
            at,
            node,
            map: vlie_name_resolution::file_import_map(db, file),
            block: ImportBlock::of(db, file),
            imports: Vec::new(),
            heads: Vec::new(),
        }
    }

    /// How much has been asked for, to give up what a refused type added.
    pub(super) fn mark(&self) -> (usize, usize) {
        (self.imports.len(), self.heads.len())
    }

    pub(super) fn rewind(&mut self, (imports, heads): (usize, usize)) {
        self.imports.truncate(imports);
        self.heads.truncate(heads);
    }

    /// How the class `fqn` is written here without a new import: by its
    /// simple name, else by its qualified name, else not at all.
    pub fn spelling(&self, fqn: &FqName) -> Option<SmolStr> {
        let name = fqn.class_path.last()?;
        let implicit = fqn.class_path.len() == 1
            && match self.file.language(self.db) {
                Language::Java => fqn.package.as_str() == "java.lang",
                Language::Kotlin | Language::KotlinScript => fqn.package.as_str() == "kotlin",
                _ => false,
            };
        match self.binding(name) {
            Binding::Class(class) if class.fqn_ref(self.db) == fqn => Some(name.clone()),
            Binding::Free if implicit => Some(name.clone()),
            _ => self.package_is_reachable(fqn).then(|| dotted(fqn)),
        }
    }

    /// Whether a qualified name of `fqn` means it: a type of the name of its
    /// first package segment, imported or not yet, obscures the package
    /// (JLS 6.4.2).
    fn package_is_reachable(&self, fqn: &FqName) -> bool {
        let Some(first) = package_head(fqn) else {
            return false;
        };
        matches!(self.binding(first), Binding::Free)
            && !self
                .imports
                .iter()
                .any(|i| i.rsplit('.').next() == Some(first))
    }

    /// The segments that name `class` here: those from `head`, the outermost
    /// class of the chain that source has to write, when its simple name
    /// means it or can be imported, else its qualified name.
    pub(super) fn class_segments(
        &mut self,
        class: TypeId<'db>,
        head: usize,
    ) -> Result<Vec<SmolStr>, Unrepresentable> {
        let db = self.db;
        let origin = class.origin(db);
        if matches!(origin, DeclOrigin::Anonymous { .. }) {
            return Err(Unrepresentable::Anonymous);
        }
        if is_unresolved(db, class) {
            return Err(Unrepresentable::NotDenotable);
        }
        let fqn = class.fqn(db);
        let Some(name) = fqn.class_path.get(head) else {
            return Err(Unrepresentable::NotDenotable);
        };
        let from_head = || fqn.class_path.iter().skip(head).cloned().collect();
        if matches!(origin, DeclOrigin::Local { .. }) {
            return match self.binding(name) {
                Binding::Local(node) if self.declares_body_class(class, &node) => Ok(from_head()),
                _ => Err(Unrepresentable::OutOfScope),
            };
        }
        let importable = self.check_access(class)?;
        let prefix = fqn.class_path.iter().take(head + 1).cloned();
        let target = FqName::new(fqn.package.clone(), prefix.collect());
        let dotted = dotted(&target);
        match self.binding(name) {
            Binding::Class(found) if *found.fqn_ref(db) == target => return Ok(from_head()),
            Binding::Free if importable && self.can_import(name, &dotted) => {
                if !self.imports.contains(&dotted) {
                    self.imports.push(dotted);
                }
                return Ok(from_head());
            }
            _ => {}
        }
        if self.imports.contains(&dotted) {
            return Ok(from_head());
        }
        if !self.package_is_reachable(&fqn) {
            return Err(Unrepresentable::Shadowed);
        }
        self.heads.extend(package_head(&fqn).map(SmolStr::new));
        Ok(fqn
            .package
            .split('.')
            .map(SmolStr::new)
            .chain(fqn.class_path.iter().cloned())
            .collect())
    }

    /// The name of the type parameter `index` of `owner`, when the place
    /// sees it.
    pub(super) fn type_parameter(
        &self,
        owner: TypeId<'db>,
        index: u16,
    ) -> Result<SmolStr, Unrepresentable> {
        let db = self.db;
        let params = vlie_hir_queries::class_type_params(db, ClassViewKey::POOL, owner);
        let name = params
            .get(usize::from(index))
            .map(|p| SmolStr::new(p.name.as_str()))
            .ok_or(Unrepresentable::NotDenotable)?;
        match self.binding(&name) {
            Binding::TypeParam(node) if self.declares_owner(owner, &node) => Ok(name),
            _ => Err(Unrepresentable::OutOfScope),
        }
    }

    /// Whether the declaration `node` is the owner `owner` of type parameters.
    fn declares_owner(&self, owner: TypeId<'db>, node: &SyntaxNode) -> bool {
        let db = self.db;
        let is_type = navigation::is_type_declaration(node.kind());
        match owner.origin(db) {
            DeclOrigin::Source(file) => {
                is_type
                    && file == self.file.file_id(db)
                    && navigation::source_type(db, self.file, node)
                        .is_some_and(|found| found.fqn_ref(db) == owner.fqn_ref(db))
            }
            DeclOrigin::Local { .. } => is_type && self.declares_body_class(owner, node),
            DeclOrigin::MethodTypeParams {
                file,
                top_level,
                nesting,
                member_index,
            } => {
                let loc = vlie_declaration_types::ItemLoc { top_level, nesting };
                !is_type
                    && file == self.file.file_id(db)
                    && method_node(db, self.file, &loc, member_index)
                        .is_some_and(|found| found.text_range() == node.text_range())
            }
            DeclOrigin::InnerMethodTypeParams { .. } => {
                !is_type && self.declares_inner_method(owner, node)
            }
            DeclOrigin::Bytecode
            | DeclOrigin::Anonymous { .. }
            | DeclOrigin::BytecodeMethodTypeParams { .. }
            | DeclOrigin::Schema { .. }
            | DeclOrigin::Error => false,
        }
    }

    /// Whether `node` is the method or constructor of a local or anonymous
    /// class that owns the type parameters `owner`.
    fn declares_inner_method(&self, owner: TypeId<'db>, node: &SyntaxNode) -> bool {
        let db = self.db;
        let Some((class, member_index)) = vlie_hir_queries::inner_method_owner_class(db, owner)
        else {
            return false;
        };
        let Some(members) = vlie_hir_queries::local_or_anon_members(db, class) else {
            return false;
        };
        // The member by its name and kind, and its place among the members
        // that share both.
        let key = |member: &MemberItem| match member {
            MemberItem::Method(method) => Some((false, SmolStr::new(method.name.as_str()))),
            MemberItem::Constructor(_) => Some((true, SmolStr::default())),
            _ => None,
        };
        let index = member_index as usize;
        let Some(wanted) = members.get(index).and_then(key) else {
            return false;
        };
        let ordinal = members
            .iter()
            .take(index)
            .filter(|member| key(member).as_ref() == Some(&wanted))
            .count();
        let Some(body) = node.parent().filter(|p| is_class_body(p.kind())) else {
            return false;
        };
        if !body
            .parent()
            .is_some_and(|declaration| self.declares_body_class(class, &declaration))
        {
            return false;
        }
        body.children()
            .filter(|child| {
                let constructor = child.kind() == SyntaxKind::CONSTRUCTOR_DECL;
                let method = matches!(
                    child.kind(),
                    SyntaxKind::METHOD_DECL | SyntaxKind::KT_FUN_DECL
                );
                if wanted.0 {
                    constructor
                } else {
                    method
                        && navigation::header_name(child).is_some_and(|name| {
                            vlie_parse_queries::identifier_name(name.text()) == wanted.1
                        })
                }
            })
            .nth(ordinal)
            .is_some_and(|found| found.text_range() == node.text_range())
    }

    /// Whether `node` declares the local or anonymous class `class`: the
    /// declaration itself, not one of the same name elsewhere in the body.
    fn declares_body_class(&self, class: TypeId<'db>, node: &SyntaxNode) -> bool {
        let db = self.db;
        let Some((func, index)) = vlie_hir_queries::declaring_body(db, class) else {
            return false;
        };
        if func.file(db) != self.file.file_id(db) {
            return false;
        }
        let body = vlie_hir_queries::function_body(db, func);
        let index = index as usize;
        let site = match class.origin(db) {
            DeclOrigin::Local { .. } => body
                .body
                .local_classes
                .get(index)
                .map(|info| info.declaration_site.clone()),
            _ => body
                .body
                .anonymous_classes
                .get(index)
                .and_then(|info| info.declaration_site.clone()),
        };
        let parse = vlie_parse_queries::queries::full_cst(db, self.file);
        let root = SyntaxNode::new_root(parse.green().clone());
        site.and_then(|site| site.node_in_file(&root, vlie_hir_queries::body_base_offset(db, func)))
            .is_some_and(|found| found.text_range() == node.text_range())
    }

    /// Whether the file can write the name of `class` and of each class
    /// around it from the place (JLS 6.6.1), and whether an import, which
    /// stands outside every class, can name it too.
    fn check_access(&self, class: TypeId<'db>) -> Result<bool, Unrepresentable> {
        let db = self.db;
        let from = self.file.file_id(db);
        let origin = class.origin(db);
        let fqn = class.fqn(db);
        let package = navigation::file_package(db, self.file);
        if matches!(origin, DeclOrigin::Source(_))
            && fqn.class_path.first().is_some_and(|top| {
                vlie_declaration_index::resolve_type_id_from(db, from, &fqn.package, top).is_none()
            })
        {
            return Err(Unrepresentable::Inaccessible);
        }
        let kotlin = self.file.language(db).is_kotlin();
        let mut importable = true;
        for depth in 1..=fqn.class_path.len() {
            let path = fqn.class_path.iter().take(depth).cloned().collect();
            let part = TypeId::new(db, origin.clone(), FqName::new(fqn.package.clone(), path));
            let visibility = vlie_declaration_index::type_decl_from(db, from, part).visibility(db);
            let visible = match visibility {
                // A private member is its containing class's in Kotlin, and
                // its top-level class's in Java.
                Visibility::Private if depth > 1 => {
                    importable = false;
                    let container = if kotlin { depth - 1 } else { 1 };
                    matches!(origin, DeclOrigin::Source(file)
                        if vlie_salsa::same_declaring_file(db, file, from))
                        && self.is_inside(&fqn, container)
                }
                // A protected member is its package's in Java and its
                // subclasses' in both.
                Visibility::Protected if depth > 1 => {
                    let same_package = !kotlin && fqn.package == package;
                    importable &= same_package;
                    same_package || self.is_in_subclass(&fqn, depth - 1)
                }
                _ => vlie_name_resolution::visible_by_origin(db, part, visibility, from, &package),
            };
            if !visible {
                return Err(Unrepresentable::Inaccessible);
            }
        }
        Ok(importable)
    }

    /// Whether the place is inside the class the first `depth` segments of
    /// `fqn` name.
    fn is_inside(&self, fqn: &FqName, depth: usize) -> bool {
        self.node.ancestors().any(|node| {
            navigation::is_type_declaration(node.kind())
                && !is_local(&node)
                && navigation::source_type(self.db, self.file, &node)
                    .is_some_and(|found| is_prefix(found.fqn_ref(self.db), fqn, depth))
        })
    }

    /// Whether the place is inside the class the first `depth` segments of
    /// `fqn` name, or inside a subclass of it.
    fn is_in_subclass(&self, fqn: &FqName, depth: usize) -> bool {
        let db = self.db;
        let view = ClassViewKey::of_file(db, self.file.file_id(db));
        self.node.ancestors().any(|node| {
            let named = navigation::is_type_declaration(node.kind()) && !is_local(&node);
            let classes = if named {
                navigation::source_type(db, self.file, &node)
                    .into_iter()
                    .collect()
            } else if node.children().any(|c| is_class_body(c.kind())) {
                self.written_supertypes(&node)
            } else {
                return false;
            };
            classes.into_iter().any(|class| {
                std::iter::once(class)
                    .chain(vlie_ide_symbol_queries::implementation::all_supertypes(
                        db, view, class,
                    ))
                    .any(|class| is_prefix(class.fqn_ref(db), fqn, depth))
            })
        })
    }

    /// Whether a new import of `fqn` leaves every other use of `name` in the
    /// file as it is.
    fn can_import(&self, name: &str, fqn: &str) -> bool {
        fqn.contains('.')
            && self.block.conflicting(name, fqn).is_none()
            && !crate::imports::declares_type(self.db, self.file, name)
            && !self.heads.iter().any(|head| head == name)
            && !self
                .imports
                .iter()
                .any(|i| i.rsplit('.').next() == Some(name) && i != fqn)
            && matches!(self.file_binding(name), Binding::Free)
    }

    /// What `name` means where no enclosing declaration binds it.
    fn file_binding(&self, name: &str) -> Binding<'db> {
        let db = self.db;
        let written = TypeRef::named([], Name::new(name));
        let found = vlie_name_resolution::resolve_type_ref_to_id(db, &self.map, &written);
        let alias = self.file.language(db).is_kotlin()
            && vlie_declarations_kotlin::expand_type_alias(db, self.file.file_id(db), &written)
                .is_some();
        match found {
            // The standard library's aliases stand for Java classes; one a
            // source declares may fix or drop type arguments.
            Some(class) if !alias || class.fqn_ref(db).package.starts_with("java.") => {
                Binding::Class(class)
            }
            Some(_) => Binding::Other,
            None if alias => Binding::Other,
            None => Binding::Free,
        }
    }

    /// What `name` means at the place, the innermost declaration first
    /// (JLS 6.4.1).
    fn binding(&self, name: &str) -> Binding<'db> {
        let db = self.db;
        // Whether the walk left a static context, which an outer class's
        // type parameters don't reach into.
        let mut left_static = false;
        for node in self.node.ancestors() {
            let is_type = navigation::is_type_declaration(node.kind());
            if declared_type_params(&node).any(|param| param == name) {
                return if left_static && is_type {
                    Binding::Other
                } else {
                    Binding::TypeParam(node)
                };
            }
            if node.parent().is_some() && !is_class_body(node.kind()) {
                let local = node
                    .children()
                    .find(|child| child.text_range().start() <= self.at && declares(child, name));
                if let Some(local) = local {
                    return Binding::Local(local);
                }
            }
            if let Some(body) = node.children().find(|c| is_class_body(c.kind())) {
                if is_type && !is_local(&node) {
                    let Some(class) = navigation::source_type(db, self.file, &node) else {
                        continue;
                    };
                    if let Some(found) = self.member_type(class, &body, name) {
                        return found;
                    }
                } else if body.children().any(|child| declares(&child, name))
                    || self.supertypes_declare(&node, name)
                {
                    return Binding::Other;
                }
            }
            left_static |= is_static_context(&node);
        }
        self.file_binding(name)
    }

    /// What the member types of the named class `class`, whose body is
    /// `body`, make `name` mean: its own first, then a Kotlin typealias or
    /// companion's member, then the inherited ones, which are ambiguous when
    /// two supertypes each give one (JLS 8.5).
    fn member_type(
        &self,
        class: TypeId<'db>,
        body: &SyntaxNode,
        name: &str,
    ) -> Option<Binding<'db>> {
        let db = self.db;
        let view = ClassViewKey::of_file(db, self.file.file_id(db));
        if let Some(own) = vlie_declaration_index::declared_nested_type_id_in(db, view, class, name)
        {
            return Some(Binding::Class(own));
        }
        if self.names_member_alias(class, name) {
            return Some(Binding::Other);
        }
        let companion = body
            .children()
            .filter(|child| {
                child.kind() == SyntaxKind::KT_OBJECT_DECL && has_modifier(child, "companion")
            })
            .filter_map(|child| navigation::source_type(db, self.file, &child))
            .find_map(|object| {
                vlie_declaration_index::declared_nested_type_id_in(db, view, object, name)
            });
        if let Some(found) = companion {
            return Some(Binding::Class(found));
        }
        let inherited = vlie_name_resolution::inherited_nested_types_in(db, view, class, name);
        match &inherited[..] {
            [] => None,
            [(found, _)] => Some(Binding::Class(*found)),
            _ => Some(Binding::Other),
        }
    }

    /// Whether a typealias `name` that `class` declares or inherits is in
    /// scope in its body.
    fn names_member_alias(&self, class: TypeId<'db>, name: &str) -> bool {
        let written = TypeRef::named([], Name::new(name));
        vlie_declarations_kotlin::enclosing_type_alias_named(
            self.db,
            self.file.file_id(self.db),
            &[class],
            &written,
        )
        .is_some()
    }

    /// The classes that the local or anonymous class `node` writes as its
    /// supertypes.
    fn written_supertypes(&self, node: &SyntaxNode) -> Vec<TypeId<'db>> {
        node.children()
            .filter(|child| !is_class_body(child.kind()))
            .flat_map(|child| child.descendants())
            .filter(|n| matches!(n.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE))
            .filter_map(|n| {
                let segments = navigation::name_segments(&n);
                navigation::resolve_segments(self.db, self.file, &segments, &[])
            })
            .collect()
    }

    /// Whether a supertype that the local or anonymous class `node` writes
    /// has a member type or typealias `name`.
    fn supertypes_declare(&self, node: &SyntaxNode, name: &str) -> bool {
        let db = self.db;
        let view = ClassViewKey::of_file(db, self.file.file_id(db));
        self.written_supertypes(node).into_iter().any(|class| {
            vlie_declaration_index::declared_nested_type_id_in(db, view, class, name).is_some()
                || self.names_member_alias(class, name)
                || !vlie_name_resolution::inherited_nested_types_in(db, view, class, name)
                    .is_empty()
        })
    }
}

/// The first segment of `fqn`'s package, `None` for the unnamed one.
fn package_head(fqn: &FqName) -> Option<&str> {
    fqn.package.split('.').next().filter(|p| !p.is_empty())
}

/// Whether `class` is the class the first `depth` segments of `fqn` name.
fn is_prefix(class: &FqName, fqn: &FqName, depth: usize) -> bool {
    class.package == fqn.package && fqn.class_path.get(..depth) == Some(&class.class_path[..])
}

/// The declaration of the method or constructor `member_index` of the class
/// `loc` names, or of the top-level function at `loc`.
fn method_node(
    db: &dyn Db,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> Option<SyntaxNode> {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let ast_id = vlie_declaration_index::function_item(tree, loc, member_index)
        .map(|function| function.ast_id)
        .or_else(
            || match vlie_declaration_index::class_member(tree, loc, member_index)? {
                MemberItem::Constructor(constructor) => Some(constructor.ast_id),
                _ => None,
            },
        )?;
    navigation::declaration_node(db, file.file_id(db), ast_id)
}

/// `package.Outer.Inner`.
fn dotted(fqn: &FqName) -> SmolStr {
    let classes = fqn.class_path.join(".");
    if fqn.package.is_empty() {
        classes.into()
    } else {
        smol_str::format_smolstr!("{}.{classes}", fqn.package)
    }
}

/// Whether no declaration stands behind `class`, which a Kotlin builtin
/// without a library still has.
pub(super) fn is_unresolved(db: &dyn Db, class: TypeId<'_>) -> bool {
    let package = &class.fqn_ref(db).package;
    matches!(class.origin_ref(db), DeclOrigin::Error)
        && !matches!(package.as_str(), "kotlin" | "kotlin.collections")
}

/// Whether `ty`'s base class is one of the kinds no source names.
pub(super) fn is_anonymous(db: &dyn Db, ty: &TypeKind<'_>) -> bool {
    matches!(ty, TypeKind::Applied { base, .. }
        if matches!(base.origin_ref(db), DeclOrigin::Anonymous { .. }))
}

/// Whether `node` is a type declaration named `name`.
fn declares(node: &SyntaxNode, name: &str) -> bool {
    navigation::is_type_declaration(node.kind())
        && navigation::header_name(node)
            .is_some_and(|token| vlie_parse_queries::identifier_name(token.text()) == name)
}

/// Whether the declaration `node` sits in a body of code.
fn is_local(node: &SyntaxNode) -> bool {
    node.ancestors()
        .skip(1)
        .any(|n| matches!(n.kind(), SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK))
}

/// The names of the type parameters `node` declares.
fn declared_type_params(node: &SyntaxNode) -> impl Iterator<Item = String> + use<> {
    node.children()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_PARAM_LIST
            )
        })
        .flat_map(|list| list.children())
        .filter_map(|param| {
            let name = param
                .children()
                .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::KT_NAME));
            name.and_then(|name| name.first_token())
                .or_else(|| navigation::header_name(&param))
                .map(|token| vlie_parse_queries::identifier_name(token.text()).to_owned())
        })
}

/// Whether `node` carries the modifier token `word` directly or in a modifier
/// list.
fn has_modifier(node: &SyntaxNode, word: &str) -> bool {
    node.children_with_tokens()
        .any(|e| e.as_token().is_some_and(|t| t.text() == word))
        || node
            .children()
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::MODIFIER_LIST | SyntaxKind::KT_MODIFIER_LIST
                )
            })
            .flat_map(|list| list.children_with_tokens())
            .any(|e| e.as_token().is_some_and(|t| t.text() == word))
}

/// Whether an outer class's type parameters are out of reach inside `node`:
/// a static member, or a class that isn't an inner class (JLS 8.1.3).
fn is_static_context(node: &SyntaxNode) -> bool {
    let member = node.parent().is_some_and(|p| is_class_body(p.kind()));
    match node.kind() {
        SyntaxKind::INTERFACE_DECL
        | SyntaxKind::ENUM_DECL
        | SyntaxKind::RECORD_DECL
        | SyntaxKind::ANNOTATION_DECL => true,
        SyntaxKind::CLASS_DECL
        | SyntaxKind::METHOD_DECL
        | SyntaxKind::FIELD_DECL
        | SyntaxKind::INITIALIZER_BLOCK => has_modifier(node, "static"),
        SyntaxKind::KT_CLASS_DECL => member && !has_modifier(node, "inner"),
        SyntaxKind::KT_OBJECT_DECL => true,
        _ => false,
    }
}
