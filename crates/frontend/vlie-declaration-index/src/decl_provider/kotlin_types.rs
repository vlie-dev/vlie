// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-level library signatures. Java callers continue to read the JVM
//! descriptor, including continuation and bridge parameters.

use std::sync::Arc;

use vlie_binary_declarations::MemberKind;
use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinMemberInfo, KotlinModality, KotlinProperty, KotlinPropertyRole,
    KotlinType, KotlinTypeProjection,
};
use vlie_salsa::{Db, FileId, TypeId};
use vlie_type_model::constant::{Constant, UnsignedType};

use vlie_item_tree::item_tree::{Name, TypeRef};

use super::{SupertypeTypeArg, TypeDecl, TypeDeclKind, TypeParamDecl};
use vlie_declaration_types::kotlin_types::{
    KotlinDeclaration, KotlinMemberDeclaration, declared, decode_function_type_parts,
    is_suspend_function_type, parameter,
};

impl TypeDecl {
    /// What the class's metadata declares the member at `index` to be;
    /// `None` for a member of a class without metadata.
    pub fn kotlin_declaration(&self, index: u32) -> Option<KotlinMemberDeclaration> {
        let (name, modality) = match self.kotlin_member(index) {
            Some(KotlinMemberInfo::Function(f)) => (f.name.as_str(), f.modality),
            Some(KotlinMemberInfo::Property(p)) => (p.name.as_str(), p.modality),
            Some(_) => return Some(KotlinMemberDeclaration::Generated),
            None => {
                return self
                    .kotlin_class_info()
                    .map(|_| KotlinMemberDeclaration::Generated);
            }
        };
        Some(KotlinMemberDeclaration::Declared(KotlinDeclaration {
            name: Name::new(name),
            is_final: modality == KotlinModality::Final,
            is_abstract: modality == KotlinModality::Abstract,
        }))
    }

    /// The extension receiver in the Kotlin signature, separate from value parameters.
    pub fn kotlin_receiver_type(&self, index: u32) -> Option<TypeRef> {
        let receiver = match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => &f.receiver,
            KotlinMemberInfo::Property(p) => &p.receiver,
            _ => return None,
        };
        receiver.as_ref().map(declared)
    }

    /// Context receiver and parameter types supplied by the calling scope.
    pub fn kotlin_context_parameter_types(&self, index: u32) -> Vec<TypeRef> {
        let Some(function) = self
            .kotlin_member(index)
            .and_then(|member| member.function())
        else {
            return Vec::new();
        };
        function
            .context_receivers
            .iter()
            .chain(function.context_parameters.iter().map(|param| &param.ty))
            .map(declared)
            .collect()
    }

    /// Kotlin return or property type before JVM erasure and suspend lowering.
    pub fn kotlin_return_type(&self, index: u32) -> Option<TypeRef> {
        match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => Some(declared(&f.return_type)),
            KotlinMemberInfo::Property(p) => Some(declared(&p.return_type)),
            _ => None,
        }
    }

    /// The constant a Kotlin reader sees at a compiled property or backing
    /// field, using metadata to recover the unsigned type erased by the JVM.
    pub fn kotlin_member_constant<'db>(
        &self,
        db: &'db dyn Db,
        from: FileId,
        owner: TypeId<'db>,
        index: u32,
    ) -> Option<Constant> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        let member = decl.stub.members.get(index as usize)?;
        match (&member.kind, member.kotlin_info.as_ref()) {
            (
                MemberKind::Property {
                    is_const: true,
                    backing_field,
                    ..
                },
                Some(KotlinMemberInfo::Property(property)),
            ) => {
                let value = if let Some(name) = backing_field {
                    let field = decl.stub.members.iter().position(|m| {
                        m.name == *name && matches!(m.kind, MemberKind::Field { .. })
                    })?;
                    self.member_constant(db, field as u32)?
                } else if let Some(facade) = self.multifile_facade_decl(db, from) {
                    // A multi-file part's public `const val` stores its static
                    // JVM field and ConstantValue on its multi-file facade.
                    let field = facade.kotlin_property_field(property)?;
                    facade.member_constant(db, field)?
                } else {
                    // A companion's const property stores its field on the
                    // enclosing JVM class.
                    let outer = crate::enclosing_class_type_id_in(
                        db,
                        crate::ClassViewKey::of_file(db, from),
                        owner,
                    )?;
                    let outer = crate::type_decl_from(db, from, outer);
                    if !self.is_companion_of(db, owner, &outer) {
                        return None;
                    }
                    let field = outer.kotlin_property_field(property)?;
                    outer.member_constant(db, field)?
                };
                kotlin_constant_value(property, value)
            }
            (
                MemberKind::Field { .. },
                Some(KotlinMemberInfo::PropertyPart {
                    property,
                    role: KotlinPropertyRole::BackingField,
                }),
            ) => {
                let property_index = decl.stub.members.iter().position(|m| {
                    m.name == *property && matches!(m.kind, MemberKind::Property { .. })
                })?;
                let KotlinMemberInfo::Property(property) =
                    self.kotlin_member(property_index as u32)?
                else {
                    return None;
                };
                kotlin_constant_value(property, self.member_constant(db, index)?)
            }
            (
                MemberKind::Field {
                    is_static: true, ..
                },
                _,
            ) => {
                let value = self.member_constant(db, index)?;
                let Some(companion) = self.companion_decl(db, from, owner) else {
                    return Some(value);
                };
                let property = companion.members(db).iter().find_map(|candidate| {
                    let property = companion
                        .kotlin_member(candidate.member_index)?
                        .property()?;
                    let field = property.jvm.field.as_ref()?;
                    (field.name == member.name && field.desc == member.jvm_descriptor)
                        .then_some(property)
                });
                match property {
                    Some(property) => kotlin_constant_value(property, value),
                    None => Some(value),
                }
            }
            _ => self.member_constant(db, index),
        }
    }

    /// The JVM field the property metadata names in this class.
    fn kotlin_property_field(&self, property: &KotlinProperty) -> Option<u32> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        let signature = property.jvm.field.as_ref()?;
        let index = decl.stub.members.iter().position(|member| {
            member.name == signature.name
                && member.jvm_descriptor == signature.desc
                && matches!(
                    member.kind,
                    MemberKind::Field {
                        is_static: true,
                        ..
                    }
                )
        })?;
        Some(index as u32)
    }

    /// A multifile const field on the facade and its metadata on a part must
    /// come from the same archive.
    fn is_multifile_part_of(&self, db: &dyn Db, facade: &TypeDecl) -> bool {
        let (TypeDeclKind::Bytecode(part), TypeDeclKind::Bytecode(facade_decl)) =
            (&self.kind, &facade.kind)
        else {
            return false;
        };
        part.copy.jar_index == facade_decl.copy.jar_index && facade.is_kotlin_multifile_facade(db)
    }

    /// A companion field and its metadata must come from the same archive.
    fn is_companion_of<'db>(&self, db: &'db dyn Db, owner: TypeId<'db>, outer: &TypeDecl) -> bool {
        let (TypeDeclKind::Bytecode(inner), TypeDeclKind::Bytecode(outer_decl)) =
            (&self.kind, &outer.kind)
        else {
            return false;
        };
        inner.copy.jar_index == outer_decl.copy.jar_index
            && self.kind(db) == super::DeclKind::CompanionObject
            && outer.companion_object_name(db).is_some_and(|name| {
                owner
                    .fqn(db)
                    .class_path
                    .last()
                    .is_some_and(|simple| simple.as_str() == name.as_str())
            })
    }

    /// The multi-file facade class holding this `k = 5` part's public `const`
    /// fields, verified to come from the same archive and reading view.
    fn multifile_facade_decl(&self, db: &dyn Db, from: FileId) -> Option<Arc<TypeDecl>> {
        let TypeDeclKind::Bytecode(part) = &self.kind else {
            return None;
        };
        let facade_fqn = part
            .stub
            .kotlin_info
            .as_ref()
            .filter(|info| info.container == 5)
            .and_then(|info| info.multifile_facade.as_deref())?;
        let (package, simple) = facade_fqn.rsplit_once('.').unwrap_or(("", facade_fqn));
        let view = crate::ClassViewKey::of_file(db, from);
        let facade_id = crate::classpath_type_id_from(db, from, package, simple)?;
        let facade = crate::type_decl_in(db, view, facade_id);
        self.is_multifile_part_of(db, &facade).then_some(facade)
    }

    fn companion_decl<'db>(
        &self,
        db: &'db dyn Db,
        from: FileId,
        owner: TypeId<'db>,
    ) -> Option<Arc<TypeDecl>> {
        let name = self.companion_object_name(db)?;
        let view = crate::ClassViewKey::of_file(db, from);
        let companion = crate::declared_nested_type_id_in(db, view, owner, name.as_str())?;
        let decl = crate::type_decl_from(db, from, companion);
        decl.is_companion_of(db, companion, self).then_some(decl)
    }

    /// The names of the parameters [`Self::kotlin_value_parameters`] types.
    pub fn kotlin_value_parameter_names(&self, index: u32) -> Option<Vec<String>> {
        let parameters = match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => &f.value_parameters,
            KotlinMemberInfo::Constructor(c) => &c.value_parameters,
            _ => return None,
        };
        Some(parameters.iter().map(|p| p.name.to_string()).collect())
    }

    /// The value parameters visible to Kotlin argument matching. The receiver
    /// and context parameters are supplied separately by the calling scope.
    pub fn kotlin_value_parameters(&self, index: u32) -> Option<Vec<TypeRef>> {
        let parameters = match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => &f.value_parameters,
            KotlinMemberInfo::Constructor(c) => &c.value_parameters,
            _ => return None,
        };
        Some(
            parameters
                .iter()
                .map(|p| {
                    if let Some(element) = &p.vararg_element_type {
                        TypeRef::Array {
                            nullable: vlie_type_model::Nullability::Unknown,
                            element: Box::new(declared(element)),
                        }
                    } else {
                        declared(&p.ty)
                    }
                })
                .collect(),
        )
    }

    /// Type parameters in the callable's Kotlin scope.
    pub fn kotlin_type_parameters(&self, index: u32) -> Option<Vec<TypeParamDecl>> {
        let parameters = match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => &f.type_parameters,
            KotlinMemberInfo::Property(p) => &p.type_parameters,
            _ => return None,
        };
        Some(parameters.iter().map(parameter).collect())
    }
}

/// Interpret the bits of a compiled const field using Kotlin's source type.
fn kotlin_constant_value(property: &KotlinProperty, value: Constant) -> Option<Constant> {
    if !property
        .modifiers
        .contains(vlie_binary_declarations::kotlin_model::KotlinModifiers::CONST)
    {
        return None;
    }
    let KotlinClassifier::Class(class) = &property.return_type.classifier else {
        return Some(value);
    };
    let Some(ty) = class
        .strip_prefix("kotlin.")
        .and_then(UnsignedType::from_kotlin_name)
    else {
        return Some(value);
    };
    let bits = match (ty, value) {
        (UnsignedType::Byte, Constant::Byte(value)) => u64::from(value as u8),
        (UnsignedType::Short, Constant::Short(value)) => u64::from(value as u16),
        (UnsignedType::Int, Constant::Int(value)) => u64::from(value as u32),
        (UnsignedType::Long, Constant::Long(value)) => value as u64,
        _ => return None,
    };
    Some(Constant::Unsigned(ty.from_bits(bits)))
}

/// The Kotlin metadata type of the supertype its class file names `base`.
pub fn declared_supertype<'a>(
    stub: &'a vlie_binary_declarations::ClassStub,
    base: &str,
) -> Option<&'a KotlinType> {
    let platform = vlie_core::TargetPlatform::default();
    let base_dotted: Option<String> = base.contains('$').then(|| base.replace('$', "."));
    let base_norm = base_dotted.as_deref().unwrap_or(base);
    stub.kotlin_info.as_ref()?.supertypes.iter().find(|ty| {
        let KotlinClassifier::Class(name) = &ty.classifier else {
            return false;
        };
        if name == base {
            return true;
        }
        if name.contains('$') {
            let dotted = name.replace('$', ".");
            let mapped = vlie_declaration_types::jvm_mapped_name(&dotted, platform);
            mapped != dotted && mapped == base_norm
        } else {
            vlie_declaration_types::jvm_mapped_name(name, platform) == base_norm
        }
    })
}

/// The Kotlin-view signature of a supertype with its erased type arguments
/// restored from metadata. Returns `None` when the JVM signature already
/// names every argument. Keep the written JVM type where it has a shape of
/// its own, including its class names, variance bounds, and array rank.
pub(super) fn restore_erased_supertype(
    stub: &vlie_binary_declarations::ClassStub,
    written: &vlie_binary_declarations::TypeRef,
) -> Option<vlie_binary_declarations::TypeRef> {
    let (vlie_binary_declarations::TypeRef::Single(base)
    | vlie_binary_declarations::TypeRef::Generic { base, .. }) = written
    else {
        return None;
    };
    restore_erased_type(written, declared_supertype(stub, base)?)
}

pub fn restore_erased_argument(
    written: &vlie_binary_declarations::TypeArg,
    metadata: &KotlinTypeProjection,
) -> Option<vlie_binary_declarations::TypeArg> {
    use vlie_binary_declarations::TypeArg;
    let KotlinTypeProjection::Type { ty, .. } = metadata else {
        return None;
    };
    match written {
        TypeArg::Type(reference) => restore_erased_type(reference, ty).map(TypeArg::Type),
        TypeArg::Wildcard { bound: Some(bound) } => {
            restore_erased_type(bound, ty).map(|bound| TypeArg::Wildcard { bound: Some(bound) })
        }
        TypeArg::SuperWildcard { bound } => {
            restore_erased_type(bound, ty).map(|bound| TypeArg::SuperWildcard { bound })
        }
        TypeArg::Wildcard { bound: None } if !ty.is_raw => Some(
            vlie_metadata_kotlin::kotlin_metadata_stub_type_argument(metadata),
        ),
        TypeArg::Wildcard { bound: None } => None,
    }
}

pub fn restore_erased_type(
    written: &vlie_binary_declarations::TypeRef,
    metadata: &KotlinType,
) -> Option<vlie_binary_declarations::TypeRef> {
    use vlie_binary_declarations::{TypeArg, TypeRef};
    // Kotlin metadata also represents raw Java types. Their missing
    // arguments are intentional and must stay raw in both views.
    if metadata.is_raw {
        return None;
    }
    if let TypeRef::Array { inner, dims } = written {
        let mut element = metadata;
        for _ in 0..*dims {
            if element.class_name() != Some("kotlin.Array") {
                return None;
            }
            let [KotlinTypeProjection::Type { ty, .. }] = element.arguments.as_slice() else {
                return None;
            };
            element = ty;
        }
        return restore_erased_type(inner, element).map(|inner| TypeRef::array(inner, *dims));
    }
    let (base, jvm_args, jvm_outer): (_, &[TypeArg], _) = match written {
        TypeRef::Single(base) => (base, &[], None),
        TypeRef::Generic { base, args, outer } => (base, args, outer.as_deref()),
        _ => return None,
    };
    let recovered_args = if jvm_args.is_empty() && !metadata.arguments.is_empty() {
        Some(
            metadata
                .arguments
                .iter()
                .map(vlie_metadata_kotlin::kotlin_metadata_stub_type_argument)
                .collect(),
        )
    } else if jvm_args.len() == metadata.arguments.len() {
        let mut recovered = None;
        for (index, (arg, metadata)) in jvm_args.iter().zip(&metadata.arguments).enumerate() {
            if let Some(arg) = restore_erased_argument(arg, metadata) {
                recovered.get_or_insert_with(|| jvm_args.to_vec())[index] = arg;
            }
        }
        recovered
    } else {
        None
    };
    let recovered_outer = metadata.outer.as_deref().and_then(|outer| match jvm_outer {
        Some(written) => restore_erased_type(written, outer),
        None => {
            let reference = TypeRef::simple(outer.class_name()?);
            restore_erased_type(&reference, outer)
        }
    });
    if recovered_args.is_none() && recovered_outer.is_none() {
        return None;
    }
    Some(TypeRef::inner(
        base.clone(),
        recovered_args.unwrap_or_else(|| jvm_args.to_vec()),
        recovered_outer.or_else(|| jvm_outer.cloned()),
    ))
}

/// `argument`, read from a class file's signature, with the nullness and
/// Kotlin function-type shape (`suspend`, `ExtensionFunctionType`) the
/// Kotlin type `written` states at every depth. A platform type states no
/// nullness.
pub fn state_nullness<'db>(
    db: &'db dyn Db,
    argument: SupertypeTypeArg<'db>,
    written: &KotlinTypeProjection,
) -> SupertypeTypeArg<'db> {
    let KotlinTypeProjection::Type { ty, .. } = written else {
        return argument;
    };
    state_type_nullness(db, argument, ty)
}

fn state_type_nullness<'db>(
    db: &'db dyn Db,
    argument: SupertypeTypeArg<'db>,
    ty: &KotlinType,
) -> SupertypeTypeArg<'db> {
    let stated = match argument {
        SupertypeTypeArg::Extends(bound) => {
            return SupertypeTypeArg::Extends(Arc::new(state_type_nullness(
                db,
                Arc::unwrap_or_clone(bound),
                ty,
            )));
        }
        SupertypeTypeArg::Super(bound) => {
            return SupertypeTypeArg::Super(Arc::new(state_type_nullness(
                db,
                Arc::unwrap_or_clone(bound),
                ty,
            )));
        }
        SupertypeTypeArg::Concrete(class, arguments, enclosing) => {
            let enclosing = match (enclosing, ty.outer.as_deref()) {
                (Some(enclosing), Some(written)) => Some(Arc::new(state_type_nullness(
                    db,
                    Arc::unwrap_or_clone(enclosing),
                    written,
                ))),
                (enclosing, _) => enclosing,
            };
            if ty.is_function_type()
                && let Some(function) = supertype_function_arg(db, &arguments, ty)
            {
                function
            } else if arguments.len() == ty.arguments.len() {
                let arguments = arguments
                    .iter()
                    .zip(&ty.arguments)
                    .map(|(argument, written)| state_nullness(db, argument.clone(), written))
                    .collect();
                SupertypeTypeArg::Concrete(class, arguments, enclosing)
            } else {
                SupertypeTypeArg::Concrete(class, arguments, enclosing)
            }
        }
        SupertypeTypeArg::Array(element) => match ty.arguments.as_slice() {
            [written] => SupertypeTypeArg::Array(Arc::new(state_nullness(
                db,
                Arc::unwrap_or_clone(element),
                written,
            ))),
            _ => SupertypeTypeArg::Array(element),
        },
        other => other,
    };
    if ty.flexible_upper_bound.is_some() {
        return stated;
    }
    if ty.definitely_non_null {
        return definitely_non_null(stated);
    }
    stated.stated(ty.nullable)
}

/// `argument` written as `T & Any`. A bare `T` takes its nullness from the
/// argument that replaces it, and this one doesn't hold `null` whatever that
/// argument is.
pub(super) fn definitely_non_null(argument: SupertypeTypeArg<'_>) -> SupertypeTypeArg<'_> {
    match argument {
        SupertypeTypeArg::OwnTypeParam(_) | SupertypeTypeArg::EnclosingTypeParam { .. } => {
            SupertypeTypeArg::Stated {
                nullable: false,
                ty: Arc::new(argument),
            }
        }
        other => other.stated(false),
    }
}

/// Lowers a JVM `kotlin.jvm.functions.FunctionN` supertype argument paired
/// with its `@kotlin.Metadata` function type into `SupertypeTypeArg::Function`,
/// unwrapping CPS `Continuation<? super R>` and `Object` tails for `suspend`
/// function types and keeping extension receivers separate from positional
/// parameters.
fn supertype_function_arg<'db>(
    db: &'db dyn Db,
    jvm_arguments: &[SupertypeTypeArg<'db>],
    ty: &KotlinType,
) -> Option<SupertypeTypeArg<'db>> {
    let suspend = is_suspend_function_type(ty);
    let written_args = ty.function_arguments();
    let unwrapped_jvm: Vec<SupertypeTypeArg<'db>> = if suspend
        && let [leading @ .., penultimate, _] = jvm_arguments
        && let SupertypeTypeArg::Concrete(cont, cont_args, _) = unwrap_variance(penultimate)
        && is_kotlin_continuation(db, *cont)
        && let Some(cont_ret) = cont_args.first()
    {
        leading
            .iter()
            .map(unwrap_variance)
            .chain(std::iter::once(unwrap_variance(cont_ret)))
            .cloned()
            .collect()
    } else {
        jvm_arguments.iter().map(unwrap_variance).cloned().collect()
    };
    if unwrapped_jvm.len() != written_args.len() || unwrapped_jvm.is_empty() {
        return None;
    }
    let values: Vec<SupertypeTypeArg<'db>> = unwrapped_jvm
        .into_iter()
        .zip(written_args)
        .map(|(arg, written)| state_nullness(db, arg, written))
        .collect();
    let decoded = decode_function_type_parts(ty, values)?;
    let params: Arc<[SupertypeTypeArg<'db>]> =
        decoded.context.into_iter().chain(decoded.params).collect();
    Some(SupertypeTypeArg::Function {
        receiver: decoded.receiver.map(Arc::new),
        params,
        ret: Arc::new(decoded.ret),
        suspend: decoded.suspend,
    })
}

fn unwrap_variance<'a, 'db>(arg: &'a SupertypeTypeArg<'db>) -> &'a SupertypeTypeArg<'db> {
    match arg {
        SupertypeTypeArg::Extends(inner) | SupertypeTypeArg::Super(inner) => inner,
        other => other,
    }
}

fn is_kotlin_continuation(db: &dyn Db, class: TypeId<'_>) -> bool {
    let fqn = class.fqn(db);
    fqn.package.as_str() == "kotlin.coroutines"
        && fqn.class_path.len() == 1
        && fqn.class_path[0].as_str() == "Continuation"
}
