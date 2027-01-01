// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sentinel for unresolved declarations.

use std::sync::Arc;
use vlie_salsa::{Db, FqName, DeclOrigin};
use vlie_item_tree::{Modifiers, Visibility};
use vlie_declaration_types::{DeclKind, MemberDecl, SourceLocation, TypeParamDecl};
use super::{BuildMembersToken, DeclProvider};

/// Sentinel declaration for an unresolved or absent type.
#[derive(Debug, PartialEq, Eq)]
pub struct ErrorDecl {
    /// Qualified name associated with the error declaration, if any.
    pub fqn: FqName,
    /// Origin associated with the error declaration.
    pub origin: DeclOrigin,
}

impl DeclProvider for ErrorDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        self.fqn.clone()
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        DeclKind::Error
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::EMPTY
    }

    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        Arc::from([])
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        Arc::from([])
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[vlie_item_tree::Annotation]> {
        Arc::from([])
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }

    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }
}
