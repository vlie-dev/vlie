// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations backing method- and constructor-owned type parameters, both
//! from source item trees and from class-file signatures.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use crate::declaration_resolver::TypeScope;
use vlie_item_tree::item_tree::{
    Annotation, FileHeader, Item, ItemTree, Modifiers, Name, Visibility,
};

use super::bytecode::BytecodeTypeDecl;
use super::source::SourceTypeDecl;
use super::source_supertypes::push_bound_ids;
use super::{
    BuildMembersToken, DeclKind, DeclProvider, ItemLoc, MemberDecl, SourceLocation, TypeDeclKind,
    TypeParamDecl,
};
use vlie_declaration_types::bytecode_mapping::stub_type_ref_to_def_type_ref;
use vlie_declaration_types::item_nav::class_member;

/// A function's own type parameters, as the declaration a
/// [`DeclOrigin::MethodTypeParams`] or [`DeclOrigin::TypeAliasTypeParams`]
/// owner resolves to.
///
/// Only the type-parameter queries answer anything: a function is not a type,
/// so it has no members, supertypes or kind of its own. What it does have is
/// declared bounds, and exposing them is the point — with no declaration
/// behind the owner, the subtype checker saw every type parameter of the
/// enclosing method as unbounded.
///
/// It holds only the function's own name and type parameters and the names
/// of its enclosing classes, never the file's tree, so an edit elsewhere in
/// the file leaves it equal and Salsa backdates it (ADR-0862).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodTypeParamsDecl {
    compilation: Option<crate::CompilationView>,
    file: FileId,
    /// The file's package and imports, which resolve a bound's type name.
    header: Arc<FileHeader>,
    /// The function's name, `<init>` for a constructor, and empty when the
    /// location names no function.
    name: SmolStr,
    pub(super) type_params: Box<[vlie_item_tree::TypeParam]>,
    /// The classes lexically enclosing the function, innermost first: its
    /// own class, then that class's ancestors. Empty for a top-level
    /// function.
    enclosing: Box<[FqName]>,
    origin: DeclOrigin,
}

impl MethodTypeParamsDecl {
    /// The type parameters declared at `loc` / `member_index` in `tree`:
    /// a function, property, method, constructor or type alias.
    pub(super) fn new(
        header: Arc<FileHeader>,
        tree: &ItemTree,
        loc: &ItemLoc,
        member_index: u32,
        origin: DeclOrigin,
    ) -> Self {
        let function = if loc.nesting.is_empty()
            && let Some(item) = tree.items.get(loc.top_level as usize)
            && matches!(
                item,
                Item::Function(_) | Item::Property(_) | Item::TypeAlias(_)
            ) {
            match item {
                Item::Function(f) => Some((&f.type_params, f.name.as_str())),
                Item::Property(p) => Some((&p.type_params, p.name.as_str())),
                Item::TypeAlias(alias) => Some((&alias.type_params, alias.name.as_str())),
                _ => None,
            }
        } else {
            class_member(tree, loc, member_index).and_then(|member| match member {
                vlie_item_tree::MemberItem::Method(m) => Some((&m.type_params, m.name.as_str())),
                vlie_item_tree::MemberItem::Constructor(c) => {
                    Some((&c.type_params, vlie_item_tree::CONSTRUCTOR_NAME))
                }
                vlie_item_tree::MemberItem::Property(p) => Some((&p.type_params, p.name.as_str())),
                vlie_item_tree::MemberItem::TypeAlias(alias) => {
                    Some((&alias.type_params, alias.name.as_str()))
                }
                _ => None,
            })
        };
        let (type_params, name) = function
            .map_or((Box::default(), SmolStr::default()), |(tps, n)| {
                (tps.clone(), SmolStr::new(n))
            });
        let enclosing = SourceTypeDecl::new(header.clone(), tree, loc.clone())
            .map(|class| {
                std::iter::once(class.fqn.clone())
                    .chain(
                        class
                            .enclosing
                            .iter()
                            .filter(|outer| !outer.fqn.class_path.is_empty())
                            .map(|outer| outer.fqn.clone()),
                    )
                    .collect()
            })
            .unwrap_or_default();
        Self {
            file: tree.file,
            compilation: None,
            header,
            name,
            type_params,
            enclosing,
            origin,
        }
    }

    /// The enclosing classes' identities, innermost first, for resolving a
    /// bound's type name.
    fn enclosing_type_ids<'db>(&self, db: &'db dyn Db) -> Vec<TypeId<'db>> {
        self.enclosing
            .iter()
            .map(|fqn| TypeId::new(db, DeclOrigin::Source(self.file), fqn.clone()))
            .collect()
    }
}

impl DeclProvider for MethodTypeParamsDecl {
    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        if self.compilation.as_ref() == Some(&compilation) {
            return None;
        }
        // Keep the method's lexical scope and identity when reading its bounds.
        Some(TypeDeclKind::MethodTypeParams(Self {
            compilation: Some(compilation),
            ..self.clone()
        }))
    }

    fn fqn(&self, _db: &dyn Db) -> FqName {
        let namespace = if matches!(self.origin, DeclOrigin::TypeAliasTypeParams { .. }) {
            "<type-alias-type-param>"
        } else {
            "<method-type-param>"
        };
        FqName::from_segments(namespace, &[self.name.as_str()])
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

    fn type_params(&self, db: &dyn Db) -> Arc<[TypeParamDecl]> {
        self.type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: Name::new(tp.name.as_str()),
                bounds: tp.bounds.iter().cloned().collect(),
                variance: vlie_item_tree::Variance::Invariant,
                is_reified: tp.is_reified,
                is_only_input_types: crate::has_only_input_types(
                    db,
                    Some(self.file),
                    &tp.annotations,
                ),
            })
            .collect::<Vec<_>>()
            .into()
    }

    fn type_param_annotations(&self, _db: &dyn Db, index: usize) -> Box<[Annotation]> {
        self.type_params
            .get(index)
            .map_or_else(|| Box::new([]) as Box<[_]>, |tp| tp.annotations.clone())
    }

    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.type_params.get(index) else {
            return Arc::from([]);
        };
        if tp.bounds.is_empty() {
            return Arc::from([]);
        }
        let enclosing = self.enclosing_type_ids(db);
        let own: Vec<&str> = self.type_params.iter().map(|p| p.name.as_str()).collect();
        let scope = TypeScope {
            own_parameters: &own,
            ..TypeScope::in_classes(db, self.file, &enclosing)
        };
        let mut ids: Vec<TypeId<'db>> = Vec::new();
        for type_ref in tp.bounds.iter() {
            push_bound_ids(db, scope, type_ref, &mut ids);
        }
        if let Some(comp) = &self.compilation {
            let view = crate::ClassViewKey::of_compilation_view(db, comp.clone());
            for tid in &mut ids {
                *tid = crate::canonical_in_view(db, view, *tid);
            }
        }
        Arc::from(ids)
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        Arc::from([])
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[Annotation]> {
        Arc::from([])
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }

    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }
}

/// A classfile method's own type parameters, as the declaration a
/// [`DeclOrigin::BytecodeMethodTypeParams`] owner resolves to — the bytecode
/// counterpart of [`MethodTypeParamsDecl`], reading the method's generic
/// signature from its class's stub.
#[derive(Debug, PartialEq, Eq)]
pub struct BytecodeMethodTypeParamsDecl {
    pub(super) class: BytecodeTypeDecl,
    pub(super) member_index: u32,
    pub(super) origin: DeclOrigin,
}

impl BytecodeMethodTypeParamsDecl {
    fn member(&self) -> Option<&vlie_binary_declarations::MemberStub> {
        self.class.stub.members.get(self.member_index as usize)
    }

    pub(super) fn stub_type_params(&self) -> &[vlie_binary_declarations::TypeParam] {
        self.member()
            .map_or(&[], |m| m.signature.type_params.as_slice())
    }
}

impl DeclProvider for BytecodeMethodTypeParamsDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        let name = self.member().map_or("", |m| m.name.as_str());
        FqName::from_segments("<method-type-param>", &[name])
    }

    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        if self.class.compilation.as_ref() == Some(&compilation) {
            return None;
        }
        Some(TypeDeclKind::BytecodeMethodTypeParams(
            BytecodeMethodTypeParamsDecl {
                class: BytecodeTypeDecl {
                    stub: Arc::clone(&self.class.stub),
                    origin: self.class.origin.clone(),
                    copy: self.class.copy.clone(),
                    compilation: Some(compilation),
                    java_view: self.class.java_view,
                },
                member_index: self.member_index,
                origin: self.origin.clone(),
            },
        ))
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
        let kotlin = self
            .member()
            .and_then(|m| match m.kotlin_info.as_ref()? {
                vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Function(f) => {
                    Some(f.type_parameters.as_slice())
                }
                vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Property(p) => {
                    Some(p.type_parameters.as_slice())
                }
                _ => None,
            })
            .unwrap_or_default();
        let kotlin_by_name: Option<
            FxHashMap<&str, &vlie_binary_declarations::KotlinTypeParameter>,
        > = (kotlin.len() > 8).then(|| {
            let mut map = FxHashMap::with_capacity_and_hasher(kotlin.len(), Default::default());
            for k in kotlin {
                map.entry(k.name.as_str()).or_insert(k);
            }
            map
        });
        self.stub_type_params()
            .iter()
            .map(|tp| {
                let km = match &kotlin_by_name {
                    Some(map) => map.get(tp.name.as_str()).copied(),
                    None => kotlin.iter().find(|k| k.name == tp.name),
                };
                TypeParamDecl {
                    name: Name::new(tp.name.as_str()),
                    bounds: tp
                        .bounds
                        .iter()
                        .map(stub_type_ref_to_def_type_ref)
                        .collect(),
                    variance: vlie_item_tree::Variance::Invariant,
                    is_reified: km.is_some_and(|k| k.reified),
                    is_only_input_types: km.is_some_and(|k| {
                        k.annotations
                            .iter()
                            .any(|a| a.class == "kotlin.internal.OnlyInputTypes")
                    }),
                }
            })
            .collect::<Vec<_>>()
            .into()
    }

    /// The declared bounds of the `index`-th method type parameter, resolved
    /// exactly as the declaring class resolves its own class type parameters'
    /// bounds: a bound naming a type variable resolves to no `TypeId` and is
    /// dropped.
    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.stub_type_params().get(index) else {
            return Arc::from([]);
        };
        if tp.bounds.is_empty() {
            return Arc::from([]);
        }
        tp.bounds
            .iter()
            .filter_map(|b| self.class.resolve_type_ref(db, b))
            .collect::<Vec<_>>()
            .into()
    }

    fn type_param_requires_identity(&self, _db: &dyn Db, index: usize) -> bool {
        self.class
            .stub
            .requires_identity
            .method_type_params
            .iter()
            .any(|&(member, tp)| member == self.member_index && usize::from(tp) == index)
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        Arc::from([])
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[Annotation]> {
        Arc::from([])
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }

    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }
}
