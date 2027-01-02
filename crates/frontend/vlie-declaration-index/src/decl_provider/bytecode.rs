// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode class-file declarations (`BytecodeTypeDecl`) and their
//! [`DeclProvider`] implementation.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use vlie_item_tree::item_tree::{Annotation, Modifiers, Name, TypeRef, Visibility};

use super::kotlin_api::{self, KotlinApiAvailability};
use super::{
    BuildMembersToken, CompanionFact, DeclKind, DeclProvider, InlineParamKind,
    JavaMemberNullabilityInfo, MemberDecl, SourceLocation, SupertypeTypeArg, TypeDeclKind,
    TypeParamDecl,
};
use vlie_declaration_types::bytecode_mapping::{
    binary_class_segments, decoded_annotations, map_kotlin_variance, map_stub_kind,
    map_stub_member, map_stub_modality, map_stub_visibility, split_stub_fqn, stub_fqn_to_def_fqn,
    stub_type_ref_to_def_type_ref, stub_type_ref_to_def_type_ref_with,
};

/// A library class declaration read from a JVM class file or `.kotlin_builtins`.
#[derive(Debug, PartialEq, Eq)]
pub struct BytecodeTypeDecl {
    /// Parsed class-file stub.
    pub stub: Arc<vlie_binary_declarations::ClassStub>,
    /// Declaration origin (normally [`DeclOrigin::Bytecode`]).
    pub origin: DeclOrigin,
    /// The copy of the class `stub` was read from (ADR-0571).
    pub copy: vlie_library_index::ClassLocation,
    /// The compilation viewing this bytecode class, when read via
    /// `type_decl_in` / `type_decl_from` (BUG-1028).
    pub compilation: Option<crate::CompilationView>,
    /// Whether this declaration exposes the Java/JVM source member view.
    pub java_view: bool,
}

/// Precompute sibling-parameter bound indices for every parameter in
/// `type_params` in `O(P + B)`, fast-returning empty when `type_params` is
/// empty or no parameter has a `TypeRef::TypeVariable` bound.
pub(super) fn bytecode_all_type_param_bound_vars(
    type_params: &[vlie_binary_declarations::TypeParam],
) -> Box<[Arc<[u16]>]> {
    if type_params.is_empty()
        || !type_params.iter().any(|tp| {
            tp.bounds
                .iter()
                .any(|b| matches!(b, vlie_binary_declarations::TypeRef::TypeVariable(_)))
        })
    {
        return Box::default();
    }
    let mut by_name: FxHashMap<&str, u16> =
        FxHashMap::with_capacity_and_hasher(type_params.len(), Default::default());
    for (pos, p) in type_params.iter().enumerate() {
        if let Ok(idx) = u16::try_from(pos) {
            #[cfg(feature = "test-utils")]
            super::record_bound_var_work();
            by_name.entry(p.name.as_str()).or_insert(idx);
        }
    }
    type_params
        .iter()
        .map(|tp| {
            let vars: Vec<u16> = tp
                .bounds
                .iter()
                .filter_map(|bound| {
                    let vlie_binary_declarations::TypeRef::TypeVariable(name) = bound else {
                        return None;
                    };
                    #[cfg(feature = "test-utils")]
                    super::record_bound_var_work();
                    by_name.get(name.as_str()).copied()
                })
                .collect();
            Arc::from(vars)
        })
        .collect()
}

impl BytecodeTypeDecl {
    pub(super) fn new(
        stub: Arc<vlie_binary_declarations::ClassStub>,
        origin: DeclOrigin,
        copy: vlie_library_index::ClassLocation,
    ) -> Self {
        Self {
            stub,
            origin,
            copy,
            compilation: None,
            java_view: false,
        }
    }

    pub(super) fn with_java_view(&self) -> Self {
        Self {
            stub: Arc::clone(&self.stub),
            origin: self.origin.clone(),
            copy: self.copy.clone(),
            compilation: self.compilation.clone(),
            java_view: true,
        }
    }

    /// The Kotlin-declared visibility of a compiled Kotlin class (`k = 1` or
    /// built-in/klib `k = 0`) when its metadata decoded cleanly. File facades
    /// and synthetic classes (`k = 2, 3, 4, 5`) carry no class-level visibility
    /// and keep `stub.visibility`.
    pub(super) fn kotlin_class_visibility(&self) -> Option<vlie_binary_declarations::Visibility> {
        let info = self.stub.kotlin_info.as_ref()?;
        if info.metadata_undecoded || info.is_file_facade || !matches!(info.container, 0 | 1) {
            return None;
        }
        Some(match info.visibility {
            vlie_binary_declarations::kotlin_model::KotlinVisibility::Public => {
                vlie_binary_declarations::Visibility::Public
            }
            vlie_binary_declarations::kotlin_model::KotlinVisibility::Internal => {
                vlie_binary_declarations::Visibility::Internal
            }
            vlie_binary_declarations::kotlin_model::KotlinVisibility::Protected => {
                vlie_binary_declarations::Visibility::Protected
            }
            vlie_binary_declarations::kotlin_model::KotlinVisibility::Private
            | vlie_binary_declarations::kotlin_model::KotlinVisibility::PrivateToThis
            | vlie_binary_declarations::kotlin_model::KotlinVisibility::Local => {
                vlie_binary_declarations::Visibility::Private
            }
        })
    }
}

impl DeclProvider for BytecodeTypeDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        stub_fqn_to_def_fqn(&self.stub.fqn)
    }

    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        if self.compilation.as_ref() == Some(&compilation) {
            return None;
        }
        Some(TypeDeclKind::Bytecode(BytecodeTypeDecl {
            stub: Arc::clone(&self.stub),
            origin: self.origin.clone(),
            copy: self.copy.clone(),
            compilation: Some(compilation),
            java_view: self.java_view,
        }))
    }

    fn references_workspace_type(&self, index: &crate::TypeIndex<'_>) -> bool {
        self.stub
            .superclass
            .iter()
            .chain(self.stub.interfaces.iter())
            .chain(self.stub.permitted_subclasses.iter())
            .chain(self.stub.type_params.iter().flat_map(|tp| tp.bounds.iter()))
            .any(|t| stub_type_ref_shadowed(t, index))
            || self
                .stub
                .superclass
                .iter()
                .chain(self.stub.interfaces.iter())
                .filter_map(|written| self.restored_supertype(written))
                .any(|ty| stub_type_ref_shadowed(&ty, index))
    }

    fn member_param_count(&self, _db: &dyn Db, member_index: u32) -> Option<usize> {
        self.member_param_count_impl(member_index)
    }

    fn member_declares_type_params(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.member_declares_type_params_impl(member_index)
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        map_stub_kind(self.stub.kind, self.stub.kotlin_info.as_ref())
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        let raw = if self.java_view {
            self.stub.visibility
        } else {
            self.kotlin_class_visibility()
                .unwrap_or(self.stub.visibility)
        };
        map_stub_visibility(raw)
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        let modifiers = map_stub_modality(self.stub.modality);
        // A Kotlin class file records `sealed` in its metadata, and lists
        // what it permits only when compiled for a JVM that reads the list.
        let kotlin_sealed = self.stub.kotlin_info.as_ref().is_some_and(|info| {
            info.modality == vlie_binary_declarations::kotlin_model::KotlinModality::Sealed
        });
        if self.stub.permitted_subclasses.is_empty() && !kotlin_sealed {
            modifiers
        } else {
            modifiers | Modifiers::SEALED
        }
    }

    fn is_inner_class(&self, _db: &dyn Db) -> bool {
        self.stub.is_inner
    }

    fn is_anonymous_class(&self, _db: &dyn Db) -> bool {
        self.stub.is_anonymous
    }

    fn is_value_based(&self, _db: &dyn Db) -> bool {
        self.stub.value_based
    }

    fn type_param_requires_identity(&self, _db: &dyn Db, index: usize) -> bool {
        self.stub
            .requires_identity
            .type_params
            .iter()
            .any(|&tp| usize::from(tp) == index)
    }

    fn member_param_requires_identity(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param: usize,
    ) -> bool {
        self.stub
            .requires_identity
            .params
            .iter()
            .any(|&(member, p)| member == member_index && usize::from(p) == param)
    }

    fn profile(&self, _db: &dyn Db) -> Option<u8> {
        self.stub.profile
    }

    fn is_documented(&self, _db: &dyn Db) -> bool {
        self.stub.documented
    }

    fn class_file_targets(&self, _db: &dyn Db) -> Option<Vec<SmolStr>> {
        self.stub.annotation_targets.clone()
    }

    fn class_file_annotations(&self, _db: &dyn Db) -> &[SmolStr] {
        &self.stub.class_annotations
    }

    fn deprecation(&self, _db: &dyn Db) -> vlie_binary_declarations::Deprecation {
        self.stub.deprecation
    }

    fn member_deprecation(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> vlie_binary_declarations::Deprecation {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(vlie_binary_declarations::Deprecation::None, |m| {
                m.deprecation
            })
    }

    fn member_safe_varargs(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub.safe_varargs_members.contains(&member_index)
    }

    fn member_polymorphic_signature(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub
            .members
            .get(member_index as usize)
            .is_some_and(|m| m.polymorphic_signature)
    }

    fn preview_api(&self, _db: &dyn Db) -> vlie_binary_declarations::PreviewApi {
        self.stub.preview
    }

    fn rejected_at(&self, _db: &dyn Db, versions: &vlie_core::TargetVersions) -> Option<SmolStr> {
        self.stub.rejected_at(versions)
    }

    fn read_notes(&self, _db: &dyn Db) -> Option<vlie_binary_declarations::ReadNotes> {
        Some(self.stub.read_notes.clone())
    }

    fn member_preview_api(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> vlie_binary_declarations::PreviewApi {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(vlie_binary_declarations::PreviewApi::None, |m| m.preview)
    }

    fn member_restricted(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub
            .members
            .get(member_index as usize)
            .is_some_and(|m| m.restricted)
    }

    /// A permitted class the classpath doesn't hold is left out, so a switch
    /// has one subtype fewer to cover; a source class that extends the type
    /// always resolves, so it is never missing from the list.
    fn record_component_type_refs(&self, db: &dyn Db) -> Option<Box<[TypeRef]>> {
        if self.stub.record_components.is_empty() {
            return None;
        }
        let nullable = self.default_nullability(db);
        Some(
            self.stub
                .record_components
                .iter()
                .map(|(_, t)| stub_type_ref_to_def_type_ref_with(t, nullable))
                .collect(),
        )
    }

    fn permitted_subtypes<'db>(&self, db: &'db dyn Db) -> Option<Arc<[TypeId<'db>]>> {
        if self.stub.permitted_subclasses.is_empty() {
            return None;
        }
        Some(
            self.stub
                .permitted_subclasses
                .iter()
                .filter_map(|t| self.resolve_type_ref(db, t))
                .collect(),
        )
    }

    /// A Kotlin class's type parameters keep the declaration-site variance
    /// its metadata states (`List<out E>`), which a JVM signature has no
    /// way to write.
    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        let kotlin = self
            .stub
            .kotlin_info
            .as_ref()
            .map(|ki| ki.type_parameters.as_slice())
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
        let params: Vec<TypeParamDecl> = self
            .stub
            .type_params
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
                    variance: km.map_or(vlie_item_tree::Variance::Invariant, |k| {
                        map_kotlin_variance(k.variance)
                    }),
                    is_reified: false,
                    is_only_input_types: km.is_some_and(|k| {
                        k.annotations
                            .iter()
                            .any(|a| a.class == "kotlin.internal.OnlyInputTypes")
                    }),
                }
            })
            .collect();
        Arc::from(params)
    }

    /// The declared bounds of the `index`-th class type parameter
    /// (`EnumSet<E extends Enum<E>>`'s `Enum`).
    ///
    /// A bound naming a *type variable* (`<T, U extends T>`) resolves to no
    /// `TypeId` and is dropped here, matching the source provider, which
    /// reports those separately through `type_param_bound_vars`.
    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.stub.type_params.get(index) else {
            return Arc::from([]);
        };
        if tp.bounds.is_empty() {
            return Arc::from([]);
        }
        let ids: Vec<TypeId<'db>> = tp
            .bounds
            .iter()
            .filter_map(|b| self.resolve_type_ref(db, b))
            .collect();
        Arc::from(ids)
    }

    fn superclass(&self) -> Option<TypeRef> {
        self.stub
            .superclass
            .as_ref()
            .map(stub_type_ref_to_def_type_ref)
    }

    fn interfaces(&self) -> Box<[TypeRef]> {
        self.stub
            .interfaces
            .iter()
            .map(stub_type_ref_to_def_type_ref)
            .collect()
    }

    fn supertype_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        self.resolve_supertype_type_args(db, supertype)
    }

    fn supertype_enclosing_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[Arc<[SupertypeTypeArg<'db>]>]> {
        self.resolve_supertype_enclosing_type_args(db, supertype)
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        let members: Vec<MemberDecl> = self
            .stub
            .members
            .iter()
            .enumerate()
            .filter(|(_, member)| !self.java_view || !member.kotlin_only)
            .map(|(i, ms)| map_stub_member(ms, i as u32))
            .collect();
        Arc::from(members)
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }

    fn companion_object_name(&self, _db: &dyn Db) -> Option<Name> {
        self.stub
            .kotlin_info
            .as_ref()?
            .companion_object_name
            .as_ref()
            .map(|n| Name::new(n.as_str()))
    }

    fn companion_fact(&self, db: &dyn Db) -> CompanionFact {
        // A class file javac cannot read says nothing about its members.
        if self.stub.unreadable.is_some() {
            return CompanionFact::Unknown;
        }
        match &self.stub.kotlin_info {
            // A readable class file with no `@Metadata` is a Java class,
            // which can never have a Kotlin companion object.
            None => CompanionFact::Absent,
            // Metadata that failed to decode lost the companion with the
            // rest of the class-level facts.
            Some(info) if info.metadata_undecoded => CompanionFact::Unknown,
            Some(_) => match self.companion_object_name(db) {
                Some(name) => CompanionFact::Declared(name),
                None => CompanionFact::Absent,
            },
        }
    }

    fn is_kotlin_file_facade(&self, _db: &dyn Db) -> bool {
        self.stub
            .kotlin_info
            .as_ref()
            .is_some_and(|ki| ki.is_file_facade)
    }

    fn is_kotlin_multifile_facade(&self, _db: &dyn Db) -> bool {
        self.stub
            .kotlin_info
            .as_ref()
            .is_some_and(|ki| ki.container == 4)
    }

    fn is_kotlin_class(&self, _db: &dyn Db) -> bool {
        self.stub.kotlin_info.is_some()
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[Annotation]> {
        self.stub.kotlin_info.as_ref().map_or_else(
            || Arc::from([]),
            |info| Arc::from(decoded_annotations(&info.annotations)),
        )
    }

    fn kotlin_api_availability(&self, _db: &dyn Db) -> KotlinApiAvailability {
        self.stub
            .kotlin_info
            .as_ref()
            .map_or(KotlinApiAvailability::ALWAYS, |info| {
                kotlin_api::binary_classifier_api_availability(
                    &info.annotations,
                    info.hidden_api_since,
                )
            })
    }

    fn member_kotlin_api_availability(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> KotlinApiAvailability {
        self.member_kotlin_api_availability_impl(member_index)
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }

    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }

    fn class_copy(&self) -> Option<vlie_library_index::ClassLocation> {
        Some(self.copy.clone())
    }

    fn member_type_ref(&self, db: &dyn Db, member_index: u32) -> Option<TypeRef> {
        self.member_type_ref_impl(db, member_index)
    }

    fn member_constant(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<vlie_type_model::constant::Constant> {
        self.member_constant_impl(member_index)
    }

    fn member_throws(&self, _db: &dyn Db, member_index: u32) -> Option<Box<[TypeRef]>> {
        self.member_throws_impl(member_index)
    }

    fn java_class_null_marked(&self, db: &dyn Db) -> bool {
        self.stub.kotlin_info.is_none() && self.nullability_scopes(db).null_marked
    }

    fn java_member_nullability_info(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> Option<JavaMemberNullabilityInfo> {
        self.java_member_nullability_info_impl(db, member_index)
    }

    fn member_param_names(&self, member_index: u32) -> &[Option<SmolStr>] {
        self.member_param_names_impl(member_index)
    }

    fn member_param_type_refs(&self, db: &dyn Db, member_index: u32) -> Box<[TypeRef]> {
        self.member_param_type_refs_impl(db, member_index)
    }

    fn member_generic_signature(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<Box<[TypeParamDecl]>> {
        self.member_generic_signature_impl(member_index)
    }

    fn member_is_kotlin_property(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.member_is_kotlin_property_impl(member_index)
    }

    fn member_is_kotlin_synthetic_or_property_part(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.member_is_kotlin_synthetic_or_property_part_impl(member_index)
    }

    fn member_kotlin_param_shape(&self, _db: &dyn Db, member_index: u32) -> Option<(bool, usize)> {
        self.member_kotlin_param_shape_impl(member_index)
    }

    fn member_kotlin_value_params(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<Vec<vlie_binary_declarations::KotlinValueParam>> {
        self.member_kotlin_value_params_impl(member_index)
    }

    fn member_contract(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Arc<[vlie_declaration_types::ContractEffect]> {
        self.member_contract_impl(member_index)
    }

    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        self.member_inline_param_kind_impl(member_index, param_index)
    }
}

fn stub_type_ref_shadowed(
    ty: &vlie_binary_declarations::TypeRef,
    index: &crate::TypeIndex<'_>,
) -> bool {
    match ty {
        vlie_binary_declarations::TypeRef::Single(fqn) => {
            let (pkg, simple) = split_stub_fqn(fqn);
            let segments = binary_class_segments(simple);
            let outer = segments.first().copied().unwrap_or(simple);
            !index.lookup(pkg, outer).is_empty()
        }
        vlie_binary_declarations::TypeRef::Generic { base, args, outer } => {
            let (pkg, simple) = split_stub_fqn(base);
            let segments = binary_class_segments(simple);
            let outer_name = segments.first().copied().unwrap_or(simple);
            !index.lookup(pkg, outer_name).is_empty()
                || outer
                    .as_deref()
                    .is_some_and(|o| stub_type_ref_shadowed(o, index))
                || args.iter().any(|arg| match arg {
                    vlie_binary_declarations::TypeArg::Type(t)
                    | vlie_binary_declarations::TypeArg::SuperWildcard { bound: t } => {
                        stub_type_ref_shadowed(t, index)
                    }
                    vlie_binary_declarations::TypeArg::Wildcard { bound: Some(t) } => {
                        stub_type_ref_shadowed(t, index)
                    }
                    vlie_binary_declarations::TypeArg::Wildcard { bound: None } => false,
                })
        }
        vlie_binary_declarations::TypeRef::Array { inner, .. } => {
            stub_type_ref_shadowed(inner, index)
        }
        vlie_binary_declarations::TypeRef::TypeVariable(_) => false,
    }
}
