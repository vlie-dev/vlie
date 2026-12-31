// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-level library signatures. Java callers continue to read the JVM
//! descriptor, including continuation and bridge parameters.

use std::sync::Arc;

use vlie_salsa::{Db, FileId, TypeId};
use vlie_stubs::MemberKind;
use vlie_stubs::kotlin_model::{
    KotlinAnnotationValue, KotlinClassifier, KotlinMemberInfo, KotlinModality, KotlinProperty,
    KotlinPropertyRole, KotlinType, KotlinTypeParameter, KotlinTypeProjection, KotlinVariance,
};
use vlie_types::constant::{Constant, UnsignedType};

use crate::item_tree::{Name, Nullability, TypeRef, WildcardBound};

use super::bytecode_mapping::map_kotlin_variance;
use super::{SupertypeTypeArg, TypeDecl, TypeDeclKind, TypeParamDecl};

/// What Kotlin metadata declares a class-file member to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KotlinDeclaration {
    /// The name Kotlin code calls the member by.
    pub name: Name,
    /// Whether no subclass can override the member.
    pub is_final: bool,
    /// Whether the member has no implementation.
    pub is_abstract: bool,
}

/// How metadata reads a class-file member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KotlinMemberDeclaration {
    /// A function or property the class declares.
    Declared(KotlinDeclaration),
    /// An accessor, a `$default` bridge, a constructor or a member the
    /// compiler added.
    Generated,
}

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
                            nullable: vlie_types::Nullability::Unknown,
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
        .contains(vlie_stubs::kotlin_model::KotlinModifiers::CONST)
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

fn parameter(p: &KotlinTypeParameter) -> TypeParamDecl {
    TypeParamDecl {
        name: Name::new(p.name.clone()),
        bounds: p.upper_bounds.iter().map(declared).collect(),
        variance: map_kotlin_variance(p.variance),
        is_reified: p.reified,
        is_only_input_types: p
            .annotations
            .iter()
            .any(|a| a.class == "kotlin.internal.OnlyInputTypes"),
    }
}

fn argument(arg: &KotlinTypeProjection) -> TypeRef {
    let KotlinTypeProjection::Type { variance, ty } = arg else {
        return TypeRef::Wildcard { bound: None };
    };
    let ty = declared(ty);
    let kind = match variance {
        KotlinVariance::Invariant => return ty,
        KotlinVariance::In => WildcardBound::Super,
        KotlinVariance::Out => WildcardBound::Extends,
    };
    TypeRef::Wildcard {
        bound: Some((kind, Box::new(ty))),
    }
}

fn context_param_count(ty: &KotlinType) -> usize {
    ty.annotations
        .iter()
        .find(|ann| ann.class == "kotlin.ContextFunctionTypeParams")
        .and_then(|ann| {
            ann.arguments
                .iter()
                .find(|(name, _)| name == "count")
                .or_else(|| ann.arguments.first())
        })
        .and_then(|(_, val)| match val {
            KotlinAnnotationValue::Int(n) => usize::try_from(*n).ok(),
            _ => None,
        })
        .unwrap_or(0)
}

/// Converts a decoded Kotlin metadata type to its source-level declaration type.
pub fn declared(ty: &KotlinType) -> TypeRef {
    let nullable = if ty.flexible_upper_bound.is_some() {
        Nullability::Unknown
    } else if ty.nullable {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    let (qualifier, simple): (Box<[Name]>, &str) = match &ty.classifier {
        KotlinClassifier::TypeParameter { name, .. } => (Box::default(), name.as_str()),
        KotlinClassifier::Class(path) | KotlinClassifier::TypeAlias(path) => {
            let (pkg, class_part) = super::split_stub_fqn(path);
            let mut segments = super::binary_class_segments(class_part);
            let simple = segments.pop().unwrap_or(class_part);
            let qualifier: Box<[Name]> = pkg
                .split('.')
                .filter(|s| !s.is_empty())
                .chain(segments)
                .map(Name::new)
                .collect();
            (qualifier, simple)
        }
        KotlinClassifier::Unresolved => return TypeRef::Error,
    };
    if simple.is_empty() {
        return TypeRef::Error;
    }
    let mut qualifier_args = Vec::new();
    if ty.outer.is_some() {
        qualifier_args.resize_with(qualifier.len(), Box::default);
        let mut outer = ty.outer.as_deref();
        for slot in qualifier_args.iter_mut().rev() {
            let Some(parent) = outer else { break };
            *slot = parent.arguments.iter().map(argument).collect();
            outer = parent.outer.as_deref();
        }
    }
    if ty.is_function_type() {
        let mut values: Vec<_> = ty.function_arguments().into_iter().map(argument).collect();
        // There is one argument at least, the result.
        let result = values.pop().unwrap_or(TypeRef::Error);
        let ctx_count = context_param_count(ty).min(values.len());
        let context: Box<[TypeRef]> = values.drain(..ctx_count).collect();
        let mut values = values.into_iter();
        let receiver = if ty.is_extension_function_type() {
            values.next().map(Box::new)
        } else {
            None
        };
        return TypeRef::Function {
            context,
            receiver,
            params: values.collect(),
            ret: Box::new(result),
            suspend: ty.suspend || simple.starts_with("SuspendFunction"),
            nullable,
        };
    }
    let named = TypeRef::Named {
        qualifier,
        name: Name::new(simple),
        nullable,
        qualifier_args: qualifier_args.into_boxed_slice(),
        type_args: ty.arguments.iter().map(argument).collect(),
    };
    if ty.definitely_non_null {
        TypeRef::DefinitelyNonNull(Box::new(named))
    } else {
        named
    }
}

/// The Kotlin metadata type of the supertype its class file names `base`.
pub(super) fn declared_supertype<'a>(
    stub: &'a vlie_stubs::ClassStub,
    base: &str,
) -> Option<&'a KotlinType> {
    let platform = vlie_common::TargetPlatform::default();
    stub.kotlin_info.as_ref()?.supertypes.iter().find(|ty| {
        matches!(&ty.classifier, KotlinClassifier::Class(name)
                if name == base || super::jvm_mapped_name(name, platform) == base)
    })
}

/// The Kotlin-view signature of a supertype with its erased type arguments
/// restored from metadata. Returns `None` when the JVM signature already
/// names every argument. Keep the written JVM type where it has a shape of
/// its own, including its class names, variance bounds, and array rank.
pub(super) fn restore_erased_supertype(
    stub: &vlie_stubs::ClassStub,
    written: &vlie_stubs::TypeRef,
) -> Option<vlie_stubs::TypeRef> {
    let (vlie_stubs::TypeRef::Single(base) | vlie_stubs::TypeRef::Generic { base, .. }) = written
    else {
        return None;
    };
    restore_erased_type(written, declared_supertype(stub, base)?)
}

fn restore_erased_argument(
    written: &vlie_stubs::TypeArg,
    metadata: &KotlinTypeProjection,
) -> Option<vlie_stubs::TypeArg> {
    use vlie_stubs::TypeArg;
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
        TypeArg::Wildcard { bound: None } if !ty.is_raw => {
            Some(vlie_stubs::kotlin_metadata_stub_type_argument(metadata))
        }
        TypeArg::Wildcard { bound: None } => None,
    }
}

fn restore_erased_type(
    written: &vlie_stubs::TypeRef,
    metadata: &KotlinType,
) -> Option<vlie_stubs::TypeRef> {
    use vlie_stubs::{TypeArg, TypeRef};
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
                .map(vlie_stubs::kotlin_metadata_stub_type_argument)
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
pub(super) fn state_nullness<'db>(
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
    stated.stated(ty.nullable)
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
    let suspend = ty.suspend
        || ty
            .class_name()
            .is_some_and(|name| name.starts_with("kotlin.coroutines.SuspendFunction"));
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
    let mut values: Vec<SupertypeTypeArg<'db>> = unwrapped_jvm
        .into_iter()
        .zip(written_args)
        .map(|(arg, written)| state_nullness(db, arg, written))
        .collect();
    let ret = Arc::new(values.pop()?);
    let ctx_count = context_param_count(ty).min(values.len());
    let context: Vec<SupertypeTypeArg<'db>> = values.drain(..ctx_count).collect();
    let mut values = values.into_iter();
    let receiver = if ty.is_extension_function_type() {
        values.next().map(Arc::new)
    } else {
        None
    };
    let params: Arc<[SupertypeTypeArg<'db>]> = context.into_iter().chain(values).collect();
    Some(SupertypeTypeArg::Function {
        receiver,
        params,
        ret,
        suspend,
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

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use super::*;
    #[test]
    fn nested_supertype_arguments_restore_recursively_but_raw_java_types_remain_raw() {
        use vlie_stubs::{TypeArg, TypeRef};
        let invariant = |ty| KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty,
        };
        let mut list = KotlinType::class("kotlin.collections.List");
        list.arguments
            .push(invariant(KotlinType::class("kotlin.Nothing")));
        let mut map = KotlinType::class("kotlin.collections.Map");
        map.arguments = vec![
            invariant(KotlinType::class("kotlin.String")),
            invariant(list.clone()),
        ];
        let mut array = KotlinType::class("kotlin.Array");
        array.arguments.push(invariant(map));
        let raw_jvm_list = TypeRef::simple("java.util.List");
        let jvm_string = TypeArg::Type(TypeRef::simple("java.lang.String"));
        let jvm_map = TypeRef::generic(
            "java.util.Map",
            vec![
                jvm_string.clone(),
                TypeArg::Wildcard {
                    bound: Some(raw_jvm_list.clone()),
                },
            ],
        );
        let recovered_list = TypeRef::generic(
            "java.util.List",
            vec![TypeArg::Type(TypeRef::simple("kotlin.Nothing"))],
        );
        let recovered = TypeRef::generic(
            "java.util.Map",
            vec![
                jvm_string,
                TypeArg::Wildcard {
                    bound: Some(recovered_list.clone()),
                },
            ],
        );
        assert_eq!(
            restore_erased_type(&TypeRef::array(jvm_map, 1), &array),
            Some(TypeRef::array(recovered, 1)),
        );
        assert_eq!(restore_erased_type(&recovered_list, &list), None);
        list.is_raw = true;
        assert_eq!(restore_erased_type(&raw_jvm_list, &list), None);
        assert_eq!(
            restore_erased_argument(
                &TypeArg::Wildcard { bound: None },
                &KotlinTypeProjection::Star
            ),
            None,
        );
        let mut outer = KotlinType::class("p.Outer");
        outer
            .arguments
            .push(invariant(KotlinType::class("kotlin.Nothing")));
        let mut middle = KotlinType::class("p.Outer$Middle");
        middle.outer = Some(Box::new(outer));
        let mut inner = KotlinType::class("p.Outer$Middle$Inner");
        inner.outer = Some(Box::new(middle));
        let outer = TypeRef::generic(
            "p.Outer",
            vec![TypeArg::Type(TypeRef::simple("kotlin.Nothing"))],
        );
        let middle = TypeRef::inner("p.Outer$Middle", vec![], Some(outer));
        let expected = TypeRef::inner("p.Outer$Middle$Inner", vec![], Some(middle));
        assert_eq!(
            restore_erased_type(&TypeRef::simple("p.Outer$Middle$Inner"), &inner),
            Some(expected.clone()),
        );
        assert_eq!(vlie_stubs::kotlin_metadata_stub_type_ref(&inner), expected);
    }

    #[test]
    fn compiler_nested_supertype_arguments_differ_by_language_view() {
        let fixture = include_str!(
            "../../../../tests/diagnostics/kotlin/11-call-application/JupyterErasedSupertype_Use.kt"
        );
        let (_, classfile) = fixture
            .split_once("// ===== file: classfiles/binary/Bad.class =====\n")
            .expect("the compiler-produced nested erasure class");
        let hex: String = classfile
            .split("// ===== file:")
            .next()
            .expect("hexadecimal class file")
            .split_whitespace()
            .collect();
        let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
        assert!(
            remainder.is_empty(),
            "the fixture contains complete hexadecimal bytes"
        );
        let bytes: Vec<u8> = pairs
            .iter()
            .map(|pair| {
                u8::from_str_radix(std::str::from_utf8(pair).expect("hexadecimal"), 16)
                    .expect("byte")
            })
            .collect();
        let stub = vlie_stubs::parse_class_from_bytes(&bytes).expect("compiler class file");
        let mut fixture = TestDb::new();
        fixture.add_kotlin("package binary; open class NestedResult<T>");
        fixture.add_java("package java.util; public interface List<T> {}");
        fixture.seal_workspace();
        let db = fixture.db();
        let superclass = crate::resolve_type_id(db, "binary", "NestedResult").expect("superclass");
        let decl = Arc::new(TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: "binary/Bad.class".into(),
            },
        ));
        let kotlin = decl.supertype_type_args(db, superclass);
        let [
            SupertypeTypeArg::Stated {
                ty,
                nullable: false,
            },
        ] = kotlin.as_ref()
        else {
            panic!("a declared nested list: {kotlin:?}");
        };
        let SupertypeTypeArg::Concrete(_, args, _) = ty.as_ref() else {
            panic!("a concrete list: {ty:?}");
        };
        let [
            SupertypeTypeArg::Stated {
                ty,
                nullable: false,
            },
        ] = args.as_ref()
        else {
            panic!("the erased Nothing argument must be restored: {args:?}");
        };
        assert!(
            matches!(ty.as_ref(), SupertypeTypeArg::Concrete(base, _, _) if base.fqn_ref(db) == &FqName::from_segments("kotlin", &["Nothing"]))
        );
        let java = decl.with_jvm_view().supertype_type_args(db, superclass);
        let [SupertypeTypeArg::Stated { ty, .. }] = java.as_ref() else {
            panic!("the JVM nested list: {java:?}");
        };
        assert!(matches!(ty.as_ref(), SupertypeTypeArg::Concrete(_, args, _) if args.is_empty()));
    }

    #[test]
    fn lowered_suspend_metadata_recovers_result_and_omits_continuation() {
        let invariant = |ty| KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty,
        };
        let mut continuation = KotlinType::class("kotlin.coroutines.Continuation");
        continuation
            .arguments
            .push(invariant(KotlinType::class("kotlin.String")));
        let mut any = KotlinType::class("kotlin.Any");
        any.nullable = true;
        let mut function = KotlinType::class("kotlin.Function1");
        function.suspend = true;
        function.arguments = vec![invariant(continuation), invariant(any)];
        let TypeRef::Function {
            params,
            ret,
            suspend,
            ..
        } = declared(&function)
        else {
            panic!("function")
        };
        assert!(suspend);
        assert!(params.is_empty());
        assert_eq!(*ret, declared(&KotlinType::class("kotlin.String")));
    }

    #[test]
    fn nested_metadata_retains_nullable_arguments() {
        let mut list = KotlinType::class("kotlin.collections.List");
        let mut value = KotlinType::class("kotlin.String");
        value.nullable = true;
        list.arguments.push(KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty: value,
        });
        let TypeRef::Named { type_args, .. } = declared(&list) else {
            panic!("list")
        };
        assert!(matches!(
            type_args[0],
            TypeRef::Named {
                nullable: Nullability::Nullable,
                ..
            }
        ));
    }

    /// A `suspend` function type that gives another one, as kotlinc writes
    /// it, converts each level once: at two conversions a level, this depth
    /// would never end.
    #[test]
    fn a_nested_suspend_type_is_converted_once_per_level() {
        const DEPTH: usize = 64;
        let argument = |ty| KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty,
        };
        let mut ty = KotlinType::class("kotlin.Int");
        for _ in 0..DEPTH {
            let mut continuation = KotlinType::class("kotlin.coroutines.Continuation");
            continuation.arguments = vec![argument(ty)];
            ty = KotlinType::class("kotlin.Function1");
            ty.suspend = true;
            ty.arguments = vec![
                argument(continuation),
                argument(KotlinType::class("kotlin.Any")),
            ];
        }
        let mut declared = declared(&ty);
        for _ in 0..DEPTH {
            let TypeRef::Function {
                params,
                ret,
                suspend: true,
                ..
            } = declared
            else {
                panic!("a suspend function type: {declared:?}");
            };
            assert!(params.is_empty());
            declared = *ret;
        }
        assert!(matches!(declared, TypeRef::Named { name, .. } if name.as_str() == "Int"));
    }

    /// A class file writes `Supplier<List<String>>` for the Kotlin supertype
    /// `Supplier<List<String?>>`, and only the metadata has the `?`.
    #[test]
    fn metadata_states_the_nullness_a_class_file_leaves_out() {
        let db = TestDb::new();
        let db = db.db();
        let class = |package: &str, name: &str| {
            let fqn = FqName::new(package.into(), Box::new([name.into()]));
            TypeId::new(db, DeclOrigin::Bytecode, fqn)
        };
        let string = SupertypeTypeArg::Concrete(class("java.lang", "String"), Arc::from([]), None);
        let list = |argument| {
            SupertypeTypeArg::Concrete(class("java.util", "List"), Arc::from([argument]), None)
        };
        let invariant = |ty| KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty,
        };
        let mut nullable = KotlinType::class("kotlin.String");
        nullable.nullable = true;
        let mut written = KotlinType::class("kotlin.collections.List");
        written.arguments = vec![invariant(nullable.clone())];

        assert_eq!(
            state_nullness(db, list(string.clone()), &invariant(written)),
            list(string.clone().stated(true)).stated(false)
        );
        nullable.flexible_upper_bound = Some(Box::new(nullable.clone()));
        assert_eq!(
            state_nullness(db, string.clone(), &invariant(nullable)),
            string,
            "a platform type states no nullness"
        );
    }

    #[test]
    fn metadata_recovers_suspend_extension_function_in_supertype_argument() {
        let db = TestDb::new();
        let db = db.db();
        let class = |package: &str, name: &str| {
            let fqn = FqName::new(package.into(), Box::new([name.into()]));
            TypeId::new(db, DeclOrigin::Bytecode, fqn)
        };
        let box_arg = SupertypeTypeArg::Concrete(class("p", "Box"), Arc::from([]), None);
        let int_arg =
            SupertypeTypeArg::Concrete(class("java.lang", "Integer"), Arc::from([]), None);
        let str_arg = SupertypeTypeArg::Concrete(class("java.lang", "String"), Arc::from([]), None);
        let obj_arg = SupertypeTypeArg::Concrete(class("java.lang", "Object"), Arc::from([]), None);
        let cont_arg = SupertypeTypeArg::Concrete(
            class("kotlin.coroutines", "Continuation"),
            Arc::from([SupertypeTypeArg::Super(Arc::new(str_arg.clone()))]),
            None,
        );
        let jvm_fn = SupertypeTypeArg::Concrete(
            class("kotlin.jvm.functions", "Function3"),
            Arc::from([
                SupertypeTypeArg::Super(Arc::new(box_arg.clone())),
                SupertypeTypeArg::Super(Arc::new(int_arg.clone())),
                SupertypeTypeArg::Super(Arc::new(cont_arg)),
                SupertypeTypeArg::Extends(Arc::new(obj_arg)),
            ]),
            None,
        );

        let invariant = |ty| KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty,
        };
        let mut written = KotlinType::class("kotlin.Function2");
        written.suspend = true;
        written
            .annotations
            .push(vlie_stubs::kotlin_model::KotlinAnnotation {
                class: "kotlin.ExtensionFunctionType".into(),
                arguments: Vec::new(),
            });
        written.arguments = vec![
            invariant(KotlinType::class("p.Box")),
            invariant(KotlinType::class("kotlin.Int")),
            invariant(KotlinType::class("kotlin.String")),
        ];

        assert_eq!(
            state_nullness(db, jvm_fn, &invariant(written)),
            SupertypeTypeArg::Function {
                receiver: Some(Arc::new(box_arg.stated(false))),
                params: Arc::from([int_arg.stated(false)]),
                ret: Arc::new(str_arg.stated(false)),
                suspend: true,
            }
            .stated(false)
        );
    }
}
