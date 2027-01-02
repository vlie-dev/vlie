// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member access at a completion or call site.
use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_analysis::body_classes::is_class_body;
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{MemberDecl, MemberDeclKind};
use vlie_hir_queries::DefKind;
use vlie_item_tree::{Modifiers, Visibility};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::implementation::all_supertypes;
use crate::navigation::{file_package, is_type_declaration, source_type, type_decl, view_of};

pub struct Access<'db> {
    pub db: &'db dyn Db,
    pub file: SourceFile,
    pub view: ClassViewKey<'db>,
    pub classes: Vec<TypeId<'db>>,
    package: SmolStr,
    through_super: bool,
    /// The place the access is made from.
    at: TextSize,
}

impl<'db> Access<'db> {
    pub fn at(db: &'db dyn Db, file: SourceFile, root: &SyntaxNode, offset: TextSize) -> Self {
        let token = vlie_parse_queries::positioning::token_at_offset(root, offset).left_biased();
        // The blanks after a class that isn't closed belong to a node around it.
        let last = vlie_parse_queries::positioning::significant_token_before(root, offset);
        let unclosed = last
            .iter()
            .flat_map(SyntaxToken::parent_ancestors)
            .take_while(|n| n.text_range().end() < offset);
        let declarations: Vec<_> = unclosed
            .chain(token.iter().flat_map(SyntaxToken::parent_ancestors))
            .filter(|node| {
                (is_type_declaration(node.kind()) || is_class_body(node.kind()))
                    && holds(node, offset)
            })
            .filter_map(|node| {
                if is_type_declaration(node.kind()) {
                    return Some((is_class_declared_in_code(&node), node));
                }
                if is_class_body(node.kind()) {
                    let owner = node.parent()?;
                    if !is_type_declaration(owner.kind()) {
                        return Some((true, owner));
                    }
                }
                None
            })
            .collect();
        // The innermost body class supplies the syntax site of its own
        // declaration, including when trailing trivia puts the cursor's
        // token outside a recovered class.
        let body_classes = declarations
            .iter()
            .find(|(local, _)| *local)
            .map(|(_, site)| body_classes_in_scope(db, file, site))
            .unwrap_or_default();
        let classes = declarations
            .into_iter()
            .filter_map(|(local, node)| {
                if local {
                    body_classes.get(&node.text_range()).copied()
                } else {
                    source_type(db, file, &node)
                }
            })
            .collect();
        let through_super = token.is_some_and(is_member_of_super);
        Self {
            db,
            file,
            view: view_of(db, file),
            classes,
            package: file_package(db, file),
            through_super,
            at: offset,
        }
    }

    pub fn member(&self, receiver: TypeId<'db>, owner: TypeId<'db>, member: &MemberDecl) -> bool {
        if owner != receiver
            && (!vlie_name_resolution::is_inherited_by(self.db, receiver, owner, member)
                || member.visibility == Visibility::Private
                || member.visibility == Visibility::PackagePrivate
                    && receiver.fqn(self.db).package != owner.fqn(self.db).package)
        {
            return false;
        }
        let instance = !member.modifiers.contains(Modifiers::STATIC)
            && !matches!(member.kind, MemberDeclKind::EnumConstant);
        self.visible(owner, member.visibility, instance.then_some(receiver))
    }

    pub fn visible(
        &self,
        owner: TypeId<'db>,
        visibility: Visibility,
        receiver: Option<TypeId<'db>>,
    ) -> bool {
        let db = self.db;
        let here = self.file.file_id(db);
        let kotlin = self.file.language(db) != Language::Java;
        match visibility {
            Visibility::Public => true,
            Visibility::Private => self.reaches_private(owner),
            // Wherever the name of a class that a body declares is in scope,
            // so is its package and its module.
            _ if is_body_class(db, owner) => true,
            // Class-file stubs encode Kotlin internal visibility as package
            // visibility. A dependency is outside the declaring module.
            Visibility::PackagePrivate => {
                owner.fqn(db).package == self.package
                    && !(kotlin && type_decl(db, self.view, owner).is_kotlin_class(db))
            }
            Visibility::Internal => {
                let DeclOrigin::Source(source) = owner.origin(db) else {
                    return false;
                };
                vlie_salsa::can_read_internal(db, here, source)
            }
            Visibility::Protected => {
                if owner.fqn(db).package == self.package && (!kotlin || !self.is_kotlin(owner)) {
                    return true;
                }
                self.inherited(owner, receiver)
            }
        }
    }

    /// Whether a protected member of `owner` is accessible whatever package
    /// the access is in. A subclass may access an instance member only on
    /// itself or a subtype, including through super (JLS 6.6.2).
    pub fn inherited(&self, owner: TypeId<'db>, receiver: Option<TypeId<'db>>) -> bool {
        self.classes.iter().any(|&class| {
            self.subtype(class, owner)
                && (self.through_super || receiver.is_none_or(|r| self.subtype(r, class)))
        })
    }

    /// Whether the access reaches the private members of `owner`, a class or
    /// a file's facade. A private member is reachable in Java anywhere inside
    /// the top-level class that encloses its declaration (JLS 6.6.1), and in
    /// Kotlin inside the class that declares it, or the class a companion
    /// object belongs to; a local or anonymous class is such a class too
    /// (REQ-2527).
    pub fn reaches_private(&self, owner: TypeId<'db>) -> bool {
        let db = self.db;
        if let DeclOrigin::Source(file) = owner.origin(db)
            && type_decl(db, self.view, owner).is_kotlin_file_facade(db)
        {
            return self.file.language(db) != Language::Java
                && vlie_salsa::same_declaring_file(db, file, self.file.file_id(db));
        }
        let Some(declaration) = self.declaration(owner) else {
            return false;
        };
        let enclosing = |skipped: usize| {
            declaration
                .ancestors()
                .skip(skipped)
                .filter(|n| is_type_declaration(n.kind()))
        };
        let scope = if self.file.language(db) == Language::Java {
            enclosing(0).last()
        } else if is_companion(&declaration) {
            enclosing(1).next()
        } else {
            None
        };
        holds(&scope.unwrap_or(declaration), self.at)
    }

    /// The declaration of `owner` in this file: a type declaration, or the
    /// creation or object expression that declares an anonymous class.
    /// `None` for a type another file or a library declares, whose private
    /// members no access here reaches.
    fn declaration(&self, owner: TypeId<'db>) -> Option<SyntaxNode> {
        let db = self.db;
        let here = self.file.file_id(db);
        let range: TextRange = match owner.origin(db) {
            DeclOrigin::Source(file) if vlie_salsa::same_declaring_file(db, file, here) => {
                let location = crate::navigation::def_location(db, &DefKind::Type(owner))?;
                return vlie_salsa::same_declaring_file(db, location.file, here)
                    .then(|| {
                        crate::navigation::declaration_node(db, location.file, location.ast_id)
                    })
                    .flatten();
            }
            DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. }
                if vlie_salsa::same_declaring_file(db, file, here) =>
            {
                let (func, index) = vlie_hir_queries::declaring_body(db, owner)?;
                let body = vlie_hir_queries::function_body(db, func);
                let site = match owner.origin(db) {
                    DeclOrigin::Local { .. } => body
                        .body
                        .local_classes
                        .get(index as usize)
                        .map(|class| class.declaration_site.clone()),
                    _ => body
                        .body
                        .anonymous_classes
                        .get(index as usize)
                        .and_then(|class| class.declaration_site.clone()),
                }?;
                site.file_range(vlie_hir_queries::body_base_offset(db, func))
            }
            _ => return None,
        };
        vlie_parse_queries::queries::full_cst(db, self.file)
            .cst()
            .covering_element(range)
            .into_node()
            .filter(|node| node.text_range() == range)
    }

    fn is_kotlin(&self, owner: TypeId<'db>) -> bool {
        match owner.origin(self.db) {
            DeclOrigin::Source(f) => self
                .db
                .lookup_file(f)
                .is_some_and(|file| file.language(self.db) != Language::Java),
            _ => type_decl(self.db, self.view, owner).is_kotlin_class(self.db),
        }
    }

    fn subtype(&self, ty: TypeId<'db>, base: TypeId<'db>) -> bool {
        ty == base || all_supertypes(self.db, self.view, ty).contains(&base)
    }
}

/// Whether a type declaration is local, or nested within a body class.
pub(crate) fn is_class_declared_in_code(declaration: &SyntaxNode) -> bool {
    let mut class = declaration.clone();
    while let Some(outer) = class.parent() {
        if !is_type_declaration(class.kind()) {
            return true;
        }
        if !is_class_body(outer.kind()) {
            return outer.parent().is_some();
        }
        let Some(enclosing) = outer.parent() else {
            return false;
        };
        class = enclosing;
    }
    false
}

/// The actual local and anonymous class IDs named by syntax ranges in the
/// enclosing bodies of a cursor. Only those bodies are lowered: normal
/// named class access does not require the unrelated body index or HIR.
fn body_classes_in_scope<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    site: &SyntaxNode,
) -> FxHashMap<TextRange, TypeId<'db>> {
    let mut classes = FxHashMap::default();
    for func in crate::cursor_scope::bodies_around(db, file, site) {
        let body = vlie_hir_queries::function_body(db, func);
        let base = vlie_hir_queries::body_base_offset(db, func);
        for (index, class) in (0u32..).zip(&body.body.local_classes) {
            if let Some(id) = vlie_hir_queries::local_class_type_id(db, &body.body, func, index) {
                classes.insert(class.declaration_site.file_range(base), id);
            }
        }
        for (index, class) in (0u32..).zip(&body.body.anonymous_classes) {
            if let Some(ptr) = &class.declaration_site {
                let id = vlie_hir_queries::anonymous_class_type_id(db, func, index);
                classes.insert(ptr.file_range(base), id);
            }
        }
    }
    classes
}

/// Whether a body declares `class`, a local or an anonymous one, whose
/// members `vlie_hir_queries::local_or_anon_members` reads, since `type_decl` has
/// none for it.
pub fn is_body_class(db: &dyn Db, class: TypeId<'_>) -> bool {
    matches!(
        class.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    )
}

/// Whether the position `at` is inside the class `declaration`. The end of
/// the class is outside it when its body is closed there, and inside it when
/// the header or the body can go on. A body without its closing brace goes on
/// over the blanks after it.
fn holds(declaration: &SyntaxNode, at: TextSize) -> bool {
    let range = declaration.text_range();
    if at < range.end() {
        return range.contains(at);
    }
    // An empty node can end the class, so the token isn't its `last_token`.
    let last = declaration
        .ancestors()
        .last()
        .and_then(|root| vlie_parse_queries::positioning::significant_token_before(&root, at));
    let Some(last) = last.filter(|last| range.contains_range(last.text_range())) else {
        return false;
    };
    if at > range.end() {
        return crate::cursor_scope::unclosed_around(&last)
            .any(|node| range.contains_range(node.text_range()));
    }
    if last.text() != "}" {
        return true;
    }
    let body = last.parent().filter(|body| is_class_body(body.kind()));
    // The brace can close a class inside this one, whose own is missing.
    !body.is_some_and(|body| {
        body.ancestors()
            .find(|n| n == declaration || is_type_declaration(n.kind()))
            .is_some_and(|class| class == *declaration)
    })
}

/// Whether `declaration` is a Kotlin companion object.
fn is_companion(declaration: &SyntaxNode) -> bool {
    declaration.kind() == SyntaxKind::KT_OBJECT_DECL
        && declaration
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .flat_map(|list| list.descendants_with_tokens())
            .any(|t| t.as_token().is_some_and(|t| t.text() == "companion"))
}

/// Whether the member name at `token`, or the one missing after its dot, is
/// selected from `super`, in Kotlin with a supertype or a label too, as in
/// `super<Base>@Outer.name`.
fn is_member_of_super(token: SyntaxToken) -> bool {
    let separates = |t: &SyntaxToken| matches!(t.text(), "." | "::");
    let mut before = std::iter::successors(Some(token), SyntaxToken::prev_token)
        .filter(|t| !t.kind().is_trivia())
        .peekable();
    if !before.peek().is_some_and(separates) {
        before.next();
    }
    if !before.next().is_some_and(|t| separates(&t)) {
        return false;
    }
    // `super` starts the expression, so what stands between it and the
    // separator is its supertype and its label.
    let Some(last) = before.next() else {
        return false;
    };
    if last.text() == "super" {
        return true;
    }
    last.parent_ancestors()
        .find(|node| node.kind() == SyntaxKind::KT_SUPER_EXPR)
        .and_then(|node| node.last_token())
        .is_some_and(|end| end == last)
}
