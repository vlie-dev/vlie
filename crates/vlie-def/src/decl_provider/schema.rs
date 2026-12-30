// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nominal declarations for expression-produced DataFrame schemas. The
//! declaration owns column names and its body address. The applied type supplies
//! each column's element type through its corresponding type parameter.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FqName, SchemaLocation};

use super::{
    BuildMembersToken, DeclKind, DeclProvider, MemberDecl, MemberDeclKind, SourceLocation,
    TypeParamDecl, named_type_ref,
};
use crate::item_tree::{Modifiers, Name, Nullability, TypeRef, Variance, Visibility};

/// The nominal declaration of a compiler-plugin-produced DataFrame schema.
/// Each column occupies two member slots: its scalar row property followed by
/// its column property. Both slots are parameterized by the same element type.
#[derive(Debug, PartialEq, Eq)]
pub struct SchemaDecl {
    fqn: FqName,
    location: SchemaLocation,
    columns: Arc<[SmolStr]>,
}

impl SchemaDecl {
    pub(super) fn new(fqn: FqName, location: SchemaLocation, columns: Arc<[SmolStr]>) -> Self {
        Self {
            fqn,
            location,
            columns,
        }
    }
}

fn parameter_name(index: usize) -> Name {
    Name::new(format!("T{index}"))
}

impl DeclProvider for SchemaDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        self.fqn.clone()
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        DeclKind::Interface
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::ABSTRACT
    }

    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        (0..self.columns.len())
            .map(|index| TypeParamDecl {
                name: parameter_name(index),
                bounds: Box::default(),
                variance: Variance::Invariant,
                is_reified: false,
                is_only_input_types: false,
            })
            .collect()
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        self.columns
            .iter()
            .enumerate()
            .filter_map(|(index, column)| {
                let base = u32::try_from(index).ok()?.checked_mul(2)?;
                Some([base, base + 1].map(|member_index| MemberDecl {
                    name: Name::new(column.clone()),
                    kind: MemberDeclKind::Property {
                        type_index: member_index,
                        is_var: false,
                        has_custom_getter: false,
                        has_custom_setter: false,
                        has_delegate: false,
                        receiver_type_index: None,
                    },
                    visibility: Visibility::Public,
                    modifiers: Modifiers::ABSTRACT,
                    annotations: Box::default(),
                    member_index,
                    source_location: None,
                    setter_visibility: None,
                }))
            })
            .flatten()
            .collect()
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }

    fn is_kotlin_class(&self, _db: &dyn Db) -> bool {
        true
    }

    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]> {
        Arc::from([])
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        // Item-tree AST IDs deliberately exclude expressions inside bodies.
        None
    }

    fn origin(&self) -> DeclOrigin {
        DeclOrigin::Schema {
            location: self.location.clone(),
            columns: Arc::clone(&self.columns),
        }
    }

    fn member_type_ref(&self, _db: &dyn Db, member_index: u32) -> Option<TypeRef> {
        let index = (member_index / 2) as usize;
        self.columns.get(index)?;
        let element = TypeRef::TypeVariable {
            name: parameter_name(index),
            nullable: Nullability::NotNull,
        };
        if member_index.is_multiple_of(2) {
            Some(element)
        } else {
            Some(named_type_ref(
                "org.jetbrains.kotlinx.dataframe.DataColumn",
                Box::new([element]),
                Nullability::NotNull,
            ))
        }
    }
}
