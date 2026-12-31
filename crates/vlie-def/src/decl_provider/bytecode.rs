// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode class-file declarations (`BytecodeTypeDecl`), nullability scope
//! resolution, and class-file supertype/member queries.

use std::sync::{Arc, OnceLock};

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use crate::item_tree::{Annotation, Modifiers, Name, Nullability, TypeRef, Visibility};

use super::bytecode_mapping::{
    decoded_annotations, kotlin_metadata_type_is_inlinable, map_kotlin_variance, map_stub_constant,
    map_stub_kind, map_stub_member, map_stub_modality, map_stub_visibility, named_type_ref,
    stated_nullability, stub_fqn_to_def_fqn, stub_type_is_primitive_or_void,
    stub_type_ref_shadowed, stub_type_ref_to_def_type_ref, stub_type_ref_to_def_type_ref_with,
    with_top_level_nullability,
};
use super::bytecode_supertypes::ScopeDefaults;
use super::kotlin_api::{self, KotlinApiAvailability};
use super::kotlin_types;
use super::types::synthetic_enum_entries_type_ref_for;
use super::{
    BuildMembersToken, CompanionFact, DeclKind, DeclProvider, InlineParamKind,
    JavaMemberNullabilityInfo, MemberDecl, SYNTHETIC_ENUM_ENTRIES_INDEX, SourceLocation,
    SupertypeTypeArg, TypeDeclKind, TypeParamDecl,
};

/// A library class declaration read from a JVM class file or `.kotlin_builtins`.
#[derive(Debug)]
pub struct BytecodeTypeDecl {
    /// Parsed class-file stub.
    pub stub: Arc<vlie_stubs::ClassStub>,
    /// Declaration origin (normally [`DeclOrigin::Bytecode`]).
    pub origin: DeclOrigin,
    /// The copy of the class `stub` was read from (ADR-0571).
    pub copy: vlie_stubs::ClassLocation,
    /// The compilation viewing this bytecode class, when read via
    /// `type_decl_in` / `type_decl_from` (BUG-1028).
    pub compilation: Option<crate::CompilationView>,
    /// Whether this declaration exposes the Java/JVM source member view.
    pub java_view: bool,
    /// Memoized nullability scope defaults composed from `module-info`,
    /// `package-info`, and enclosing outer classes in the same archive.
    /// Thread-safe via `OnceLock`: computed outside any lock before calling
    /// `OnceLock::set`, and tied to this immutable archive snapshot
    /// (`class_copy_decl` recreates the declaration if the archive changes).
    pub(super) scope_defaults: Arc<OnceLock<ScopeDefaults>>,
}

impl PartialEq for BytecodeTypeDecl {
    fn eq(&self, other: &Self) -> bool {
        self.stub == other.stub
            && self.origin == other.origin
            && self.copy == other.copy
            && self.compilation == other.compilation
            && self.java_view == other.java_view
    }
}

impl Eq for BytecodeTypeDecl {}

/// Collect sibling-parameter bound indices from bytecode `TypeParam` bounds.
pub(super) fn bytecode_type_param_bound_vars(
    type_params: &[vlie_stubs::TypeParam],
    index: usize,
) -> Arc<[u16]> {
    let Some(tp) = type_params.get(index) else {
        return Arc::from([]);
    };
    tp.bounds
        .iter()
        .filter_map(|bound| {
            let vlie_stubs::TypeRef::TypeVariable(name) = bound else {
                return None;
            };
            let pos = type_params.iter().position(|p| p.name == *name)?;
            u16::try_from(pos).ok()
        })
        .collect()
}

impl BytecodeTypeDecl {
    pub(super) fn new(
        stub: Arc<vlie_stubs::ClassStub>,
        origin: DeclOrigin,
        copy: vlie_stubs::ClassLocation,
    ) -> Self {
        Self {
            stub,
            origin,
            copy,
            compilation: None,
            java_view: false,
            scope_defaults: Arc::default(),
        }
    }

    pub(super) fn with_java_view(&self) -> Self {
        Self {
            stub: Arc::clone(&self.stub),
            origin: self.origin.clone(),
            copy: self.copy.clone(),
            compilation: self.compilation.clone(),
            java_view: true,
            scope_defaults: Arc::clone(&self.scope_defaults),
        }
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
            scope_defaults: Arc::clone(&self.scope_defaults),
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
        Some(
            self.stub
                .members
                .get(member_index as usize)?
                .signature
                .param_types
                .len(),
        )
    }

    fn member_declares_type_params(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub
            .members
            .get(member_index as usize)
            .is_some_and(|member| !member.signature.type_params.is_empty())
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        map_stub_kind(self.stub.kind, self.stub.kotlin_info.as_ref())
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        map_stub_visibility(self.stub.visibility)
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        let modifiers = map_stub_modality(self.stub.modality);
        // A Kotlin class file records `sealed` in its metadata, and lists
        // what it permits only when compiled for a JVM that reads the list.
        let kotlin_sealed =
            self.stub.kotlin_info.as_ref().is_some_and(|info| {
                info.modality == vlie_stubs::kotlin_model::KotlinModality::Sealed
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

    fn deprecation(&self, _db: &dyn Db) -> vlie_stubs::Deprecation {
        self.stub.deprecation
    }

    fn member_deprecation(&self, _db: &dyn Db, member_index: u32) -> vlie_stubs::Deprecation {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(vlie_stubs::Deprecation::None, |m| m.deprecation)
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

    fn preview_api(&self, _db: &dyn Db) -> vlie_stubs::PreviewApi {
        self.stub.preview
    }

    fn rejected_at(&self, _db: &dyn Db, versions: &vlie_common::TargetVersions) -> Option<SmolStr> {
        self.stub.rejected_at(versions)
    }

    fn read_notes(&self, _db: &dyn Db) -> Option<vlie_stubs::ReadNotes> {
        Some(self.stub.read_notes.clone())
    }

    fn member_preview_api(&self, _db: &dyn Db, member_index: u32) -> vlie_stubs::PreviewApi {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(vlie_stubs::PreviewApi::None, |m| m.preview)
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
        let params: Vec<TypeParamDecl> = self
            .stub
            .type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: Name::new(tp.name.as_str()),
                bounds: tp
                    .bounds
                    .iter()
                    .map(stub_type_ref_to_def_type_ref)
                    .collect(),
                variance: kotlin
                    .iter()
                    .find(|k| k.name == tp.name)
                    .map_or(crate::Variance::Invariant, |k| {
                        map_kotlin_variance(k.variance)
                    }),
                is_reified: false,
                is_only_input_types: kotlin.iter().find(|k| k.name == tp.name).is_some_and(|k| {
                    k.annotations
                        .iter()
                        .any(|a| a.class == "kotlin.internal.OnlyInputTypes")
                }),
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
        let ids: Vec<TypeId<'db>> = tp
            .bounds
            .iter()
            .filter_map(|b| self.resolve_type_ref(db, b))
            .collect();
        Arc::from(ids)
    }

    fn type_param_bound_vars(&self, _db: &dyn Db, index: usize) -> Arc<[u16]> {
        bytecode_type_param_bound_vars(&self.stub.type_params, index)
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
        let own_param_names: Vec<&str> = self
            .stub
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let Some(written) = self.supertype_ref(db, supertype) else {
            return Arc::from([]);
        };
        let metadata_projection = (!self.java_view)
            .then(|| self.restored_supertype(written))
            .flatten();
        let vlie_stubs::TypeRef::Generic { base, args, .. } =
            metadata_projection.as_ref().unwrap_or(written)
        else {
            return Arc::from([]);
        };
        let metadata = kotlin_types::declared_supertype(&self.stub, base);
        self.resolve_supertype_arguments(db, &own_param_names, args, metadata)
    }

    fn supertype_enclosing_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[Arc<[SupertypeTypeArg<'db>]>]> {
        let own_param_names: Vec<&str> = self
            .stub
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let Some(written) = self.supertype_ref(db, supertype) else {
            return Arc::from([]);
        };
        let metadata_projection = (!self.java_view)
            .then(|| self.restored_supertype(written))
            .flatten();
        let vlie_stubs::TypeRef::Generic { base, outer, .. } =
            metadata_projection.as_ref().unwrap_or(written)
        else {
            return Arc::from([]);
        };
        let mut metadata_outer =
            kotlin_types::declared_supertype(&self.stub, base).and_then(|ty| ty.outer.as_deref());
        std::iter::successors(outer.as_deref(), |level| match level {
            vlie_stubs::TypeRef::Generic { outer, .. } => outer.as_deref(),
            _ => None,
        })
        .map(|level| {
            let metadata = metadata_outer;
            metadata_outer = metadata.and_then(|ty| ty.outer.as_deref());
            match level {
                vlie_stubs::TypeRef::Generic { args, .. } => {
                    self.resolve_supertype_arguments(db, &own_param_names, args, metadata)
                }
                _ => Arc::from([]),
            }
        })
        .collect()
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
        use vlie_stubs::kotlin_model::KotlinMemberInfo;
        let Some(info) = self
            .stub
            .members
            .get(member_index as usize)
            .and_then(|m| m.kotlin_info.as_ref())
        else {
            return KotlinApiAvailability::ALWAYS;
        };
        match info {
            KotlinMemberInfo::Function(f) => {
                kotlin_api::binary_api_availability(&f.annotations, f.hidden_api_since)
            }
            KotlinMemberInfo::Constructor(c) => {
                kotlin_api::binary_api_availability(&c.annotations, c.hidden_api_since)
            }
            KotlinMemberInfo::Property(p) => kotlin_api::binary_property_api_availability(p),
            KotlinMemberInfo::PropertyPart { .. } | KotlinMemberInfo::DefaultBridge { .. } => {
                KotlinApiAvailability::ALWAYS
            }
        }
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }

    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }

    fn class_copy(&self) -> Option<vlie_stubs::ClassLocation> {
        Some(self.copy.clone())
    }

    /// The type's own nullability is the one the member states — from its
    /// Kotlin metadata or a nullability annotation — and the class default
    /// otherwise.
    fn member_type_ref(&self, db: &dyn Db, member_index: u32) -> Option<TypeRef> {
        if member_index == SYNTHETIC_ENUM_ENTRIES_INDEX && self.kind(db) == DeclKind::Enum {
            let owner_ty = named_type_ref(&self.stub.fqn, Box::new([]), Nullability::NotNull);
            return Some(synthetic_enum_entries_type_ref_for(owner_ty));
        }
        let member = self.stub.members.get(member_index as usize)?;
        if matches!(member.kind, vlie_stubs::MemberKind::EnumConstant) {
            // An enum constant is an instance of the declaring enum in
            // both source languages, including constants read from metadata.
            return Some(stub_type_ref_to_def_type_ref_with(
                &vlie_stubs::TypeRef::simple(self.stub.fqn.clone()),
                Nullability::NotNull,
            ));
        }
        let stub_type_ref = member.signature.return_type.as_ref()?;
        let ty = stub_type_ref_to_def_type_ref_with(stub_type_ref, self.default_nullability(db));
        Some(match stated_nullability(member.nullability) {
            Some(n) => with_top_level_nullability(ty, n),
            None => ty,
        })
    }

    /// The value has to match the field's type as javac's class reader
    /// checks it: an `Int` for `boolean`, `byte`, `short`, `char` and `int`,
    /// in that type's range, a `Long`, `Float` or `Double` for its own type,
    /// and a string for `String`. A mismatch, which javac rejects as a bad
    /// class file, gives no constant.
    fn member_constant(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<vlie_types::constant::Constant> {
        let member = self.stub.members.get(member_index as usize)?;
        if !matches!(member.kind, vlie_stubs::MemberKind::Field { .. }) {
            return None;
        }
        let (_, value) = self
            .stub
            .field_constants
            .iter()
            .find(|(name, _)| *name == member.name)?;
        let vlie_stubs::TypeRef::Single(ty) = member.signature.return_type.as_ref()? else {
            return None;
        };
        map_stub_constant(ty.as_str(), value)
    }

    fn member_throws(&self, _db: &dyn Db, member_index: u32) -> Option<Box<[TypeRef]>> {
        let member = self.stub.members.get(member_index as usize)?;
        Some(
            member
                .signature
                .throws
                .iter()
                .map(stub_type_ref_to_def_type_ref)
                .collect(),
        )
    }

    fn java_member_nullability_info(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> Option<JavaMemberNullabilityInfo> {
        if self.stub.kotlin_info.is_some() {
            return None;
        }
        let member = self.stub.members.get(member_index as usize)?;
        if matches!(member.kind, vlie_stubs::MemberKind::EnumConstant) {
            return None;
        }
        let defaults = self.effective_scope_defaults(db);
        Some(JavaMemberNullabilityInfo {
            class_default_fqn: defaults.class_default_annotation,
            params_default_fqn: defaults.params_default_annotation,
            member: member.nullability_annotation.clone(),
            params: member.param_nullability_annotations.clone(),
            return_is_primitive: member
                .signature
                .return_type
                .as_ref()
                .is_some_and(stub_type_is_primitive_or_void),
            params_are_primitive: member
                .signature
                .param_types
                .iter()
                .map(stub_type_is_primitive_or_void)
                .collect(),
        })
    }

    fn member_param_names(&self, member_index: u32) -> &[Option<SmolStr>] {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(&[], |member| &member.signature.param_names)
    }

    fn member_param_type_refs(&self, db: &dyn Db, member_index: u32) -> Box<[TypeRef]> {
        let Some(member) = self.stub.members.get(member_index as usize) else {
            return Box::new([]);
        };
        let nullable = self.default_nullability(db);
        member
            .signature
            .param_types
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let ty = stub_type_ref_to_def_type_ref_with(t, nullable);
                match member
                    .param_nullability
                    .get(i)
                    .and_then(|n| stated_nullability(*n))
                {
                    Some(n) => with_top_level_nullability(ty, n),
                    None => ty,
                }
            })
            .collect()
    }

    fn member_generic_signature(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<Box<[TypeParamDecl]>> {
        let member = self.stub.members.get(member_index as usize)?;
        if member.signature.type_params.is_empty() {
            return None;
        }
        let type_params: Box<[TypeParamDecl]> = member
            .signature
            .type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: Name::new(tp.name.as_str()),
                bounds: tp
                    .bounds
                    .iter()
                    .map(stub_type_ref_to_def_type_ref)
                    .collect(),
                variance: crate::item_tree::Variance::Invariant,
                is_reified: false,
                is_only_input_types: false,
            })
            .collect();
        Some(type_params)
    }

    fn member_is_kotlin_property(&self, _db: &dyn Db, member_index: u32) -> bool {
        use vlie_stubs::MemberKind;
        if self.stub.kotlin_info.is_none() {
            return false;
        }
        let Some(m) = self.stub.members.get(member_index as usize) else {
            return false;
        };
        match &m.kind {
            // A property decoded from `@Metadata` (REQ-9890).
            MemberKind::Property { .. } => true,
            // A field is a Kotlin property's when a decoded property names it
            // as its backing field, which is how by-name resolution reaching
            // the class file's own field learns it belongs to a property.
            MemberKind::Field { .. } => self.stub.members.iter().any(|other| {
                matches!(
                    &other.kind,
                    MemberKind::Property { backing_field: Some(field), .. } if *field == m.name
                )
            }),
            _ => false,
        }
    }

    fn member_is_kotlin_synthetic_or_property_part(&self, _db: &dyn Db, member_index: u32) -> bool {
        let Some(m) = self.stub.members.get(member_index as usize) else {
            return false;
        };
        match m.kotlin_info.as_ref() {
            Some(vlie_stubs::KotlinMemberInfo::PropertyPart { .. }) => true,
            Some(vlie_stubs::KotlinMemberInfo::Function(f)) => {
                f.member_kind == vlie_stubs::kotlin_model::KotlinMemberKind::Synthesized
            }
            _ => false,
        }
    }

    fn member_kotlin_param_shape(&self, _db: &dyn Db, member_index: u32) -> Option<(bool, usize)> {
        let func = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?
            .function()?;
        Some((func.receiver.is_some(), func.value_parameters.len()))
    }

    fn member_kotlin_value_params(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<Vec<vlie_stubs::KotlinValueParam>> {
        let info = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?;
        let parameters = match info {
            vlie_stubs::kotlin_model::KotlinMemberInfo::Function(function) => {
                &function.value_parameters
            }
            vlie_stubs::kotlin_model::KotlinMemberInfo::Constructor(constructor) => {
                &constructor.value_parameters
            }
            _ => return None,
        };
        Some(
            parameters
                .iter()
                .map(|param| vlie_stubs::KotlinValueParam {
                    name: param.name.clone(),
                    has_default: param.declares_default,
                    is_vararg: param.vararg_element_type.is_some(),
                })
                .collect(),
        )
    }

    fn member_contract(&self, _db: &dyn Db, member_index: u32) -> Arc<[crate::ContractEffect]> {
        let Some(contract) = self
            .stub
            .members
            .get(member_index as usize)
            .and_then(|m| m.kotlin_info.as_ref())
            .and_then(|info| match info {
                vlie_stubs::kotlin_model::KotlinMemberInfo::Function(function) => {
                    function.contract.as_ref()
                }
                vlie_stubs::kotlin_model::KotlinMemberInfo::Property(property) => {
                    property.getter_contract.as_ref()
                }
                _ => None,
            })
        else {
            return Arc::from([]);
        };
        crate::contracts::from_kotlin_contract(contract)
    }

    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        let func = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?
            .function()?;
        if !func.modifiers.contains(vlie_stubs::KotlinModifiers::INLINE) {
            return Some(InlineParamKind::NonInline);
        }
        let param = func.value_parameters.get(param_index)?;
        Some(if param.noinline {
            InlineParamKind::Noinline
        } else if !kotlin_metadata_type_is_inlinable(&param.ty) {
            InlineParamKind::NonInline
        } else if param.crossinline {
            InlineParamKind::Crossinline
        } else {
            InlineParamKind::Inline
        })
    }
}
