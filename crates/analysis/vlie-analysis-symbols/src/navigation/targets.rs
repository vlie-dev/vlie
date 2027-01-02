// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Mapping resolved symbols to their source declarations and class properties.

use rowan::TextRange;
use vlie_core::FileId;
use vlie_hir_queries::{DefKind, FunctionLoc};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use super::declarations::{
    NavTarget, body_class_member_declared_here, declaration_node_at, declaration_spans,
    field_declarator, header_name, header_parameter_declared_here, names, type_decl,
};

/// The syntax declaration of an anonymous method or property, in collector order.
pub fn anonymous_member_node(
    db: &dyn Db,
    member: vlie_hir_queries::MemberId<'_>,
) -> Option<(FileId, SyntaxNode)> {
    let (file, members) = crate::body_classes::body_class_members(db, member.owner)?;
    let field_or_member = if members.iter().any(|(index, _)| *index == member.index) {
        member
    } else {
        body_record_component_members(db, member)?.0
    };
    let (_, node) = members
        .into_iter()
        .find(|(index, _)| *index == field_or_member.index)?;
    Some((file, node))
}

/// The synthesized field and optional synthesized accessor of a component
/// in a Java record declared inside a body. The item tree gives both the
/// record's own AST id, distinguishing an explicit accessor.
pub fn body_record_component_members<'db>(
    db: &'db dyn Db,
    member: vlie_hir_queries::MemberId<'db>,
) -> Option<(
    vlie_hir_queries::MemberId<'db>,
    Option<vlie_hir_queries::MemberId<'db>>,
)> {
    let record = vlie_hir_queries::local_class_item(db, member.owner)?;
    if record.kind != vlie_item_tree::ClassKind::Record {
        return None;
    }
    let name = match record.members.get(member.index as usize)? {
        vlie_item_tree::MemberItem::Field(field) if field.ast_id == record.ast_id => &field.name,
        vlie_item_tree::MemberItem::Method(method)
            if method.ast_id == record.ast_id && method.params.is_empty() =>
        {
            &method.name
        }
        _ => return None,
    };
    let field = record.members.iter().position(|item| {
        matches!(item, vlie_item_tree::MemberItem::Field(field) if field.ast_id == record.ast_id && &field.name == name)
    })?;
    let accessor = record.members.iter().position(|item| {
        matches!(item, vlie_item_tree::MemberItem::Method(method) if method.ast_id == record.ast_id && method.params.is_empty() && &method.name == name)
    });
    let field = vlie_hir_queries::MemberId::new(member.owner, u32::try_from(field).ok()?);
    let accessor = accessor
        .and_then(|index| u32::try_from(index).ok())
        .map(|index| vlie_hir_queries::MemberId::new(member.owner, index));
    Some((field, accessor))
}

/// The declaration of a member whose owner is inside a body.
pub fn body_member_item(
    db: &dyn Db,
    member: vlie_hir_queries::MemberId<'_>,
) -> Option<vlie_item_tree::MemberItem> {
    vlie_hir_queries::local_or_anon_members(db, member.owner)?
        .get(member.index as usize)
        .cloned()
}

/// The name source code spells `kind` with: a constructor is spelled with
/// its class's name. A library member's index counts the members of the
/// copy `view` reads.
pub fn def_name<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    kind: &DefKind<'db>,
) -> Option<smol_str::SmolStr> {
    match kind {
        DefKind::TypeAlias(loc) => vlie_declarations_kotlin::type_alias_name(db, view, *loc),
        DefKind::Package(name) => name.text(db).rsplit('.').next().map(Into::into),
        DefKind::Type(tid) => tid.fqn(db).class_path.last().cloned(),
        DefKind::Constructor(member) => member.owner.fqn(db).class_path.last().cloned(),
        DefKind::Function(member) | DefKind::Field(member) | DefKind::Property(member) => {
            if let Some(item) = body_member_item(db, *member) {
                return match item {
                    vlie_item_tree::MemberItem::Method(m) => Some(m.name.as_str().into()),
                    vlie_item_tree::MemberItem::Property(p) => Some(p.name.as_str().into()),
                    vlie_item_tree::MemberItem::Field(f) => Some(f.name.as_str().into()),
                    vlie_item_tree::MemberItem::EnumConstant(c) => Some(c.name.as_str().into()),
                    _ => None,
                };
            }
            let found = type_decl(db, view, member.owner).member(db, member.index)?;
            Some(found.name.as_str().into())
        }
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir_queries::function_body(db, *body_owner);
            Some(body.body.bindings[*binding].name.clone())
        }
        _ => None,
    }
}

/// Where the type or member `kind` is declared, or `None` for a local or a
/// library declaration. A source declaration has one copy, so no view
/// changes the answer.
pub fn def_location(
    db: &dyn Db,
    kind: &DefKind<'_>,
) -> Option<vlie_declaration_types::SourceLocation> {
    let pool = vlie_declaration_index::ClassViewKey::POOL;
    match kind {
        DefKind::TypeAlias(loc) => {
            let (file, alias) = vlie_declarations_kotlin::source_alias_item(db, *loc)?;
            Some(vlie_declaration_types::SourceLocation {
                file,
                ast_id: alias.ast_id,
            })
        }
        DefKind::Type(tid) => type_decl(db, pool, *tid).source_location(db),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            type_decl(db, pool, member.owner)
                .member(db, member.index)?
                .source_location
        }
        _ => None,
    }
}

/// The source declaration of `kind`, or `None` for a library declaration.
pub fn def_target(db: &dyn Db, kind: &DefKind<'_>) -> Option<NavTarget> {
    match kind {
        DefKind::Property(member)
            if matches!(
                member.owner.origin(db),
                vlie_salsa::DeclOrigin::Schema { .. }
            ) =>
        {
            let (file, range) = vlie_inference_bodies::schema_source_location(db, *member)?;
            let source = db.lookup_file(file)?;
            let root = vlie_parse_queries::queries::full_cst(db, source).cst();
            if range.is_empty() || range.end() > root.text_range().end() {
                return None;
            }
            let range = vlie_parse_queries::positioning::significant_range(&root, range);
            Some(NavTarget {
                file,
                full_range: range,
                focus_range: range,
            })
        }
        // A class declared in a body has no item: its declaration, or an
        // anonymous class's `new` expression, is read from the body.
        DefKind::Type(tid)
            if matches!(
                tid.origin(db),
                vlie_salsa::DeclOrigin::Anonymous { .. } | vlie_salsa::DeclOrigin::Local { .. }
            ) =>
        {
            crate::body_classes::body_class_target(db, *tid)
        }
        // Nor do its members have an item: each is the child of its class
        // body at the member's index.
        DefKind::Function(member)
        | DefKind::Property(member)
        | DefKind::Field(member)
        | DefKind::Constructor(member)
            if matches!(
                member.owner.origin(db),
                vlie_salsa::DeclOrigin::Anonymous { .. } | vlie_salsa::DeclOrigin::Local { .. }
            ) =>
        {
            if let Some((file, node)) = anonymous_member_node(db, *member)
                && let Some(name) = header_name(&node)
            {
                return Some(NavTarget {
                    file,
                    full_range: node.text_range(),
                    focus_range: name.text_range(),
                });
            }
            // An implicit constructor shares its class's selection. An
            // explicit constructor still has its own declaration above.
            if matches!(kind, DefKind::Constructor(_))
                && matches!(
                    body_member_item(db, *member),
                    Some(vlie_item_tree::MemberItem::Constructor(_))
                )
            {
                return crate::body_classes::body_class_target(db, member.owner);
            }
            None
        }
        DefKind::Type(_)
        | DefKind::TypeAlias(_)
        | DefKind::Function(_)
        | DefKind::Field(_)
        | DefKind::Property(_)
        | DefKind::Constructor(_) => {
            let location = def_location(db, kind)?;
            if let DefKind::Field(member) | DefKind::Function(member) | DefKind::Property(member) =
                kind
                && let Some(target) = header_parameter_target(db, *member, &location)
            {
                return Some(target);
            }
            location_target(db, location.file, location.ast_id)
        }
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir_queries::function_body(db, *body_owner);
            // A binding lowered from a raw token, such as a for-each
            // variable, has only the range of its name.
            let Some(ptr) = body.source_map.binding_source(*binding).cloned().flatten() else {
                let name = body.source_map.binding_name_range_at(
                    *binding,
                    vlie_hir_queries::body_base_offset(db, *body_owner),
                )?;
                return Some(NavTarget {
                    file: body_owner.file(db),
                    full_range: name,
                    focus_range: name,
                });
            };
            let source = db.lookup_file(body_owner.file(db))?;
            let parse = vlie_parse_queries::queries::full_cst(db, source);
            let root = SyntaxNode::new_root(parse.green().clone());
            let node =
                ptr.node_in_file(&root, vlie_hir_queries::body_base_offset(db, *body_owner))?;
            let spellings = crate::spelling::Spellings::of(db, kind)?;
            let focus = crate::spelling::name_token(
                &node,
                &spellings,
                crate::spelling::NameRole::Declaration,
            )?;
            Some(NavTarget {
                file: body_owner.file(db),
                full_range: declaration_range(&node),
                focus_range: focus.text_range(),
            })
        }
        DefKind::Package(_) => None,
        DefKind::TypeParam { owner, index } => {
            let location = type_decl(db, vlie_declaration_index::ClassViewKey::POOL, *owner)
                .source_location(db)?;
            let class = declaration_node(db, location.file, location.ast_id)?;
            let parameter = type_parameters(&class).nth(usize::from(*index))?;
            Some(NavTarget {
                file: location.file,
                full_range: parameter.text_range(),
                focus_range: header_name(&parameter)?.text_range(),
            })
        }
    }
}

/// The header parameter that declares `member`: the record component of a
/// record's implied field or accessor (JLS 8.10.3), or the `val` or `var`
/// parameter of a Kotlin primary constructor that declares a property. Those
/// members share their class's location, so without this they would lead to
/// the class's name.
fn header_parameter_target(
    db: &dyn Db,
    member: vlie_hir_queries::MemberId<'_>,
    location: &vlie_declaration_types::SourceLocation,
) -> Option<NavTarget> {
    let parameter = header_parameter(db, member, location)?;
    Some(NavTarget {
        file: location.file,
        full_range: declaration_range(&parameter),
        focus_range: header_name(&parameter)?.text_range(),
    })
}

/// The record component or Kotlin primary constructor parameter that
/// declares the member.
pub fn header_parameter(
    db: &dyn Db,
    member: vlie_hir_queries::MemberId<'_>,
    location: &vlie_declaration_types::SourceLocation,
) -> Option<SyntaxNode> {
    let node = declaration_node(db, location.file, location.ast_id)?;
    // A header parameter is source, which has one copy, so no view changes it.
    let decl = type_decl(db, vlie_declaration_index::ClassViewKey::POOL, member.owner);
    let found = decl.member(db, member.index)?;
    let implied = match (node.kind(), &found.kind) {
        (SyntaxKind::RECORD_DECL, vlie_declaration_types::MemberDeclKind::Field { .. }) => true,
        (SyntaxKind::RECORD_DECL, vlie_declaration_types::MemberDeclKind::Method { .. }) => {
            decl.member_param_count(db, member.index) == Some(0)
        }
        (SyntaxKind::KT_CLASS_DECL, vlie_declaration_types::MemberDeclKind::Property { .. }) => {
            true
        }
        _ => false,
    };
    if !implied {
        return None;
    }
    header_parameters(&node)
        .find(|p| header_name(p).is_some_and(|name| names(&name, found.name.as_str())))
}

/// The parameters a class header lists, in order: a record's components or
/// the parameters of a Kotlin primary constructor that declare properties.
pub fn header_parameters(class: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    let primary = class
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR);
    class
        .children()
        .chain(primary.flat_map(|c| c.children()))
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::PARAM_LIST | SyntaxKind::KT_CLASS_PARAM_LIST
            )
        })
        .flat_map(|list| list.children())
        .filter(|c| {
            c.kind() == SyntaxKind::RECORD_COMPONENT
                || (c.kind() == SyntaxKind::KT_CLASS_PARAM && declares_property(c))
        })
}

/// The class member `symbol` stands for, when it is a binding a body has for
/// one: a property in a Kotlin class's initialization body, or a record
/// component's field for the parameter of a compact constructor.
///
/// A Kotlin class's initialization body declares as a binding each property
/// declared in the class body or by a `val` or `var` parameter of the primary
/// constructor, and a compact constructor takes its record's components as
/// parameters (JLS 8.10.4.2). The body sees such a member as a local, but
/// every other body names it by the class's member, so a request that
/// compares symbols reads this one. Any other symbol, such as a constructor
/// parameter that declares no member or a local of an `init` block, is its
/// own.
pub fn class_property<'db>(db: &'db dyn Db, symbol: DefKind<'db>) -> DefKind<'db> {
    let DefKind::Local {
        body_owner,
        binding,
    } = symbol
    else {
        return symbol;
    };
    let class_init = if let Some(step) = body_owner.inner_step(db) {
        step.member == vlie_hir_queries::InnerMember::ClassInit
    } else {
        body_owner.owner(db) == vlie_hir_queries::BodyOwner::ClassInit
    };
    if !class_init {
        let body = vlie_hir_queries::function_body(db, body_owner);
        if !body.source_map.is_record_component(binding) {
            return symbol;
        }
        return component_field(db, body_owner, &body, binding).unwrap_or(symbol);
    }
    declared_property(db, body_owner, binding).unwrap_or(symbol)
}

/// The field of the record component that the parameter `binding` of the
/// compact constructor `body_owner`, whose body is `body`, is written as.
fn component_field<'db>(
    db: &'db dyn Db,
    body_owner: FunctionLoc<'db>,
    body: &vlie_hir_queries::BodyWithSourceMap<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> Option<DefKind<'db>> {
    let source = db.lookup_file(body_owner.file(db))?;
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db, source)
            .green()
            .clone(),
    );
    let component = body.source_map.binding_node(
        binding,
        &root,
        vlie_hir_queries::body_base_offset(db, body_owner),
    )?;
    let name = header_name(&component)?;
    if body_owner.inner_step(db).is_none() {
        return header_parameter_declared_here(db, source, &name);
    }
    let owner = vlie_hir_queries::inner_class_type_id(db, body_owner)?;
    let index = vlie_hir_queries::local_or_anon_members(db, owner)?
        .iter()
        .position(|member| {
            matches!(member, vlie_item_tree::MemberItem::Field(f) if names(&name, f.name.as_str()))
        })?;
    let index = u32::try_from(index).ok()?;
    Some(DefKind::Field(vlie_hir_queries::MemberId::new(
        owner, index,
    )))
}

fn declared_property<'db>(
    db: &'db dyn Db,
    body_owner: FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> Option<DefKind<'db>> {
    let body = vlie_hir_queries::function_body(db, body_owner);
    let source = db.lookup_file(body_owner.file(db))?;
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db, source)
            .green()
            .clone(),
    );
    let node = body.source_map.binding_node(
        binding,
        &root,
        vlie_hir_queries::body_base_offset(db, body_owner),
    )?;
    let declares = match node.kind() {
        SyntaxKind::KT_PROPERTY_DECL => node
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY),
        SyntaxKind::KT_CLASS_PARAM => declares_property(&node),
        _ => false,
    };
    if !declares {
        return None;
    }
    if body_owner.inner_step(db).is_some() {
        return body_class_member_declared_here(db, source, &header_name(&node)?);
    }
    let tree = vlie_item_tree::queries::item_tree(db, source);
    let fqn =
        vlie_declaration_index::compute_fqn(body_owner.file(db), tree, body_owner.item_loc(db)?);
    vlie_declaration_index::class_item_for_fqn(tree, &fqn)?;
    let owner =
        vlie_salsa::TypeId::new(db, vlie_salsa::DeclOrigin::Source(body_owner.file(db)), fqn);
    let name = &body.body.bindings[binding].name;
    type_decl(db, vlie_declaration_index::ClassViewKey::POOL, owner)
        .members(db)
        .iter()
        .find(|member| {
            member.name.as_str() == name.as_str()
                && matches!(
                    member.kind,
                    vlie_declaration_types::MemberDeclKind::Property { .. }
                )
                && declared_by(db, member, &node)
        })
        .map(|member| crate::symbol::member_symbol(owner, member))
}

/// Whether the property `member` is the one `node` declares: a property
/// declaration is its own member's location, and a header parameter shares its
/// class's, so a member extension property of the same name is not it.
fn declared_by(
    db: &dyn Db,
    member: &vlie_declaration_types::MemberDecl,
    node: &SyntaxNode,
) -> bool {
    let Some(location) = member.source_location.as_ref() else {
        return false;
    };
    let Some(declaration) = declaration_node(db, location.file, location.ast_id) else {
        return false;
    };
    match node.kind() {
        SyntaxKind::KT_PROPERTY_DECL => declaration.text_range() == node.text_range(),
        _ => declaration.kind() != SyntaxKind::KT_PROPERTY_DECL,
    }
}

/// Whether a Kotlin class parameter declares a property, by `val` or `var`.
fn declares_property(parameter: &SyntaxNode) -> bool {
    parameter
        .children_with_tokens()
        .any(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

/// The declaration node `ast_id` names in `file`'s diet tree.
pub fn declaration_node(
    db: &dyn Db,
    file: FileId,
    ast_id: vlie_item_tree::FileAstId,
) -> Option<SyntaxNode> {
    let source = db.lookup_file(file)?;
    let span = *declaration_spans(db, source).get(ast_id.0 as usize)?;
    let parse = vlie_parse_queries::queries::diet_cst(db, source);
    let root = SyntaxNode::new_root(parse.green().clone());
    declaration_node_at(&root, span)
}

/// The declaration node `ast_id` names in `file`, with its own name as the
/// focus: a Java field's is its declarator's, where one declaration has
/// several. An unnamed primary constructor shares its class's name.
pub fn location_target(
    db: &dyn Db,
    file: FileId,
    ast_id: vlie_item_tree::FileAstId,
) -> Option<NavTarget> {
    let node = &declaration_node(db, file, ast_id)?;
    let full_range = declaration_range(node);
    if node.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR
        && header_name(node).is_none()
        && let Some(name) = node.parent().and_then(|class| header_name(&class))
    {
        let focus_range = name.text_range();
        return Some(NavTarget {
            file,
            full_range: focus_range.cover(full_range),
            focus_range,
        });
    }
    let focus = if node.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR {
        node.children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|token| token.text() == "constructor")
    } else {
        let spans = declaration_spans(db, db.lookup_file(file)?);
        let declarator = field_declarator(node, &spans, ast_id.0 as usize);
        header_name(declarator.as_ref().unwrap_or(node)).or_else(|| {
            // An unnamed companion object is named by its `object` keyword.
            node.children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|token| node.kind() == SyntaxKind::KT_OBJECT_DECL && token.text() == "object")
        })
    };
    Some(NavTarget {
        file,
        full_range,
        focus_range: focus.map_or(node.text_range(), |t| t.text_range()),
    })
}

/// The type parameters a class or method declaration declares, in order.
pub fn type_parameters(declaration: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    declaration
        .children()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_PARAM_LIST
            )
        })
        .flat_map(|list| list.children())
        .filter(|c| matches!(c.kind(), SyntaxKind::TYPE_PARAM | SyntaxKind::KT_TYPE_PARAM))
}

/// A declaration's range without the trivia before it, so the outline
/// highlights the declaration and not the blank lines above.
pub fn declaration_range(node: &SyntaxNode) -> TextRange {
    let start = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or(node.text_range().start(), |t| t.text_range().start());
    TextRange::new(start, node.text_range().end())
}
