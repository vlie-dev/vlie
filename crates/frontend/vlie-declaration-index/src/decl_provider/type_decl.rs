// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! [`TypeDecl`] wrapper over the closed `TypeDeclKind` enum, with indexed
//! member lookup and language-specific member views.

use std::sync::{Arc, OnceLock};

use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use crate::declaration_resolver::{DirectSupertypes, TypeScope, class_named};
use vlie_item_tree::item_tree::{
    FileHeader, ImportItem, Item, ItemTree, MemberItem, Modifiers, Name, Nullability, TypeRef,
};

use super::bytecode::BytecodeTypeDecl;
use super::kotlin_builtins::KotlinBuiltinDecl;
use super::member_index::{KotlinLookupName, MemberIndex, MembersNamed};
use super::method_type_params::{BytecodeMethodTypeParamsDecl, MethodTypeParamsDecl};
use super::schema::SchemaDecl;
use super::source::SourceTypeDecl;
use super::source_facade::SourceFacadeDecl;
use super::{
    BuildMembersToken, DeclKind, DeclProvider, ErrorDecl, ItemLoc, MemberDecl, MemberDeclKind,
    SYNTHETIC_ENUM_ENTRIES_INDEX, TypeParamDecl,
};
use vlie_declaration_types::bytecode_mapping::named_type_ref;

/// Cached sibling-type-parameter bound indices, indexed by parameter position.
type BoundVarsTable = Box<[Arc<[u16]>]>;

/// The declaration of a type, as `type_decl` returns it: one of a closed set
/// of kinds, with its members built once and indexed.
///
/// It compares by its contents, so Salsa backdates `type_decl` whenever a
/// re-run finds the same declaration, as it does for a class after an edit
/// to another class of its file (ADR-0862).
#[derive(Debug)]
pub struct TypeDecl {
    type_index: u32,
    pub(super) kind: TypeDeclKind,
    /// The members, built once: every kind builds them from its own data
    /// alone, reading no query, so keeping them here hides no dependency,
    /// and `type_decl` shares this value with every caller. A view of the
    /// same declaration for another compilation shares them.
    /// Thread-safe via `OnceLock`: initialized once from pure declaration data.
    members: Arc<OnceLock<MemberIndex>>,
    /// Cached sibling-type-parameter bound indices for every parameter of this
    /// declaration, indexed by parameter position. Built once in `O(P + B)`
    /// from pure declaration data and shared across compilation and JVM views.
    type_param_bound_vars: Arc<OnceLock<BoundVarsTable>>,
    /// A bytecode declaration's JVM member view, shared by Java readers.
    /// Thread-safe via `OnceLock`: initialized once from immutable stub data.
    jvm_view: OnceLock<Option<Arc<Self>>>,
}

/// Where a declaration comes from, one variant for each.
#[derive(Debug, PartialEq, Eq)]
pub enum TypeDeclKind {
    /// A class a source file declares.
    Source(SourceTypeDecl),
    /// A library class, read from its class file.
    Bytecode(BytecodeTypeDecl),
    /// A Kotlin builtin type, without a standard library.
    KotlinBuiltin(KotlinBuiltinDecl),
    /// The facade class of a Kotlin source file's top-level members.
    Facade(SourceFacadeDecl),
    /// A schema produced by a Kotlin compiler plugin within an expression.
    Schema(SchemaDecl),
    /// A type nothing declares.
    Error(ErrorDecl),
    /// A source method's own type parameters.
    MethodTypeParams(MethodTypeParamsDecl),
    /// A class-file method's own type parameters.
    BytecodeMethodTypeParams(BytecodeMethodTypeParamsDecl),
}

impl TypeDeclKind {
    fn provider(&self) -> &dyn DeclProvider {
        match self {
            Self::Source(decl) => decl,
            Self::Bytecode(decl) => decl,
            Self::KotlinBuiltin(decl) => decl,
            Self::Facade(decl) => decl,
            Self::Schema(decl) => decl,
            Self::Error(decl) => decl,
            Self::MethodTypeParams(decl) => decl,
            Self::BytecodeMethodTypeParams(decl) => decl,
        }
    }
}

/// Stamps [`Nullability::Nullable`] onto the top-level type reference,
/// unwrapping `DefinitelyNonNull` when a nullable use overrides a non-null bound.
fn make_nullable(mut ty: TypeRef) -> TypeRef {
    match ty.unannotated_mut() {
        TypeRef::Named { nullable, .. }
        | TypeRef::TypeVariable { nullable, .. }
        | TypeRef::Function { nullable, .. }
        | TypeRef::Array { nullable, .. } => {
            *nullable = Nullability::Nullable;
            ty
        }
        TypeRef::DefinitelyNonNull(inner) => {
            let inner = std::mem::replace(inner.as_mut(), TypeRef::Error);
            make_nullable(inner)
        }
        _ => ty,
    }
}

impl TypeDecl {
    /// The unboxed type of a Kotlin value class in the declared view.
    pub fn value_class_representation(&self, db: &dyn Db) -> Option<TypeRef> {
        match &self.kind {
            TypeDeclKind::Source(decl) if decl.class.modifiers.contains(Modifiers::VALUE) => {
                let MemberItem::Constructor(ctor) = decl.class.members.first()? else {
                    return None;
                };
                let [param] = ctor.params.as_ref() else {
                    return None;
                };
                let mut ty = param.type_ref.unannotated();
                let mut is_nullable = false;
                let mut parameters = decl.class.type_params.len();
                while let TypeRef::Named {
                    name,
                    qualifier,
                    type_args,
                    nullable,
                    ..
                } = ty
                {
                    is_nullable |= *nullable == Nullability::Nullable;
                    let effective = if is_nullable {
                        Nullability::Nullable
                    } else {
                        *nullable
                    };
                    if qualifier.is_empty()
                        && let Some(parameter) =
                            decl.class.type_params.iter().find(|p| p.name == *name)
                    {
                        parameters = parameters.checked_sub(1)?;
                        if let Some(bound) = parameter.bounds.first() {
                            ty = bound.unannotated();
                            continue;
                        }
                        return Some(named_type_ref(
                            "java.lang.Object",
                            Box::default(),
                            effective,
                        ));
                    }
                    // Resolve in the declaring scope, including imports that the
                    // caller cannot see. Preserve a named import on incomplete classpaths.
                    let resolved = class_named(
                        db,
                        TypeScope::in_classes(db, decl.file, &decl.enclosing_type_ids(db)),
                        ty,
                    )
                    .map(|id| id.fqn(db).display())
                    .or_else(|| {
                        decl.header.imports.iter().find_map(|i| {
                            let ImportItem::Named { path, alias } = i else {
                                return None;
                            };
                            (qualifier.is_empty() && alias.as_ref().or(path.last()) == Some(name))
                                .then(|| {
                                    path.iter().map(Name::as_str).collect::<Vec<_>>().join(".")
                                })
                        })
                    });
                    if let Some(path) = resolved {
                        return Some(named_type_ref(&path, type_args.clone(), effective));
                    }
                    break;
                }
                let result = ty.clone();
                Some(if is_nullable {
                    make_nullable(result)
                } else {
                    result
                })
            }
            TypeDeclKind::Bytecode(decl) => {
                let (_, ty) = decl.stub.kotlin_info.as_ref()?.value_class.as_ref()?;
                Some(vlie_declaration_types::kotlin_metadata_type_ref(ty))
            }
            _ => None,
        }
    }

    /// Whether this is a Kotlin value class, from source or a class file.
    pub fn is_kotlin_value_class(&self) -> bool {
        match &self.kind {
            TypeDeclKind::Source(decl) => decl.class.modifiers.is_value_class(),
            TypeDeclKind::Bytecode(decl) => decl
                .stub
                .kotlin_info
                .as_ref()
                .is_some_and(|info| info.value_class.is_some()),
            _ => false,
        }
    }

    /// Whether the JVM method or constructor has ACC_VARARGS.
    pub fn jvm_member_is_vararg(&self, index: u32) -> bool {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return false;
        };
        decl.stub.members.get(index as usize).is_some_and(|m| {
            matches!(
                m.kind,
                vlie_binary_declarations::MemberKind::Method {
                    is_vararg: true,
                    ..
                } | vlie_binary_declarations::MemberKind::Constructor { is_vararg: true }
            )
        })
    }

    /// The erased JVM descriptor of a member of a class file.
    pub fn jvm_member_descriptor(&self, index: u32) -> Option<&str> {
        let member = self.class_stub()?.members.get(index as usize)?;
        (!member.jvm_descriptor.is_empty()).then_some(member.jvm_descriptor.as_str())
    }

    /// What the class file of a compiled declaration says.
    pub fn class_stub(&self) -> Option<&vlie_binary_declarations::ClassStub> {
        match &self.kind {
            TypeDeclKind::Bytecode(decl) => Some(&decl.stub),
            _ => None,
        }
    }

    /// Number of names in the JVM PermittedSubclasses attribute, before
    /// resolution drops unreadable types.
    pub fn declared_permitted_subtype_count(&self) -> Option<usize> {
        Some(self.class_stub()?.permitted_subclasses.len())
    }

    /// Class-level Kotlin metadata for a compiled declaration.
    pub fn kotlin_class_info(&self) -> Option<&vlie_binary_declarations::KotlinClassInfo> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        decl.stub.kotlin_info.as_ref()
    }

    /// Direct sealed subclasses named by a Kotlin class file's metadata,
    /// resolved in this declaration's class view. Java's JVM permits attribute
    /// is independent of the Kotlin language-level sealed hierarchy.
    pub fn kotlin_sealed_subtypes<'db>(&self, db: &'db dyn Db) -> Option<Vec<TypeId<'db>>> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        let info = decl.stub.kotlin_info.as_ref()?;
        if info.metadata_undecoded
            || info.modality != vlie_binary_declarations::kotlin_model::KotlinModality::Sealed
        {
            return None;
        }
        Some(
            info.sealed_subclasses
                .iter()
                .filter_map(|name| {
                    decl.resolve_type_ref(
                        db,
                        &vlie_binary_declarations::TypeRef::simple(name.clone()),
                    )
                })
                .collect(),
        )
    }

    /// Complete Kotlin signature, including type annotations and contract effects.
    pub fn kotlin_member(
        &self,
        index: u32,
    ) -> Option<&vlie_binary_declarations::kotlin_model::KotlinMemberInfo> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        decl.stub.members.get(index as usize)?.kotlin_info.as_ref()
    }

    /// The typealiases a library facade's metadata declares.
    pub fn kotlin_type_aliases(&self) -> &[vlie_binary_declarations::KotlinTypeAlias] {
        match &self.kind {
            TypeDeclKind::Bytecode(decl) => decl
                .stub
                .kotlin_info
                .as_ref()
                .map_or(&[], |info| info.type_aliases.as_slice()),
            _ => &[],
        }
    }

    fn of(type_index: u32, kind: TypeDeclKind) -> Self {
        Self {
            type_index,
            kind,
            members: Arc::default(),
            type_param_bound_vars: Arc::default(),
            jvm_view: OnceLock::new(),
        }
    }

    /// The declaration of a schema whose applied type carries the column types.
    pub(crate) fn schema(
        fqn: FqName,
        location: vlie_salsa::SchemaLocation,
        columns: Arc<[SmolStr]>,
    ) -> Self {
        Self::of(
            0,
            TypeDeclKind::Schema(SchemaDecl::new(fqn, location, columns)),
        )
    }

    /// The declaration of a type that resolves to nothing: no name, no
    /// supertype and no member, at `type_index` of its file.
    pub fn error(type_index: u32) -> Self {
        Self::of(
            type_index,
            TypeDeclKind::Error(ErrorDecl {
                fqn: FqName::empty(),
                origin: DeclOrigin::Error,
            }),
        )
    }

    /// The declaration of the class `loc` names in `tree`, which `header`
    /// heads, or an error declaration when `loc` names no class.
    pub fn source(header: Arc<FileHeader>, tree: &ItemTree, loc: ItemLoc) -> Self {
        debug_assert_eq!(header.file, tree.file, "a header heads its own tree");
        let type_index = loc.top_level;
        match SourceTypeDecl::new(header, tree, loc) {
            Some(decl) => Self::of(type_index, TypeDeclKind::Source(decl)),
            None => Self::error(type_index),
        }
    }

    pub(crate) fn projected(header: Arc<FileHeader>, tree: &ItemTree, loc: ItemLoc) -> Self {
        let mut decl = Self::source(header, tree, loc);
        if let TypeDeclKind::Source(source) = &mut decl.kind {
            source.jvm_projection = true;
        }
        decl
    }

    /// The declaration of the library class `stub` describes, read from
    /// `copy` (ADR-0571).
    pub fn bytecode(
        stub: Arc<vlie_binary_declarations::ClassStub>,
        origin: DeclOrigin,
        copy: vlie_library_index::ClassLocation,
    ) -> Self {
        Self::of(
            0,
            TypeDeclKind::Bytecode(BytecodeTypeDecl::new(stub, origin, copy)),
        )
    }

    /// Read the Java member view of a bytecode class, which excludes
    /// declarations available only through Kotlin metadata.
    pub fn with_jvm_view(self: &Arc<Self>) -> Arc<Self> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return Arc::clone(self);
        };
        if decl.java_view || decl.stub.kotlin_info.is_none() {
            return Arc::clone(self);
        }
        self.jvm_view
            .get_or_init(|| {
                (decl.stub.members.iter().any(|member| member.kotlin_only)
                    || decl
                        .kotlin_class_visibility()
                        .is_some_and(|v| v != decl.stub.visibility)
                    || decl
                        .stub
                        .superclass
                        .iter()
                        .chain(decl.stub.interfaces.iter())
                        .any(|written| decl.restored_supertype(written).is_some()))
                .then(|| {
                    Arc::new(Self {
                        type_index: self.type_index,
                        kind: TypeDeclKind::Bytecode(decl.with_java_view()),
                        members: Arc::default(),
                        type_param_bound_vars: Arc::clone(&self.type_param_bound_vars),
                        jvm_view: OnceLock::new(),
                    })
                })
            })
            .as_ref()
            .map_or_else(|| Arc::clone(self), Arc::clone)
    }

    /// Returns a declaration scoped to `compilation`, sharing the
    /// already-cached `MemberIndex`, bound-var table, and `ClassStub` with
    /// zero stub duplication.
    pub fn with_compilation(self: &Arc<Self>, compilation: crate::CompilationView) -> Arc<Self> {
        match self.kind.provider().with_compilation(compilation) {
            Some(kind) => Arc::new(Self {
                type_index: self.type_index,
                kind,
                members: Arc::clone(&self.members),
                type_param_bound_vars: Arc::clone(&self.type_param_bound_vars),
                jvm_view: OnceLock::new(),
            }),
            None => Arc::clone(self),
        }
    }

    /// Keep a bytecode member's canonical identity as resolved in `view`,
    /// including the owner copies of a class with only one copy of its own.
    /// Its stub and content-only member caches remain shared.
    pub(crate) fn with_binary_view(
        self: &Arc<Self>,
        db: &dyn Db,
        view: crate::ClassViewKey<'_>,
    ) -> Arc<Self> {
        let class = match &self.kind {
            TypeDeclKind::Bytecode(class) => class,
            TypeDeclKind::BytecodeMethodTypeParams(method) => &method.class,
            _ => return Arc::clone(self),
        };
        if !class.stub.fqn.contains('$') {
            return Arc::clone(self);
        }
        let fqn = crate::canonical::binary_class_fqn(db, view, &class.stub, &class.copy.class_path);
        if class.reader_fqn.as_ref() == Some(&fqn) {
            return Arc::clone(self);
        }
        let class = BytecodeTypeDecl {
            reader_fqn: Some(fqn),
            ..class.clone()
        };
        let kind = match &self.kind {
            TypeDeclKind::BytecodeMethodTypeParams(method) => {
                TypeDeclKind::BytecodeMethodTypeParams(BytecodeMethodTypeParamsDecl {
                    class,
                    member_index: method.member_index,
                    origin: method.origin.clone(),
                })
            }
            _ => TypeDeclKind::Bytecode(class),
        };
        Arc::new(Self {
            type_index: self.type_index,
            kind,
            members: Arc::clone(&self.members),
            type_param_bound_vars: Arc::clone(&self.type_param_bound_vars),
            jvm_view: OnceLock::new(),
        })
    }

    /// The indices — within this declaration's own type-parameter list — of
    /// the bounds of the type parameter at `index` that name *another* type
    /// parameter of the same declaration (a Java `<T, U extends T>` or Kotlin
    /// `<T, U> where U : T`). These are transitive bounds: `U <: T`, so `U`
    /// inherits `T`'s bounds. Computed once per declaration in `O(P + B)` and
    /// cached on [`TypeDecl`].
    pub fn type_param_bound_vars(&self, _db: &dyn Db, index: usize) -> Arc<[u16]> {
        let all = self.type_param_bound_vars.get_or_init(|| match &self.kind {
            TypeDeclKind::Source(decl) => {
                super::source_supertypes::source_all_type_param_bound_vars(&decl.class.type_params)
            }
            TypeDeclKind::MethodTypeParams(decl) => {
                super::source_supertypes::source_all_type_param_bound_vars(&decl.type_params)
            }
            TypeDeclKind::Bytecode(decl) => {
                super::bytecode::bytecode_all_type_param_bound_vars(&decl.stub.type_params)
            }
            TypeDeclKind::BytecodeMethodTypeParams(decl) => {
                super::bytecode::bytecode_all_type_param_bound_vars(decl.stub_type_params())
            }
            TypeDeclKind::KotlinBuiltin(_)
            | TypeDeclKind::Facade(_)
            | TypeDeclKind::Schema(_)
            | TypeDeclKind::Error(_) => Box::default(),
        });
        all.get(index).cloned().unwrap_or_else(|| Arc::from([]))
    }

    /// Whether any type referenced by this bytecode declaration shares a name
    /// with a workspace source declaration in `index`.
    pub(crate) fn references_workspace_type(&self, index: &crate::TypeIndex<'_>) -> bool {
        self.kind.provider().references_workspace_type(index)
    }

    /// Whether `self` and `other`, two class-file copies of one library
    /// class, give a supertype walk the same inputs: the same kind, type
    /// parameters, superclass and interfaces with their type arguments,
    /// inner-class flag and nullability default. Any other pair of
    /// declarations is taken to differ.
    pub(crate) fn same_supertype_walk(&self, db: &dyn Db, other: &Self) -> bool {
        match (&self.kind, &other.kind) {
            (TypeDeclKind::Bytecode(a), TypeDeclKind::Bytecode(b)) => a.same_supertype_walk(db, b),
            _ => false,
        }
    }

    /// The type parameters of the function at `loc` / `member_index` — the
    /// declaration behind a `DeclOrigin::MethodTypeParams` owner.
    pub fn method_type_params(
        header: Arc<FileHeader>,
        tree: &ItemTree,
        loc: &ItemLoc,
        member_index: u32,
        origin: DeclOrigin,
    ) -> Self {
        let type_index = loc.top_level;
        Self::of(
            type_index,
            TypeDeclKind::MethodTypeParams(MethodTypeParamsDecl::new(
                header,
                tree,
                loc,
                member_index,
                origin,
            )),
        )
    }

    /// The type parameters of the classfile method at `member_index` of the
    /// class `stub` describes — the declaration behind a
    /// `DeclOrigin::BytecodeMethodTypeParams` owner. `copy` is the copy of
    /// the class that listed the method.
    pub fn bytecode_method_type_params(
        stub: Arc<vlie_binary_declarations::ClassStub>,
        copy: vlie_library_index::ClassLocation,
        member_index: u32,
        origin: DeclOrigin,
    ) -> Self {
        Self::of(
            0,
            TypeDeclKind::BytecodeMethodTypeParams(BytecodeMethodTypeParamsDecl {
                class: BytecodeTypeDecl::new(stub, DeclOrigin::Bytecode, copy),
                member_index,
                origin,
            }),
        )
    }

    /// The declaring class and its type parameters for a class-file method
    /// type-parameter owner, taken from the same class-file copy as the method.
    pub fn bytecode_method_class_type_params<'db>(
        &self,
        db: &'db dyn Db,
    ) -> Option<(TypeId<'db>, Arc<[TypeParamDecl]>)> {
        let TypeDeclKind::BytecodeMethodTypeParams(method) = &self.kind else {
            return None;
        };
        let class = TypeId::new(db, DeclOrigin::Bytecode, method.class.canonical_fqn(db));
        Some((class, method.class.type_params(db)))
    }

    /// The file facade class of a Kotlin source file (SPC-0600, REQ-9913):
    /// `fqn`, holding the file's top-level functions and properties.
    pub fn source_facade(file: FileId, tree: &ItemTree, fqn: FqName) -> Self {
        Self::of(
            u32::MAX,
            TypeDeclKind::Facade(SourceFacadeDecl::new(file, tree, fqn)),
        )
    }

    /// The declaration of a Kotlin builtin type (`Int`, `String`, …) that no
    /// library on the classpath declares.
    pub(crate) fn kotlin_builtin(decl: KotlinBuiltinDecl) -> Self {
        Self::of(0, TypeDeclKind::KotlinBuiltin(decl))
    }

    /// For a source-declared method (class member or top-level file-facade
    /// function) with a block body, return `(file, item_loc, member_index)`
    /// suitable for constructing a function body location.
    pub fn source_block_function_address(
        &self,
        member_index: u32,
    ) -> Option<(FileId, ItemLoc, u32)> {
        match &self.kind {
            TypeDeclKind::Source(source) => matches!(
                source.class.members.get(member_index as usize)?,
                MemberItem::Method(f) if f.has_body && !f.has_expression_body
            )
            .then(|| (source.file, source.item_loc.clone(), member_index)),
            TypeDeclKind::Facade(facade) => matches!(
                facade.item(member_index)?,
                Item::Function(f) if f.has_body && !f.has_expression_body
            )
            .then(|| (facade.file, ItemLoc::top_level(member_index), 0)),
            _ => None,
        }
    }

    /// Whether this declaration is a Kotlin source file facade holding
    /// top-level functions and properties.
    pub fn is_source_facade(&self) -> bool {
        matches!(self.kind, TypeDeclKind::Facade(_))
    }

    fn has_kotlin_synthetic_enum_entries(&self, db: &dyn Db, all: &[MemberDecl]) -> bool {
        if self.kind(db) != DeclKind::Enum {
            return false;
        }
        let is_java_enum = match &self.kind {
            TypeDeclKind::Source(source) => {
                db.lookup_file(source.file)
                    .is_some_and(|file| file.language(db) == vlie_core::Language::Java)
                    && !source.class.members.iter().any(|m| {
                        matches!(
                            m,
                            MemberItem::Nested(n)
                                if n.name.as_ref().is_some_and(|name| name.as_str() == "entries")
                        )
                    })
            }
            TypeDeclKind::Bytecode(bc) => {
                bc.stub.kotlin_info.is_none()
                    && !bc.stub.member_classes.iter().any(|name| name == "entries")
            }
            _ => false,
        };
        if !is_java_enum {
            return false;
        }
        !all.iter().any(|m| {
            m.name.as_str() == "entries"
                && matches!(
                    m.kind,
                    MemberDeclKind::Field { .. }
                        | MemberDeclKind::Property { .. }
                        | MemberDeclKind::EnumConstant
                )
        })
    }

    /// Legacy interface defaults and other JVM instance artifacts can have
    /// method bodies in a Kotlin class without a corresponding Kotlin declaration.
    /// A decoded class exposes its metadata declarations and its inherited Kotlin
    /// methods. Kotlin-only members are declarations even when their other
    /// metadata facts are missing. Static enum members and constructors have
    /// separate JVM conventions.
    fn undeclared_kotlin_instance_method(&self, index: u32) -> bool {
        let Some(stub) = self.class_stub() else {
            return false;
        };
        stub.kotlin_info
            .as_ref()
            .is_some_and(|info| !info.metadata_undecoded && !info.is_file_facade)
            && stub.members.get(index as usize).is_some_and(|member| {
                !member.kotlin_only
                    && member.kotlin_info.is_none()
                    && !stub.is_ambiguous_kotlin_function_member(index)
                    && matches!(
                        member.kind,
                        vlie_binary_declarations::MemberKind::Method {
                            is_static: false,
                            ..
                        }
                    )
            })
    }

    /// The logical name of a package member of a Kotlin facade. An ambiguous
    /// reconciliation leaves the structural overload visible as recovery.
    pub fn kotlin_package_member_name<'a>(&'a self, member: &'a MemberDecl) -> Option<&'a str> {
        let metadata_decoded = self
            .kotlin_class_info()
            .is_some_and(|info| !info.metadata_undecoded);
        match self.kotlin_member(member.member_index) {
            Some(vlie_binary_declarations::KotlinMemberInfo::Function(function)) => {
                Some(function.name.as_str())
            }
            Some(vlie_binary_declarations::KotlinMemberInfo::Property(property)) => {
                Some(property.name.as_str())
            }
            None if !metadata_decoded
                || self.class_stub().is_some_and(|stub| {
                    stub.is_ambiguous_kotlin_function_member(member.member_index)
                }) =>
            {
                Some(member.name.as_str())
            }
            _ => None,
        }
    }

    fn member_index(&self, db: &dyn Db) -> &MemberIndex {
        self.members.get_or_init(|| {
            let hide_kotlin_fields = self
                .kotlin_class_info()
                .is_some_and(|info| !info.metadata_undecoded)
                || matches!(self.kind, TypeDeclKind::KotlinBuiltin(_));
            let all = self
                .kind
                .provider()
                .build_members(db, BuildMembersToken::new());
            let add_kotlin_enum_entries = self.has_kotlin_synthetic_enum_entries(db, &all);
            MemberIndex::of(
                all,
                hide_kotlin_fields,
                add_kotlin_enum_entries,
                |index, jvm_name| match self.kotlin_member(index) {
                    Some(vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Function(f))
                        if f.name.as_str() != jvm_name.as_str() =>
                    {
                        KotlinLookupName::Renamed(f.name.as_str())
                    }
                    Some(vlie_binary_declarations::kotlin_model::KotlinMemberInfo::Property(p))
                        if p.name.as_str() != jvm_name.as_str() =>
                    {
                        KotlinLookupName::Renamed(p.name.as_str())
                    }
                    Some(
                        vlie_binary_declarations::kotlin_model::KotlinMemberInfo::PropertyPart {
                            ..
                        }
                        | vlie_binary_declarations::kotlin_model::KotlinMemberInfo::DefaultBridge {
                            ..
                        },
                    ) => KotlinLookupName::Hidden,
                    None if self.undeclared_kotlin_instance_method(index) => {
                        KotlinLookupName::Hidden
                    }
                    _ => KotlinLookupName::Same,
                },
                |index| match &self.kind {
                    TypeDeclKind::Bytecode(decl) => decl
                        .stub
                        .members
                        .get(index as usize)
                        .is_some_and(|member| member.kotlin_only),
                    _ => false,
                },
            )
        })
    }

    /// The direct supertypes of a declaration whose file's imports bind none
    /// of them: a class file and a modeled Kotlin builtin name each by its
    /// binary name, and a file facade or a method's type parameters have
    /// none. `None` for a source class and for no declaration.
    pub fn binary_supertypes<'db>(&self, db: &'db dyn Db) -> Option<DirectSupertypes<'db>> {
        match &self.kind {
            TypeDeclKind::Bytecode(decl) => Some(decl.supertypes(db)),
            TypeDeclKind::KotlinBuiltin(decl) => Some(decl.supertypes(db)),
            TypeDeclKind::Source(_) | TypeDeclKind::Error(_) => None,
            _ => Some(DirectSupertypes {
                complete: true,
                ..DirectSupertypes::default()
            }),
        }
    }

    /// The members, built once for this declaration.
    pub fn members(&self, db: &dyn Db) -> Arc<[MemberDecl]> {
        self.member_index(db).all.clone()
    }

    /// The member whose `member_index` is `member_index`, in one lookup.
    pub fn member(&self, db: &dyn Db, member_index: u32) -> Option<MemberDecl> {
        let index = self.member_index(db);
        if member_index == SYNTHETIC_ENUM_ENTRIES_INDEX {
            return index.kotlin_entries.first().cloned();
        }
        index
            .by_index
            .get(&member_index)
            .map(|&position| index.all[position as usize].clone())
    }

    /// The members named `name`, in one lookup.
    pub fn members_by_name(&self, db: &dyn Db, name: &Name) -> MembersNamed<'_> {
        let index = self.member_index(db);
        MembersNamed {
            all: &index.all,
            positions: index.by_name.get(name).map_or(&[], |p| p.as_slice()),
        }
    }

    /// The members code of `language` calls `name`.
    ///
    /// Matches `kotlinc`'s metadata-driven member lookup for compiled Kotlin
    /// classes (pinned by the `ClassFilePropertyJvmGetter*` diagnostic
    /// fixtures): Kotlin code calls a compiled Kotlin declaration by its
    /// metadata name — `plus` on a `kotlin.time.Duration` rather than
    /// `plus-LRDsOJo` — and never sees JVM-only property accessors or backing
    /// fields (`PropertyPart`), `$default` bridges (`DefaultBridge`), or
    /// JVM-only names of renamed functions (`@JvmName`, value-class mangling,
    /// internal `$module` suffixes). Legacy interface-default forwarding methods
    /// absent from decoded Kotlin metadata are inherited in the Kotlin view.
    /// On classes with decoded `@Metadata`, Kotlin also omits JVM `Field`
    /// entries, including companion backing fields, `Companion`, and
    /// `INSTANCE`. Java code sees the names and fields of the class file.
    pub fn members_named_in(
        &self,
        db: &dyn Db,
        language: vlie_core::Language,
        name: &Name,
    ) -> MembersNamed<'_> {
        let index = self.member_index(db);
        if language == vlie_core::Language::Java {
            return index.by_java_name.get(name).map_or_else(
                || self.members_by_name(db, name),
                |positions| MembersNamed {
                    all: &index.all,
                    positions,
                },
            );
        }
        if name.as_str() == "entries" && !index.kotlin_entries.is_empty() {
            return MembersNamed {
                all: &index.kotlin_entries,
                positions: &index.kotlin_entries_positions,
            };
        }
        match index.by_kotlin_name.get(name) {
            Some(positions) => MembersNamed {
                all: &index.all,
                positions: positions.as_slice(),
            },
            None => self.members_by_name(db, name),
        }
    }
}

impl PartialEq for TypeDecl {
    /// Salsa backdates on this comparison: when `type_decl` re-executes and the
    /// new value compares equal to the old, dependents keep their memos. It
    /// therefore compares everything a reader of the declaration can see, its
    /// kind's whole contents, and leaves out only the member cache, which those
    /// contents determine.
    fn eq(&self, other: &Self) -> bool {
        self.type_index == other.type_index && self.kind == other.kind
    }
}

impl Eq for TypeDecl {}

impl std::ops::Deref for TypeDecl {
    type Target = dyn DeclProvider;
    fn deref(&self) -> &Self::Target {
        self.kind.provider()
    }
}
