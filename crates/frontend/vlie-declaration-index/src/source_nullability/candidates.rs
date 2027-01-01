// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read-only prefilter for source declarations that can carry nullability.

use vlie_type_model::mapping::is_nullability_annotation_name;

use vlie_item_tree::{Annotation, ClassItem, MemberItem, ParamItem, TypeParam, TypeRef};

fn has_candidate(annotations: &[Annotation]) -> bool {
    annotations
        .iter()
        .any(|annotation| is_nullability_annotation_name(annotation.name.as_str()))
}

/// The written positions normalized by the source declaration view.
/// Walk them without cloning any syntax or declaration data.
enum Position<'a> {
    Class(&'a ClassItem),
    Member(&'a MemberItem),
    Parameter(&'a ParamItem),
    TypeParameter(&'a TypeParam),
    Type(&'a TypeRef),
}

/// Whether a class has a written annotation that might classify a type.
pub(super) fn contains_candidate(root: &ClassItem) -> bool {
    let mut pending = vec![Position::Class(root)];
    while let Some(position) = pending.pop() {
        match position {
            Position::Class(class) => {
                pending.extend(class.members.iter().map(Position::Member));
                pending.extend(class.record_components.iter().map(Position::Parameter));
                pending.extend(class.type_params.iter().map(Position::TypeParameter));
                pending.extend(
                    class
                        .superclass
                        .iter()
                        .chain(&class.interfaces)
                        .chain(&class.permits)
                        .map(Position::Type),
                );
            }
            Position::Member(member) => match member {
                MemberItem::Field(field) => {
                    if has_candidate(&field.annotations) {
                        return true;
                    }
                    pending.push(Position::Type(&field.type_ref));
                }
                MemberItem::Method(method) => {
                    if has_candidate(&method.annotations) {
                        return true;
                    }
                    pending.extend(method.params.iter().map(Position::Parameter));
                    pending.extend(method.type_params.iter().map(Position::TypeParameter));
                    pending.extend(
                        method
                            .return_type
                            .iter()
                            .chain(&method.throws)
                            .map(Position::Type),
                    );
                }
                MemberItem::Constructor(constructor) => {
                    pending.extend(constructor.params.iter().map(Position::Parameter));
                    pending.extend(constructor.type_params.iter().map(Position::TypeParameter));
                    pending.extend(constructor.throws.iter().map(Position::Type));
                }
                MemberItem::Nested(class) => pending.push(Position::Class(class)),
                MemberItem::EnumConstant(constant) => {
                    pending.extend(constant.body_members.iter().map(Position::Member));
                }
                _ => {}
            },
            Position::Parameter(param) => {
                if has_candidate(&param.annotations) {
                    return true;
                }
                pending.push(Position::Type(&param.type_ref));
            }
            Position::TypeParameter(param) => {
                pending.extend(param.bounds.iter().map(Position::Type));
            }
            Position::Type(ty) => match ty {
                TypeRef::Annotated {
                    annotations, inner, ..
                } => {
                    if has_candidate(annotations) {
                        return true;
                    }
                    pending.push(Position::Type(inner));
                }
                TypeRef::Named {
                    type_args,
                    qualifier_args,
                    ..
                } => {
                    pending.extend(type_args.iter().map(Position::Type));
                    pending.extend(
                        qualifier_args
                            .iter()
                            .flat_map(|args| args.iter())
                            .map(Position::Type),
                    );
                }
                TypeRef::Array { element, .. } | TypeRef::DefinitelyNonNull(element) => {
                    pending.push(Position::Type(element));
                }
                TypeRef::Wildcard {
                    bound: Some((_, bound)),
                } => {
                    pending.push(Position::Type(bound));
                }
                TypeRef::Intersection(bounds) => pending.extend(bounds.iter().map(Position::Type)),
                TypeRef::Function {
                    context,
                    receiver,
                    params,
                    ret,
                    ..
                } => {
                    pending.extend(
                        context
                            .iter()
                            .chain(receiver.iter().map(Box::as_ref))
                            .chain(params)
                            .map(Position::Type),
                    );
                    pending.push(Position::Type(ret));
                }
                _ => {}
            },
        }
    }
    false
}
