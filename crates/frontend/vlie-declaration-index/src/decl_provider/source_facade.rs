// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Synthetic file-facade declarations for Kotlin source files' top-level
//! functions and properties.

use std::sync::Arc;

use smol_str::format_smolstr;
use vlie_core::FileId;
use vlie_salsa::{Db, DeclOrigin, FqName};

use vlie_item_tree::item_tree::{
    Annotation, FunctionItem, Item, ItemTree, Modifiers, Name, Visibility,
};

use super::kotlin_api::{
    KotlinApiAvailability, source_api_availability, source_property_api_availability,
};
use super::source::source_param_decls;
use super::{
    BuildMembersToken, DeclKind, DeclProvider, InlineParamKind, MemberDecl, MemberDeclKind,
    ParamDecl, SourceLocation, TypeParamDecl, inline_param_kind,
};

/// The parameters of a top-level function: an extension's receiver first,
/// named as kotlinc names it, then the declared ones, which is how Kotlin
/// resolution matches an extension's receiver against a call's.
fn facade_method_params(function: &FunctionItem) -> Box<[ParamDecl]> {
    let receiver = function.receiver_type.as_ref().map(|_| ParamDecl {
        name: Name::new(format_smolstr!("$this${}", function.name)),
        has_default: false,
        is_vararg: false,
    });
    receiver
        .into_iter()
        .chain(source_param_decls(&function.params))
        .collect()
}

/// The facade class kotlinc compiles a Kotlin source file's top-level
/// declarations into, such as `BoxKt` for `Box.kt` (SPC-0600, REQ-9913).
///
/// Its members are the file's top-level functions and properties, each
/// static, and a member's index is its item's position in the file's item
/// tree, so a `MemberId` on the facade names the top-level declaration.
/// It is the declared view of the facade, which Kotlin resolution reads:
/// each member has its Kotlin name, and an extension takes its receiver as
/// its first parameter. Java reads the facade class of the file's JVM
/// projection instead, with the names kotlinc gives (ADR-0679). The files of
/// one multi-file class are one facade class to Java, each file's facade a
/// part of it, and [`crate::source_facade_parts`] lists them.
///
/// It holds only the file's top-level functions and properties, never its
/// classes, so an edit inside a class of the file leaves the facade equal and
/// Salsa backdates it (ADR-0862).
#[derive(Debug, PartialEq, Eq)]
pub struct SourceFacadeDecl {
    pub(super) file: FileId,
    /// Each top-level function and property with its index in the file's
    /// items, which is its member index, in ascending order.
    items: Box<[(u32, Item)]>,
    fqn: FqName,
}

impl SourceFacadeDecl {
    pub(super) fn new(file: FileId, tree: &ItemTree, fqn: FqName) -> Self {
        let items = tree
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item, Item::Function(_) | Item::Property(_)))
            .map(|(index, item)| (index as u32, item.clone()))
            .collect();
        Self { file, items, fqn }
    }

    /// The top-level function or property whose member index is `index`.
    pub(super) fn item(&self, index: u32) -> Option<&Item> {
        let at = self.items.binary_search_by_key(&index, |(i, _)| *i).ok()?;
        Some(&self.items[at].1)
    }
}

impl DeclProvider for SourceFacadeDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        self.fqn.clone()
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        DeclKind::Class
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::FINAL
    }

    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        Arc::from([])
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        let mut decls = Vec::new();
        for &(member_index, ref item) in self.items.iter() {
            match item {
                Item::Function(f) => decls.push(MemberDecl {
                    name: f.name.clone(),
                    kind: MemberDeclKind::Method {
                        params: facade_method_params(f),
                        receiver_type_index: f.receiver_type.as_ref().map(|_| 0),
                        is_default: false,
                    },
                    visibility: f.visibility,
                    modifiers: f.modifiers | Modifiers::STATIC,
                    annotations: f.annotations.clone(),
                    member_index,
                    source_location: Some(SourceLocation {
                        file: self.file,
                        ast_id: f.ast_id,
                    }),
                    setter_visibility: None,
                }),
                Item::Property(p) => decls.push(MemberDecl {
                    name: p.name.clone(),
                    kind: MemberDeclKind::Property {
                        is_var: p.is_var,
                        has_custom_getter: p.accessors.iter().any(|a| !a.setter && a.has_body),
                        has_custom_setter: p.accessors.iter().any(|a| a.setter && a.has_body),
                        has_delegate: p.has_delegate,
                        receiver_type_index: p.receiver_type.as_ref().map(|_| 0),
                    },
                    visibility: p.visibility,
                    modifiers: p.modifiers | Modifiers::STATIC,
                    annotations: p.annotations.clone(),
                    member_index,
                    source_location: Some(SourceLocation {
                        file: self.file,
                        ast_id: p.ast_id,
                    }),
                    setter_visibility: p.setter_visibility,
                }),
                _ => {}
            }
        }
        Arc::from(decls)
    }

    fn member_param_count(&self, _db: &dyn Db, member_index: u32) -> Option<usize> {
        match self.item(member_index)? {
            Item::Function(f) => Some(f.params.len() + usize::from(f.receiver_type.is_some())),
            _ => None,
        }
    }

    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        match self.item(member_index)? {
            Item::Function(f) => inline_param_kind(f, param_index),
            _ => None,
        }
    }

    fn member_declares_type_params(&self, _db: &dyn Db, member_index: u32) -> bool {
        match self.item(member_index) {
            Some(Item::Function(f)) => !f.type_params.is_empty(),
            Some(Item::Property(p)) => !p.type_params.is_empty(),
            _ => false,
        }
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }

    fn is_kotlin_file_facade(&self, _db: &dyn Db) -> bool {
        true
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[Annotation]> {
        Arc::from([])
    }

    fn member_kotlin_api_availability(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> KotlinApiAvailability {
        match self.item(member_index) {
            Some(Item::Function(f)) => source_api_availability(db, self.file, &f.annotations),
            Some(Item::Property(p)) => {
                source_property_api_availability(db, self.file, &p.annotations, &p.accessors)
            }
            _ => KotlinApiAvailability::ALWAYS,
        }
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }

    fn origin(&self) -> DeclOrigin {
        DeclOrigin::Source(self.file)
    }
}
