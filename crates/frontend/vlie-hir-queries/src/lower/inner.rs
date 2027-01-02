// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bodies of the members of a class declared inside a body: lowering
//! each from its own declaration, and the declarations themselves.

use std::sync::Arc;

use vlie_core::Language;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::queries::full_cst;
use vlie_syntax_kind::SyntaxKind;

use super::ctx::LoweringCtx;
use super::entry::{lower_accessor, lower_kotlin_member};
use super::{annotations, lower_java, lower_kotlin};
use crate::{Body, BodyWithSourceMap, FunctionLoc, PatId};

/// The function whose body declares the class `func` is a member of: `func`
/// without the last step of its path.
pub fn declaring_function<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> FunctionLoc<'db> {
    func.parent(db)
}

/// The record of method `method_idx` of the class `class` declared in `body`.
pub fn inner_method_info<'a>(
    body: &'a Body<'_>,
    class: crate::InnerClass,
    method_idx: u32,
) -> Option<&'a crate::AnonMethodInfo> {
    let (methods, _) = inner_class_members(body, class)?;
    methods.get(method_idx as usize)
}

/// The methods and other bodies of the class `class` declared in `body`.
pub(crate) fn inner_class_members<'a>(
    body: &'a Body<'_>,
    class: crate::InnerClass,
) -> Option<(&'a [crate::AnonMethodInfo], &'a crate::InnerBodies)> {
    match class {
        crate::InnerClass::Anonymous(i) => {
            let info = body.anonymous_classes.get(i as usize)?;
            Some((&info.methods, &info.bodies))
        }
        crate::InnerClass::Local(i) => {
            let info = body.local_classes.get(i as usize)?;
            Some((&info.methods, &info.bodies))
        }
    }
}

/// The declaration of the anonymous- or local-class method or constructor
/// `func` names, read from its own declaration the way the item tree reads a
/// member, or `None` when `func` names no such member.
pub fn inner_member_item<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Option<vlie_item_tree::MemberItem> {
    let class = func.inner_class(db)?;
    let method_idx = func.inner_method_index(db)?;
    let file_id = func.file(db);
    let declaring = declaring_function(db, func);
    let parent = crate::function_body(db, declaring);
    let method_info = inner_method_info(&parent.body, class, method_idx)?;
    let source_file = db.lookup_file(file_id)?;
    let language = source_file.language(db);
    let cst_root = full_cst(db, source_file).cst();
    let node = method_info
        .cst_ptr
        .node_in_file(&cst_root, crate::body_base_offset(db, declaring))?;
    let mut member = match node.kind() {
        SyntaxKind::CONSTRUCTOR_DECL => {
            vlie_item_tree::java_constructor_item_from_node(file_id, &node)
                .map(vlie_item_tree::MemberItem::Constructor)
        }
        SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
            vlie_item_tree::kotlin_constructor_item_from_node(file_id, &node)
                .map(vlie_item_tree::MemberItem::Constructor)
        }
        _ => vlie_item_tree::method_item_from_node(file_id, &node, language)
            .map(vlie_item_tree::MemberItem::Method),
    }?;
    vlie_declaration_index::normalize_java_member_declarations(
        db,
        source_file,
        std::slice::from_mut(&mut member),
    );
    Some(member)
}

/// The Kotlin property of an anonymous or local class whose value or
/// accessor `func` is, read from its own declaration; `None` when `func` is
/// no such body.
pub fn inner_property_item(
    db: &dyn vlie_salsa::Db,
    func: FunctionLoc<'_>,
) -> Option<vlie_item_tree::PropertyItem> {
    let step = func.inner_step(db)?;
    let index = match step.member {
        crate::InnerMember::Property(index) => index,
        crate::InnerMember::Accessor { property, .. } => property,
        _ => return None,
    };
    let declaring = declaring_function(db, func);
    let parent = crate::function_body(db, declaring);
    let (_, bodies) = inner_class_members(&parent.body, step.class)?;
    let property = bodies.properties.get(index as usize)?;
    let source_file = db.lookup_file(func.file(db))?;
    let cst_root = full_cst(db, source_file).cst();
    let node = property
        .cst_ptr
        .node_in_file(&cst_root, crate::body_base_offset(db, declaring))?;
    vlie_item_tree::kotlin_property_item_from_node(func.file(db), &node)
}

/// The declaration node of the function whose body `func` is: a top-level
/// function's or a member method the item tree declares, or that of a method
/// of a class declared inside a body; `None` for any other body.
pub fn function_declaration_node<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Option<SyntaxNode> {
    let source_file = db.lookup_file(func.file(db))?;
    let cst_root = full_cst(db, source_file).cst();
    if let Some(class) = func.inner_class(db) {
        let index = func.inner_method_index(db)?;
        let declaring = declaring_function(db, func);
        let parent = crate::function_body(db, declaring);
        let info = inner_method_info(&parent.body, class, index)?;
        return info
            .cst_ptr
            .node_in_file(&cst_root, crate::body_base_offset(db, declaring));
    }
    let tree = vlie_item_tree::queries::item_tree(db, source_file);
    let item = func.function_item(db, tree)?;
    crate::bodies::declaration_node_in_file(db, source_file, &cst_root, item.ast_id)
}

/// [`inner_member_item`] when it is a method, which a constructor isn't.
pub fn anonymous_method_item<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Option<vlie_item_tree::FunctionItem> {
    match inner_member_item(db, func)? {
        vlie_item_tree::MemberItem::Method(f) => Some(f),
        _ => None,
    }
}

/// The declaration of the field of a Java anonymous or local class whose
/// initializer `func` is, read from its own declaration the way the item
/// tree reads a member field, or `None` when `func` is no such body.
pub fn inner_field_item(
    db: &dyn vlie_salsa::Db,
    func: FunctionLoc<'_>,
) -> Option<vlie_item_tree::FieldItem> {
    let step = func.inner_step(db)?;
    let crate::InnerMember::Field(index) = step.member else {
        return None;
    };
    let declaring = declaring_function(db, func);
    let parent = crate::function_body(db, declaring);
    let (_, bodies) = inner_class_members(&parent.body, step.class)?;
    let field = bodies.fields.get(index as usize)?;
    let source_file = db.lookup_file(func.file(db))?;
    let cst_root = full_cst(db, source_file).cst();
    let node = field
        .cst_ptr
        .node_in_file(&cst_root, crate::body_base_offset(db, declaring))?;
    let field = vlie_item_tree::java_field_items_from_node(func.file(db), &node)
        .into_iter()
        .find(|item| item.name.as_str() == field.name.as_str())?;
    let mut member = vlie_item_tree::MemberItem::Field(field);
    vlie_declaration_index::normalize_java_member_declarations(
        db,
        source_file,
        std::slice::from_mut(&mut member),
    );
    match member {
        vlie_item_tree::MemberItem::Field(field) => Some(field),
        _ => None,
    }
}

/// Whether `func` is the creation of a constant of a Java enum declared in a
/// body.
pub(super) fn is_inner_enum_constant(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    let Some(step) = func.inner_step(db) else {
        return false;
    };
    let crate::InnerMember::Field(index) = step.member else {
        return false;
    };
    let parent = crate::function_body(db, declaring_function(db, func));
    inner_class_members(&parent.body, step.class)
        .and_then(|(_, bodies)| bodies.fields.get(index as usize))
        .is_some_and(|field| field.cst_ptr.kind == SyntaxKind::ENUM_CONSTANT)
}

/// Whether `func` is the initializer of a static field or a static
/// initializer block of a Java anonymous or local class, a local interface's
/// fields being implicitly static (JLS 9.3). `false` for any other body.
pub fn is_static_inner_member(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    let Some(step) = func.inner_step(db) else {
        return false;
    };
    let declaring = declaring_function(db, func);
    let parent = crate::function_body(db, declaring);
    let Some((_, bodies)) = inner_class_members(&parent.body, step.class) else {
        return false;
    };
    let ptr = match step.member {
        crate::InnerMember::Method(_)
        | crate::InnerMember::DefaultConstructor
        | crate::InnerMember::ClassInit
        | crate::InnerMember::Property(_)
        | crate::InnerMember::Accessor { .. }
        | crate::InnerMember::Annotations => return false,
        crate::InnerMember::Field(index) => match bodies.fields.get(index as usize) {
            Some(field) => &field.cst_ptr,
            None => return false,
        },
        crate::InnerMember::Initializer(index) => match bodies.initializers.get(index as usize) {
            Some(ptr) => ptr,
            None => return false,
        },
    };
    // An enum constant is implicitly static (JLS 8.9.3).
    if ptr.kind == SyntaxKind::ENUM_CONSTANT {
        return true;
    }
    let in_interface = match step.class {
        crate::InnerClass::Local(i) => parent
            .body
            .local_classes
            .get(i as usize)
            .is_some_and(|info| info.declaration_site.kind == SyntaxKind::INTERFACE_DECL),
        crate::InnerClass::Anonymous(_) => false,
    };
    if in_interface && matches!(step.member, crate::InnerMember::Field(_)) {
        return true;
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let cst_root = full_cst(db, source_file).cst();
    let Some(node) = ptr.node_in_file(&cst_root, crate::body_base_offset(db, declaring)) else {
        return false;
    };
    let has_static = |n: &SyntaxNode| {
        n.children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::STATIC_KW)
    };
    has_static(&node)
        || node
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .any(|m| has_static(&m))
}

/// Lower the member `step` names of a class declared in the body of `func`'s
/// parent: a method's body, a field's initializer or an initializer block,
/// each read from the node the parent's lowering recorded.
pub(super) fn lower_inner_member<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    step: crate::InnerStep,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    let file_id = func.file(db);
    let declaring = declaring_function(db, func);
    let parent = crate::function_body(db, declaring);
    let parent_base = crate::body_base_offset(db, declaring);
    let (methods, bodies) = inner_class_members(&parent.body, step.class)?;

    let source_file = db.lookup_file(file_id)?;
    let language = source_file.language(db);
    let cst_root = full_cst(db, source_file).cst();

    let class_node = || {
        let site = match step.class {
            crate::InnerClass::Anonymous(i) => {
                let info = parent.body.anonymous_classes.get(i as usize)?;
                info.declaration_site.as_ref()?
            }
            crate::InnerClass::Local(i) => {
                &parent.body.local_classes.get(i as usize)?.declaration_site
            }
        };
        site.node_in_file(&cst_root, parent_base)
    };
    let class_item = || vlie_item_tree::class_item_from_node(file_id, &class_node()?, language);

    let mut ctx = LoweringCtx::new(db, func);
    let (params, body_expr) = match (step.member, language) {
        (crate::InnerMember::Method(index), _) => {
            let method_info = methods.get(index as usize)?;
            let method_node = method_info.cst_ptr.node_in_file(&cst_root, parent_base)?;
            match language {
                Language::Java => {
                    annotations::lower_on_java(&mut ctx, &method_node);
                    let p = lower_java::lower_params(&mut ctx, &method_node);
                    let b = lower_java::lower_function_body(&mut ctx, &method_node);
                    (p, b)
                }
                Language::Kotlin | Language::KotlinScript => {
                    annotations::lower_on_kotlin(&mut ctx, &method_node);
                    lower_kotlin_member(
                        &mut ctx,
                        &method_node,
                        method_info.has_expression_body,
                        class_item().as_ref(),
                        || None,
                    )
                }
                _ => (Box::new([]) as Box<[PatId<'db>]>, None),
            }
        }
        (crate::InnerMember::Field(index), Language::Java) => {
            let field = bodies.fields.get(index as usize)?;
            let field_node = field.cst_ptr.node_in_file(&cst_root, parent_base)?;
            if field_node.kind() == SyntaxKind::ENUM_CONSTANT {
                let class = class_node()?;
                let enum_name = super::node_ident_text(&class).unwrap_or_default();
                let creation = lower_java::lower_enum_constant(&mut ctx, &field_node, &enum_name);
                return Some(Arc::new(ctx.finish(Box::new([]), Some(creation))));
            }
            if annotations::owns_field_annotations(&field_node, &field.name) {
                annotations::lower_on_java(&mut ctx, &field_node);
            }
            let b = lower_java::lower_field_initializer(&mut ctx, &field_node, &field.name);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        (crate::InnerMember::Initializer(index), Language::Java) => {
            let ptr = bodies.initializers.get(index as usize)?;
            let node = ptr.node_in_file(&cst_root, parent_base)?;
            let b = lower_java::lower_function_body(&mut ctx, &node);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        (crate::InnerMember::DefaultConstructor, Language::Java) => {
            let crate::InnerClass::Local(index) = step.class else {
                return None;
            };
            let class = parent.body.local_classes.get(index as usize)?;
            if !crate::bodies::has_local_default_constructor(class) {
                return None;
            }
            let class_node = class
                .declaration_site
                .node_in_file(&cst_root, parent_base)?;
            let b = lower_java::lower_default_constructor(&mut ctx, &class_node);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        (crate::InnerMember::ClassInit, Language::Kotlin | Language::KotlinScript) => {
            let class_node = class_node()?;
            let params =
                lower_kotlin::members::lower_primary_constructor_params(&mut ctx, &class_node);
            let body = lower_kotlin::members::lower_class_init(&mut ctx, &class_node);
            (params, body)
        }
        (crate::InnerMember::Property(index), Language::Kotlin | Language::KotlinScript) => {
            let property = bodies.properties.get(index as usize)?;
            let decl = property.cst_ptr.node_in_file(&cst_root, parent_base)?;
            lower_kotlin_member(&mut ctx, &decl, false, None, class_node)
        }
        (
            crate::InnerMember::Accessor { property, setter },
            Language::Kotlin | Language::KotlinScript,
        ) => {
            let property = bodies.properties.get(property as usize)?;
            if setter {
                property.setter?;
            } else {
                property.getter?;
            }
            let decl = property.cst_ptr.node_in_file(&cst_root, parent_base)?;
            return lower_accessor(db, func, &decl, setter);
        }
        (crate::InnerMember::Annotations, _) => {
            let written = annotations::on_inner_class_parts(&class_node()?);
            let b = annotations::lower_annotation_values(&mut ctx, &written, &[]);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        _ => return None,
    };

    Some(Arc::new(ctx.finish(params, body_expr)))
}
