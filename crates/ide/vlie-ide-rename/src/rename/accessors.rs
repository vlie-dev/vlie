// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, Pat, Stmt};
use vlie_item_tree::{PrimitiveType, TypeRef};

use super::*;

/// The JavaBean accessors whose entire body reads or writes the selected
/// field. Inference identifies the field and the parameter, even when they
/// have the same spelling.
pub(super) fn field_accessors<'db>(
    db: &'db dyn Db,
    field: MemberId<'db>,
    new_name: &str,
) -> Vec<(DefKind<'db>, SmolStr)> {
    let Some(source) = def_location(db, &DefKind::Field(field))
        .and_then(|location| db.lookup_file(location.file))
        .filter(|file| file.language(db) == Language::Java)
    else {
        return Vec::new();
    };
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, field.owner) {
        return accessors_in_members(db, field, &members, new_name, |index| {
            vlie_hir_queries::inner_member_function(db, field.owner, index)
        });
    }
    let tree = vlie_item_tree::queries::item_tree(db, source);
    let fqn = field.owner.fqn(db);
    let Some(loc) = vlie_declaration_index::locate_class_path(tree, &fqn.class_path) else {
        return Vec::new();
    };
    let Some(class) = vlie_declaration_index::navigate_class_item(tree, &loc) else {
        return Vec::new();
    };
    accessors_in_members(db, field, &class.members, new_name, |index| {
        Some(vlie_hir_queries::FunctionLoc::of_member(
            db,
            source.file_id(db),
            loc.clone(),
            index,
        ))
    })
}

fn accessors_in_members<'db>(
    db: &'db dyn Db,
    field: MemberId<'db>,
    members: &[vlie_item_tree::MemberItem],
    new_name: &str,
    body_for: impl Fn(u32) -> Option<vlie_hir_queries::FunctionLoc<'db>>,
) -> Vec<(DefKind<'db>, SmolStr)> {
    let Some(vlie_item_tree::MemberItem::Field(item)) = members.get(field.index as usize) else {
        return Vec::new();
    };
    let mut accessors = Vec::new();
    for prefix in ["get", "is", "set"] {
        let name = accessor_name(prefix, item.name.as_str());
        let renamed = accessor_name(prefix, new_name);
        if name == renamed {
            continue;
        }
        for (index, member) in members.iter().enumerate() {
            let vlie_item_tree::MemberItem::Method(method) = member else {
                continue;
            };
            let setter = prefix == "set";
            if method.name.as_str() != name
                || !method.has_body
                || method.params.len() != usize::from(setter)
                || (prefix == "is"
                    && method.return_type.as_ref().map(TypeRef::unannotated)
                        != Some(&TypeRef::Primitive(PrimitiveType::Boolean)))
            {
                continue;
            }
            let Ok(index) = u32::try_from(index) else {
                continue;
            };
            if let Some(func) = body_for(index)
                && trivial_body(db, func, field, setter)
            {
                accessors.push((
                    DefKind::Function(MemberId::new(field.owner, index)),
                    renamed.as_str().into(),
                ));
            }
        }
    }
    accessors
}

fn accessor_name(prefix: &str, name: &str) -> String {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return prefix.to_owned();
    };
    format!(
        "{prefix}{}{rest}",
        first.to_uppercase(),
        rest = chars.as_str()
    )
}

fn trivial_body<'db>(
    db: &'db dyn Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    field: MemberId<'db>,
    setter: bool,
) -> bool {
    let body = vlie_hir_queries::function_body(db, func);
    let Some(root) = body.body.body_expr else {
        return false;
    };
    let Expr::Block {
        stmts, tail: None, ..
    } = &body.body.exprs[root]
    else {
        return false;
    };
    let [stmt] = stmts.as_ref() else {
        return false;
    };
    let Stmt::Expr(expr) = body.body.stmts[*stmt] else {
        return false;
    };
    let inference = vlie_inference_bodies::inference(db, func);
    let path_kind = |expr| inference.path_resolutions.get(expr).map(|def| def.kind);
    let names_field = |expr| match &body.body.exprs[expr] {
        Expr::Path(path) if path.segments.len() == 1 => {
            path_kind(expr) == Some(DefKind::Field(field))
        }
        Expr::FieldAccess { receiver, .. } => {
            let own_receiver = matches!(body.body.exprs[*receiver], Expr::This { .. })
                || path_kind(*receiver) == Some(DefKind::Type(field.owner))
                || inference
                    .type_name(*receiver)
                    .is_some_and(|name| name.type_id() == field.owner);
            own_receiver
                && inference.field_resolutions.get(expr).map(|def| def.kind)
                    == Some(DefKind::Field(field))
        }
        _ => false,
    };
    match (&body.body.exprs[expr], setter) {
        (
            Expr::Return {
                value: Some(value), ..
            },
            false,
        ) => names_field(*value),
        (Expr::Assign { target, value }, true) => {
            let [param] = body.body.params.as_ref() else {
                return false;
            };
            let Pat::Bind { binding, .. } = body.body.pats[*param] else {
                return false;
            };
            names_field(*target)
                && (matches!(body.body.exprs[*value], Expr::LocalRef(id) if id == binding)
                    || path_kind(*value)
                        == Some(DefKind::Local {
                            body_owner: func,
                            binding,
                        }))
        }
        _ => false,
    }
}
