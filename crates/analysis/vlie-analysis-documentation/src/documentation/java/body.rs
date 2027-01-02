// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes a body declares: a local class, an anonymous one and the
//! member classes of both. The declaration index doesn't hold them, so their
//! members come from their bodies.

use vlie_analysis_semantic_context::semantic::{anonymous_class_at, anonymous_class_position};
use vlie_analysis_symbols::navigation::{
    NavTarget, declaration_range, header_name, is_type_declaration,
};
use vlie_hir_queries::{local_class_item, local_or_anon_members};
use vlie_item_tree::{FileAstId, MemberItem, Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::members::{ClassMember, Declared, MemberKind};
use super::types::{Parameter, Written};
use super::{JavaDocScope, context_of};

/// The expression or enum constant whose anonymous class `node` is the body
/// of, if it is one.
fn anonymous_owner(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.parent().filter(|owner| {
        node.kind() == SyntaxKind::CLASS_BODY
            && matches!(
                owner.kind(),
                SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
            )
    })
}

/// Whether `node` is the body of an anonymous class.
pub(super) fn is_anonymous(node: &SyntaxNode) -> bool {
    anonymous_owner(node).is_some()
}

/// Whether the declaration `node` stands in a body: a local class or a member
/// of an anonymous one, or a declaration inside either.
pub(super) fn declared_in_body(node: &SyntaxNode) -> bool {
    node.ancestors()
        .skip(1)
        .any(|around| around.kind() == SyntaxKind::BLOCK || is_anonymous(&around))
}

/// The kind of `member`'s declaration and its id, for a field the kind of
/// its declarator.
fn declaration_of(member: &MemberItem) -> Option<(SyntaxKind, FileAstId)> {
    match member {
        MemberItem::Method(f) => Some((SyntaxKind::METHOD_DECL, f.ast_id)),
        MemberItem::Constructor(c) => Some((SyntaxKind::CONSTRUCTOR_DECL, c.ast_id)),
        MemberItem::Field(f) => Some((SyntaxKind::DECLARATOR, f.ast_id)),
        MemberItem::EnumConstant(c) => Some((SyntaxKind::ENUM_CONSTANT, c.ast_id)),
        _ => None,
    }
}

/// The declaration of `class`, which a body of the file of `root` declares:
/// an anonymous class's `new` expression or enum constant.
fn class_node(db: &dyn Db, root: &SyntaxNode, class: TypeId<'_>) -> Option<SyntaxNode> {
    let target = vlie_analysis_symbols::body_classes::body_class_target(db, class)?;
    vlie_parse_queries::positioning::token_at_offset(root, target.focus_range.start())
        .right_biased()?
        .parent_ancestors()
        .find(|node| {
            is_type_declaration(node.kind())
                || matches!(
                    node.kind(),
                    SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
                )
        })
}

/// The declaration of member `index` of `class`: of one the compiler adds,
/// the record component it comes from, or `None` where it comes from none.
fn member_node(
    db: &dyn Db,
    root: &SyntaxNode,
    class: TypeId<'_>,
    index: u32,
) -> Option<SyntaxNode> {
    let members = local_or_anon_members(db, class)?;
    let index = index as usize;
    let (kind, id) = declaration_of(members.get(index)?)?;
    let declaration = class_node(db, root, class)?;
    if local_class_item(db, class).is_some_and(|item| item.ast_id == id) {
        let (MemberItem::Field(vlie_item_tree::FieldItem { name, .. })
        | MemberItem::Method(vlie_item_tree::FunctionItem { name, .. })) = &members[index]
        else {
            return None;
        };
        return declaration
            .children()
            .flat_map(|list| list.children())
            .filter(|n| n.kind() == SyntaxKind::RECORD_COMPONENT)
            .find(|n| header_name(n).is_some_and(|token| token.text() == name.as_str()));
    }
    let before = members[..index]
        .iter()
        .filter(|member| declaration_of(member).is_some_and(|(other, _)| other == kind))
        .count();
    declaration
        .children()
        .filter(|n| matches!(n.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
        .flat_map(|body| body.children())
        .flat_map(|member| match member.kind() {
            SyntaxKind::FIELD_DECL => member.children().collect(),
            _ => vec![member],
        })
        .filter(|n| n.kind() == kind)
        .nth(before)
}

/// Where member `index` of `class`, which a body of `file` declares, stands:
/// the class itself for one the compiler adds.
pub(in crate::documentation) fn declaration_target(
    db: &dyn Db,
    file: SourceFile,
    class: TypeId<'_>,
    index: u32,
) -> Option<NavTarget> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let node = member_node(db, &root, class, index).or_else(|| class_node(db, &root, class))?;
    Some(NavTarget {
        file: file.file_id(db),
        full_range: declaration_range(&node),
        focus_range: header_name(&node)?.text_range(),
    })
}

impl<'db> JavaDocScope<'_, 'db> {
    /// The innermost class around `node`.
    pub(super) fn class_around(&self, node: &SyntaxNode) -> Option<TypeId<'db>> {
        let class = node
            .ancestors()
            .skip(1)
            .find(|n| is_type_declaration(n.kind()) || is_anonymous(n))?;
        self.class_declared_by(&class)
    }

    /// The class that `node` declares: a type declaration or the body of an
    /// anonymous class.
    pub(super) fn class_declared_by(&self, node: &SyntaxNode) -> Option<TypeId<'db>> {
        if is_anonymous(node) || declared_in_body(node) {
            self.class_of(node)
        } else {
            self.cx.class_at(&self.cx.import_map(), &context_of(node))
        }
    }

    /// The class in a body whose declaration or anonymous class body `node`
    /// is.
    fn class_of(&self, node: &SyntaxNode) -> Option<TypeId<'db>> {
        match anonymous_owner(node) {
            Some(creation) => {
                let at = anonymous_class_position(&creation)?;
                Some(anonymous_class_at(self.cx, at)?.class)
            }
            None => self.body_class(node),
        }
    }

    /// The class that `declaration` declares in a body.
    fn body_class(&self, declaration: &SyntaxNode) -> Option<TypeId<'db>> {
        let site = (declaration.text_range(), declaration.kind());
        self.cx.body_sites().classes.get(&site).copied()
    }

    /// The class the simple name `name` names at `at` by a scope that a body
    /// adds: a class declared there, or a member type of a class that one
    /// declares, its supertypes' included (JLS 6.3, 8.5).
    pub(super) fn body_type_named(&self, at: &SyntaxNode, name: &Name) -> Option<TypeId<'db>> {
        let declared = self
            .cx
            .lexical_type_declaration(at, &TypeRef::named([], name.clone()));
        for around in at.ancestors().skip(1) {
            let declares = is_type_declaration(around.kind());
            if declares && !declared_in_body(&around)
                || declared
                    .as_ref()
                    .is_some_and(|d| around.text_range().contains_range(d.text_range()))
            {
                break;
            }
            if (declares || is_anonymous(&around))
                && let Some(class) = self.class_of(&around)
                && let Some(member) = self.member_type(class, name.as_str())
            {
                return Some(member);
            }
        }
        declared.and_then(|declaration| self.body_class(&declaration))
    }

    /// The member type `name` of `class`, its own or an inherited one.
    pub(super) fn member_type(&self, class: TypeId<'db>, name: &str) -> Option<TypeId<'db>> {
        vlie_name_resolution::resolve_nested_type_in(self.cx.db(), self.cx.view(), class, name)
            .type_id()
    }

    /// The fields, methods and constructors that `class` declares under
    /// `name`, those the compiler adds after the written ones.
    pub(super) fn body_members_named(&self, class: TypeId<'db>, name: &str) -> Vec<ClassMember> {
        let members = local_or_anon_members(self.cx.db(), class).unwrap_or_default();
        (0u32..)
            .zip(&members)
            .filter_map(|(index, member)| {
                let (declared, kind, parameters) = match member {
                    MemberItem::Field(f) => (f.name.as_str(), MemberKind::Field, 0),
                    MemberItem::EnumConstant(c) => (c.name.as_str(), MemberKind::Field, 0),
                    MemberItem::Method(f) => (f.name.as_str(), MemberKind::Method, f.params.len()),
                    MemberItem::Constructor(c) => (
                        vlie_item_tree::CONSTRUCTOR_NAME,
                        MemberKind::Constructor,
                        c.params.len(),
                    ),
                    _ => return None,
                };
                (declared == name).then_some(ClassMember {
                    index,
                    kind,
                    parameters,
                })
            })
            .collect()
    }

    /// Whether member `index` of `class` takes the written parameter types.
    /// Its own are read where it stands, so that its type variables and the
    /// classes its body declares are in scope.
    pub(super) fn body_member_accepts(
        &self,
        class: TypeId<'db>,
        index: u32,
        written: &[Parameter<'db>],
        strict: bool,
    ) -> bool {
        let db = self.cx.db();
        let members = local_or_anon_members(db, class).unwrap_or_default();
        let params = match members.get(index as usize) {
            Some(MemberItem::Method(f)) => &f.params,
            Some(MemberItem::Constructor(c)) => &c.params,
            _ => return false,
        };
        let root = self.cx.cst_root();
        let Some(node) =
            member_node(db, &root, class, index).or_else(|| class_node(db, &root, class))
        else {
            return false;
        };
        let at = context_of(&node);
        let declared: Vec<Written<'db>> = params
            .iter()
            .map(|p| self.written_at(&at, &p.type_ref))
            .collect();
        let takes = |index: usize, written: &Parameter<'db>| match declared.get(index) {
            Some(Written::Variable(declared)) => matches!(
                &written.ty,
                Written::Variable(variable) if variable.name == declared.name
                    && variable.declaration == declared.declaration
            ),
            _ => params
                .get(index)
                .is_none_or(|p| self.takes_arguments(written, self.type_of(&p.type_ref))),
        };
        let declared = Declared {
            erased: declared.iter().map(|d| self.erasure(d)).collect(),
            takes: &takes,
        };
        self.matches(written, &declared, strict)
    }
}
