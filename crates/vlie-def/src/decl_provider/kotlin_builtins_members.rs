// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member construction for modeled stdlib-less [`super::kotlin_builtins::KotlinBuiltinDecl`]
//! stand-ins (`kotlin.Any` and `kotlin.Unit`).

use std::sync::Arc;

use smol_str::SmolStr;

use super::{MemberDecl, MemberDeclKind, ParamDecl};
use crate::item_tree::{Modifiers, Name, Nullability, TypeRef, Visibility};

const ANY_EQUALS_PARAM_NAMES: &[Option<SmolStr>] = &[Some(SmolStr::new_static("other"))];

pub(super) fn kotlin_type_ref(name: &str, nullable: Nullability) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::new([Name::new("kotlin")]),
        name: Name::new(name),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable,
    }
}

pub(super) fn build_builtin_members(is_unit: bool, is_any: bool) -> Arc<[MemberDecl]> {
    if is_unit {
        return Arc::from([MemberDecl {
            name: Name::new("INSTANCE"),
            kind: MemberDeclKind::Field {
                type_index: 0,
                is_const: false,
            },
            visibility: Visibility::Public,
            modifiers: Modifiers(Modifiers::STATIC.0 | Modifiers::FINAL.0),
            annotations: Box::new([]),
            member_index: 0,
            source_location: None,
            setter_visibility: None,
        }]);
    }
    if !is_any {
        return Arc::from([]);
    }
    Arc::from([
        MemberDecl {
            name: Name::new("equals"),
            kind: MemberDeclKind::Method {
                params: Box::new([ParamDecl {
                    name: Name::new("other"),
                    type_index: 0,
                    has_default: false,
                    is_vararg: false,
                }]),
                return_type_index: 0,
                receiver_type_index: None,
                is_default: false,
            },
            visibility: Visibility::Public,
            modifiers: Modifiers(Modifiers::OPEN.0 | Modifiers::OPERATOR.0),
            annotations: Box::new([]),
            member_index: 0,
            source_location: None,
            setter_visibility: None,
        },
        MemberDecl {
            name: Name::new("hashCode"),
            kind: MemberDeclKind::Method {
                params: Box::new([]),
                return_type_index: 0,
                receiver_type_index: None,
                is_default: false,
            },
            visibility: Visibility::Public,
            modifiers: Modifiers::OPEN,
            annotations: Box::new([]),
            member_index: 1,
            source_location: None,
            setter_visibility: None,
        },
        MemberDecl {
            name: Name::new("toString"),
            kind: MemberDeclKind::Method {
                params: Box::new([]),
                return_type_index: 0,
                receiver_type_index: None,
                is_default: false,
            },
            visibility: Visibility::Public,
            modifiers: Modifiers::OPEN,
            annotations: Box::new([]),
            member_index: 2,
            source_location: None,
            setter_visibility: None,
        },
    ])
}

pub(super) fn builtin_member_type_ref(
    is_unit: bool,
    is_any: bool,
    member_index: u32,
) -> Option<TypeRef> {
    if is_unit {
        return (member_index == 0).then(|| kotlin_type_ref("Unit", Nullability::NotNull));
    }
    if !is_any {
        return None;
    }
    match member_index {
        0 => Some(kotlin_type_ref("Boolean", Nullability::NotNull)),
        1 => Some(kotlin_type_ref("Int", Nullability::NotNull)),
        2 => Some(kotlin_type_ref("String", Nullability::NotNull)),
        _ => None,
    }
}

pub(super) fn builtin_member_param_type_refs(is_any: bool, member_index: u32) -> Box<[TypeRef]> {
    if is_any && member_index == 0 {
        Box::new([kotlin_type_ref("Any", Nullability::Nullable)])
    } else {
        Box::new([])
    }
}

pub(super) fn builtin_member_param_names(
    is_any: bool,
    member_index: u32,
) -> &'static [Option<SmolStr>] {
    if is_any && member_index == 0 {
        ANY_EQUALS_PARAM_NAMES
    } else {
        &[]
    }
}

pub(super) fn builtin_member_param_count(is_any: bool, member_index: u32) -> Option<usize> {
    if !is_any {
        return None;
    }
    match member_index {
        0 => Some(1),
        1 | 2 => Some(0),
        _ => None,
    }
}
