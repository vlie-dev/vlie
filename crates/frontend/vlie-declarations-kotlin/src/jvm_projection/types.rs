// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-to-JVM type projection: built-in mappings, primitives, arrays,
//! function types, wildcards, and value-class unboxing.

use smol_str::{SmolStr, format_smolstr};

use vlie_item_tree::item_tree::{Name, Nullability, PrimitiveType, TypeRef, WildcardBound};

use super::value_classes::Classifiers;
use super::wildcards::{
    Argument, MappingScope, WildcardPolicy, builtin_variance, effective_variance,
};

/// Where a type sits, which decides whether a Kotlin primitive is a JVM
/// primitive or its wrapper, and whether `Unit` is `void`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Position {
    /// A method's return type.
    Return,
    /// A field's or a parameter's type.
    Top,
    /// A type argument, a bound, a supertype or an array element, which the
    /// JVM holds only as a reference.
    Reference,
}

/// The number of parameters from which a function type is a `FunctionN`.
const BIG_ARITY: usize = 23;

/// Maps the types one Kotlin file writes to the JVM types kotlinc writes.
pub(super) struct TypeMapper<'a> {
    pub(super) classifiers: Classifiers<'a>,
}

/// A class with the type arguments a signature writes, and its declaration's
/// variances.
struct Application<'t> {
    package: &'t [&'t str],
    class: &'t str,
    args: &'t [TypeRef],
    variances: &'t [Option<WildcardBound>],
}

impl TypeMapper<'_> {
    /// The Kotlin built-in `ty` names, as a dotted name, when it names one.
    fn builtin(&self, ty: &TypeRef, scope: &MappingScope<'_>) -> Option<SmolStr> {
        let TypeRef::Named {
            qualifier, name, ..
        } = ty
        else {
            return None;
        };
        let default = match qualifier.as_ref() {
            [] => default_import(name.as_str()).map_or_else(
                || function_arity(name.as_str()).map(|_| format_smolstr!("kotlin.{name}")),
                |default| Some(SmolStr::new_static(default)),
            )?,
            // `Map.Entry`, as the default import of `Map` names it.
            [outer] if outer.as_str() != "kotlin" => {
                let nested = format_smolstr!("{}.{name}", default_import(outer.as_str())?);
                is_kotlin_name(&nested).then_some(nested)?
            }
            qualifier => {
                let mut dotted = String::new();
                for segment in qualifier {
                    dotted.push_str(segment.as_str());
                    dotted.push('.');
                }
                dotted.push_str(name.as_str());
                is_kotlin_name(&dotted).then(|| SmolStr::from(dotted))?
            }
        };
        self.classifiers
            .names_default(scope, ty, &default)
            .then_some(default)
    }

    fn is_builtin(&self, ty: &TypeRef, builtin: &str, scope: &MappingScope<'_>) -> bool {
        self.builtin(ty.unannotated(), scope).as_deref() == Some(builtin)
    }

    /// Whether the JVM holds `ty`, not nullable, as a primitive.
    fn is_primitive(&self, ty: &TypeRef, scope: &MappingScope<'_>) -> bool {
        self.builtin(ty.unannotated(), scope)
            .is_some_and(|builtin| kotlin_primitive(&builtin).is_some())
    }

    /// Whether the wildcard of `variance` over `ty` allows no type but `ty`.
    fn is_most_precise(
        &self,
        ty: &TypeRef,
        variance: WildcardBound,
        scope: &MappingScope<'_>,
    ) -> bool {
        let expanded = self.classifiers.expand_alias(scope, ty);
        let ty = expanded.as_ref().unwrap_or(ty).unannotated();
        if variance == WildcardBound::Super {
            return self.is_builtin(ty, "kotlin.Any", scope);
        }
        let TypeRef::Named { type_args, .. } = ty else {
            return false;
        };
        let (is_final, variances) = match self.builtin(ty, scope) {
            Some(builtin) => (
                kotlin_primitive(&builtin).is_some()
                    || primitive_array(&builtin).is_some()
                    || matches!(
                        builtin.as_str(),
                        "kotlin.String" | "kotlin.Unit" | "kotlin.Nothing" | "kotlin.Array"
                    ),
                Box::default(),
            ),
            None => (
                self.classifiers.is_final_class(scope, ty),
                self.classifiers.type_param_variances(scope, ty),
            ),
        };
        is_final
            && type_args.iter().enumerate().all(|(index, arg)| {
                let Some(arg) = Argument::of(arg) else {
                    return false;
                };
                let declared = variances.get(index).copied().flatten();
                effective_variance(declared, arg.projection)
                    .is_none_or(|variance| self.is_most_precise(arg.ty, variance, scope))
            })
    }

    /// The continuation a `suspend` function or function type with the result
    /// `result` takes.
    pub(super) fn continuation(
        &self,
        result: &TypeRef,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        let continuation = Application {
            package: &["kotlin", "coroutines"],
            class: "Continuation",
            args: std::slice::from_ref(result),
            variances: &[Some(WildcardBound::Super)],
        };
        self.application(&continuation, policy, scope)
    }

    /// The class `of` with its arguments mapped. An argument that is no type
    /// of Java's leaves the class raw: `List<Nothing>` is a `List`.
    fn application(
        &self,
        of: &Application<'_>,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        let args = self.arguments(of.args, of.variances, policy, scope);
        java_named(of.package, of.class, args, Nullability::NotNull)
    }

    fn arguments(
        &self,
        args: &[TypeRef],
        variances: &[Option<WildcardBound>],
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> Box<[TypeRef]> {
        args.iter()
            .enumerate()
            .map(|(index, arg)| {
                let variance = variances.get(index).copied().flatten();
                self.argument(arg, variance, policy, scope)
            })
            .collect::<Option<Box<[TypeRef]>>>()
            .unwrap_or_default()
    }

    /// The type argument `arg` of a parameter declared with `variance`, or
    /// `None` where it leaves its class raw.
    fn argument(
        &self,
        arg: &TypeRef,
        variance: Option<WildcardBound>,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> Option<TypeRef> {
        let Some(arg) = Argument::of(arg) else {
            return Some(TypeRef::Wildcard { bound: None });
        };
        let expanded = self.classifiers.expand_alias(scope, arg.ty);
        let ty = expanded.as_ref().unwrap_or(arg.ty);
        if self.is_builtin(ty, "kotlin.Nothing", scope) {
            let nullable = matches!(
                ty.unannotated(),
                TypeRef::Named {
                    nullable: Nullability::Nullable,
                    ..
                }
            );
            // Every type accepts nothing, so a consumer of it is a `?`.
            return (!nullable && variance == Some(WildcardBound::Super))
                .then_some(TypeRef::Wildcard { bound: None });
        }
        let (bound, inside) = arg.wildcard(policy, variance, |variance| {
            self.is_most_precise(ty, variance, scope)
        });
        let mapped = self.map(ty, Position::Reference, inside, scope);
        Some(match bound {
            Some(bound) => TypeRef::Wildcard {
                bound: Some((bound, Box::new(mapped))),
            },
            None => mapped,
        })
    }

    pub(super) fn map(
        &self,
        t: &TypeRef,
        position: Position,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        if let TypeRef::Annotated {
            annotations, inner, ..
        } = t
        {
            let policy = WildcardPolicy::written(annotations).unwrap_or(policy);
            return self.map(inner, position, policy, scope);
        }
        let expanded = self.classifiers.expand_alias(scope, t);
        let t = expanded.as_ref().unwrap_or(t);
        if position == Position::Reference {
            return self.boxed(t, position, policy, scope);
        }
        let is_primitive = |ty: &TypeRef| self.is_primitive(ty, scope);
        let Some(unboxed) = self.classifiers.unbox(scope, t, &is_primitive) else {
            return self.boxed(t, position, policy, scope);
        };
        // kotlinc maps what a class without type parameters wraps as it maps
        // a bound, whatever the use's position.
        let generic = matches!(t, TypeRef::Named { type_args, .. } if !type_args.is_empty());
        let policy = if generic {
            policy
        } else {
            WildcardPolicy::Always
        };
        self.boxed(unboxed.unannotated(), Position::Top, policy, scope)
    }

    /// [`TypeMapper::map`] for a type that names no typealias and, in the
    /// position of a value, no unboxed value class.
    fn boxed(
        &self,
        t: &TypeRef,
        position: Position,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        match t {
            TypeRef::Named { .. } => self.named(t, position, policy, scope),
            TypeRef::DefinitelyNonNull(inner) => self.map(inner, position, policy, scope),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                nullable,
            } => {
                let params: Vec<&TypeRef> = context
                    .iter()
                    .chain(receiver.as_deref())
                    .chain(params.iter())
                    .collect();
                self.function(&params, ret, *suspend, policy, scope)
                    .or_nullable(*nullable)
            }
            // The other forms are Java's or a class file's.
            other => other.clone(),
        }
    }

    /// The `kotlin.jvm.functions` interface of a function type.
    fn function(
        &self,
        params: &[&TypeRef],
        ret: &TypeRef,
        suspend: bool,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        let arity = params.len() + usize::from(suspend);
        let any = named(&["kotlin"], "Any", Box::default());
        // A `suspend` type's own result is an `Any?`, which stands for the
        // result or for the marker of a suspension.
        let result = if suspend { &any } else { ret };
        let result = self.argument(result, Some(WildcardBound::Extends), policy, scope);
        let class;
        let args = if arity >= BIG_ARITY {
            class = SmolStr::new_static("FunctionN");
            result.map(|result| Box::from([result]))
        } else {
            class = format_smolstr!("Function{arity}");
            params
                .iter()
                .map(|param| self.argument(param, Some(WildcardBound::Super), policy, scope))
                .chain(suspend.then(|| self.continuation_argument(ret, policy, scope)))
                .chain([result])
                .collect::<Option<Box<[TypeRef]>>>()
        };
        java_named(
            &["kotlin", "jvm", "functions"],
            &class,
            args.unwrap_or_default(),
            Nullability::NotNull,
        )
    }

    /// The continuation of `result` as the argument a `suspend` function type
    /// takes it for.
    fn continuation_argument(
        &self,
        result: &TypeRef,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> Option<TypeRef> {
        let (bound, inside) =
            Argument::plain(result).wildcard(policy, Some(WildcardBound::Super), |_| false);
        let continuation = self.continuation(result, inside, scope);
        Some(match bound {
            Some(bound) => TypeRef::Wildcard {
                bound: Some((bound, Box::new(continuation))),
            },
            None => continuation,
        })
    }

    fn named(
        &self,
        t: &TypeRef,
        position: Position,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable,
        } = t
        else {
            return t.clone();
        };
        if qualifier.is_empty() && type_args.is_empty() && scope.type_param(name).is_some() {
            return t.clone();
        }
        let Some(kotlin) = self.builtin(t, scope) else {
            if let Some(result) = self.reflected_function(t, scope) {
                let function = Application {
                    package: &["kotlin", "reflect"],
                    class: "KFunction",
                    args: std::slice::from_ref(result),
                    variances: &[Some(WildcardBound::Extends)],
                };
                return self
                    .application(&function, policy, scope)
                    .or_nullable(*nullable);
            }
            let variances = if type_args.is_empty() {
                Box::default()
            } else {
                self.classifiers.type_param_variances(scope, t)
            };
            return TypeRef::Named {
                qualifier: qualifier.clone(),
                name: name.clone(),
                type_args: self.arguments(type_args, &variances, policy, scope),
                qualifier_args: qualifier_args
                    .iter()
                    .map(|args| self.arguments(args, &[], policy, scope))
                    .collect(),
                nullable: *nullable,
            };
        };
        if let Some(primitive) = kotlin_primitive(&kotlin) {
            return if position != Position::Reference && *nullable != Nullability::Nullable {
                TypeRef::Primitive(primitive)
            } else {
                java_named(
                    &["java", "lang"],
                    primitive_wrapper(primitive),
                    Box::default(),
                    *nullable,
                )
            };
        }
        if let Some(primitive) = primitive_array(&kotlin) {
            return array(TypeRef::Primitive(primitive));
        }
        match kotlin.as_str() {
            "kotlin.Unit" if position == Position::Return && *nullable != Nullability::Nullable => {
                TypeRef::Primitive(PrimitiveType::Void)
            }
            "kotlin.Nothing" => java_named(&["java", "lang"], "Void", Box::default(), *nullable),
            "kotlin.Array" => type_args.first().map_or(TypeRef::Error, |element| {
                array(self.array_element(element, policy, scope))
            }),
            _ if kotlin
                .strip_prefix("kotlin.")
                .and_then(function_arity)
                .is_some() =>
            {
                let Some((ret, params)) = type_args.split_last() else {
                    return java_named(
                        &["kotlin", "jvm", "functions"],
                        name.as_str(),
                        Box::default(),
                        *nullable,
                    );
                };
                let params: Vec<&TypeRef> = params.iter().collect();
                self.function(&params, ret, false, policy, scope)
                    .or_nullable(*nullable)
            }
            _ => {
                let mapped = vlie_declaration_types::jvm_mapped_name(
                    &kotlin,
                    vlie_core::TargetPlatform::Jvm,
                );
                let (package, class) = split_jvm_name(mapped);
                let variances: Box<[Option<WildcardBound>]> = (0..type_args.len())
                    .map(|index| builtin_variance(&kotlin, index))
                    .collect();
                let mapped = Application {
                    package: &package,
                    class: &class,
                    args: type_args,
                    variances: &variances,
                };
                self.application(&mapped, policy, scope)
                    .or_nullable(*nullable)
            }
        }
    }

    /// The result type of the `kotlin.reflect.KFunction1<A, R>` or
    /// `KSuspendFunction1` that `ty` is, for which the JVM has `KFunction<R>`.
    fn reflected_function<'t>(
        &self,
        ty: &'t TypeRef,
        scope: &MappingScope<'_>,
    ) -> Option<&'t TypeRef> {
        let TypeRef::Named {
            name, type_args, ..
        } = ty
        else {
            return None;
        };
        let plain = name.as_str().strip_prefix('K')?;
        function_arity(plain.strip_prefix("Suspend").unwrap_or(plain))?;
        self.classifiers
            .names(scope, ty, &format!("kotlin.reflect.{name}"))
            .then(|| type_args.last())
            .flatten()
    }

    /// What an array of `element` holds: an `in` or star projection may hold
    /// anything.
    fn array_element(
        &self,
        element: &TypeRef,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        match Argument::of(element) {
            Some(element) if element.projection != Some(WildcardBound::Super) => self.map(
                element.ty,
                Position::Reference,
                policy.inside(element.projection),
                scope,
            ),
            _ => named(&["java", "lang"], "Object", Box::default()),
        }
    }

    /// `ty` as an annotation's element has it, which holds a `KClass` as a
    /// `java.lang.Class`.
    pub(super) fn annotation_element(&self, ty: &TypeRef, scope: &MappingScope<'_>) -> TypeRef {
        let expanded = self.classifiers.expand_alias(scope, ty);
        let mut ty = expanded.unwrap_or_else(|| ty.clone());
        let is_array = self.is_builtin(&ty, "kotlin.Array", scope);
        let is_class = self.classifiers.names(scope, &ty, "kotlin.reflect.KClass");
        if let TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = ty.unannotated_mut()
        {
            if is_class {
                *qualifier = Box::new([Name::new("java"), Name::new("lang")]);
                *name = Name::new("Class");
            } else if is_array {
                *type_args = type_args
                    .iter()
                    .map(|arg| match Argument::of(arg) {
                        Some(element) => self.annotation_element(element.ty, scope),
                        None => arg.clone(),
                    })
                    .collect();
            }
        }
        ty
    }
}

/// The JVM array of `element`.
pub(super) fn array(element: TypeRef) -> TypeRef {
    TypeRef::Array {
        nullable: Nullability::Unknown,
        element: Box::new(element),
    }
}

/// The number of parameters of the function interface `name`, `Function1`.
fn function_arity(name: &str) -> Option<usize> {
    let digits = name.strip_prefix("Function")?;
    (digits.bytes().all(|b| b.is_ascii_digit()) && (digits.len() == 1 || !digits.starts_with('0')))
        .then(|| digits.parse().ok())
        .flatten()
}

fn java_named(
    package: &[&str],
    class: &str,
    type_args: Box<[TypeRef]>,
    nullable: Nullability,
) -> TypeRef {
    let mut segments: Vec<&str> = package.to_vec();
    let mut names = class.split('.');
    let last = names.next_back().unwrap_or(class);
    segments.extend(names);
    TypeRef::Named {
        qualifier: segments.into_iter().map(Name::new).collect(),
        name: Name::new(last),
        type_args,
        qualifier_args: Box::new([]),
        nullable,
    }
}

/// `java.util.Map.Entry` as its package and its class path.
fn split_jvm_name(mapped: &str) -> (Vec<&str>, String) {
    let segments: Vec<&str> = mapped.split('.').collect();
    let first_class = segments
        .iter()
        .position(|s| s.starts_with(|c: char| c.is_ascii_uppercase()))
        .unwrap_or(segments.len().saturating_sub(1));
    (
        segments[..first_class].to_vec(),
        segments[first_class..].join("."),
    )
}

/// The class `name` of `package` with `args`, as a projected type names it.
pub(super) fn named(package: &[&str], name: &str, args: Box<[TypeRef]>) -> TypeRef {
    TypeRef::Named {
        qualifier: package.iter().map(|p| Name::new(*p)).collect(),
        name: Name::new(name),
        type_args: args,
        qualifier_args: Box::new([]),
        nullable: Nullability::NotNull,
    }
}

/// Whether `t` is `java.lang.Object`, which a projected supertype or bound
/// leaves implicit, as a class file does.
pub(super) fn is_object(t: &TypeRef) -> bool {
    matches!(t, TypeRef::Named { qualifier, name, .. }
        if name.as_str() == "Object"
            && qualifier.iter().map(Name::as_str).eq(["java", "lang"]))
}

/// The Kotlin type a simple name names through Kotlin's default imports.
pub(crate) fn default_import(name: &str) -> Option<&'static str> {
    Some(match name {
        "Any" => "kotlin.Any",
        "String" => "kotlin.String",
        "CharSequence" => "kotlin.CharSequence",
        "Comparable" => "kotlin.Comparable",
        "Number" => "kotlin.Number",
        "Throwable" => "kotlin.Throwable",
        "Annotation" => "kotlin.Annotation",
        "Enum" => "kotlin.Enum",
        "Cloneable" => "kotlin.Cloneable",
        "Unit" => "kotlin.Unit",
        "Nothing" => "kotlin.Nothing",
        "Array" => "kotlin.Array",
        "Boolean" => "kotlin.Boolean",
        "Byte" => "kotlin.Byte",
        "Short" => "kotlin.Short",
        "Int" => "kotlin.Int",
        "Long" => "kotlin.Long",
        "Float" => "kotlin.Float",
        "Double" => "kotlin.Double",
        "Char" => "kotlin.Char",
        "BooleanArray" => "kotlin.BooleanArray",
        "ByteArray" => "kotlin.ByteArray",
        "ShortArray" => "kotlin.ShortArray",
        "IntArray" => "kotlin.IntArray",
        "LongArray" => "kotlin.LongArray",
        "FloatArray" => "kotlin.FloatArray",
        "DoubleArray" => "kotlin.DoubleArray",
        "CharArray" => "kotlin.CharArray",
        "Iterable" => "kotlin.collections.Iterable",
        "MutableIterable" => "kotlin.collections.MutableIterable",
        "Collection" => "kotlin.collections.Collection",
        "MutableCollection" => "kotlin.collections.MutableCollection",
        "List" => "kotlin.collections.List",
        "MutableList" => "kotlin.collections.MutableList",
        "Set" => "kotlin.collections.Set",
        "MutableSet" => "kotlin.collections.MutableSet",
        "Map" => "kotlin.collections.Map",
        "MutableMap" => "kotlin.collections.MutableMap",
        "Iterator" => "kotlin.collections.Iterator",
        "MutableIterator" => "kotlin.collections.MutableIterator",
        "ListIterator" => "kotlin.collections.ListIterator",
        "MutableListIterator" => "kotlin.collections.MutableListIterator",
        _ => return None,
    })
}

/// Whether `dotted` is a Kotlin built-in the projection maps.
fn is_kotlin_name(dotted: &str) -> bool {
    kotlin_primitive(dotted).is_some()
        || primitive_array(dotted).is_some()
        || matches!(dotted, "kotlin.Unit" | "kotlin.Nothing" | "kotlin.Array")
        || dotted
            .strip_prefix("kotlin.")
            .and_then(function_arity)
            .is_some()
        || vlie_declaration_types::jvm_mapped_name(dotted, vlie_core::TargetPlatform::Jvm) != dotted
        || dotted == "kotlin.collections.MutableMap.MutableEntry"
}

/// The JVM primitive represented by a fully qualified Kotlin type name.
pub(crate) fn kotlin_primitive(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "kotlin.Boolean" => PrimitiveType::Boolean,
        "kotlin.Byte" => PrimitiveType::Byte,
        "kotlin.Short" => PrimitiveType::Short,
        "kotlin.Int" => PrimitiveType::Int,
        "kotlin.Long" => PrimitiveType::Long,
        "kotlin.Float" => PrimitiveType::Float,
        "kotlin.Double" => PrimitiveType::Double,
        "kotlin.Char" => PrimitiveType::Char,
        _ => return None,
    })
}

pub(crate) fn primitive_array(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "kotlin.BooleanArray" => PrimitiveType::Boolean,
        "kotlin.ByteArray" => PrimitiveType::Byte,
        "kotlin.ShortArray" => PrimitiveType::Short,
        "kotlin.IntArray" => PrimitiveType::Int,
        "kotlin.LongArray" => PrimitiveType::Long,
        "kotlin.FloatArray" => PrimitiveType::Float,
        "kotlin.DoubleArray" => PrimitiveType::Double,
        "kotlin.CharArray" => PrimitiveType::Char,
        _ => return None,
    })
}

pub(crate) fn primitive_wrapper(primitive: PrimitiveType) -> &'static str {
    match primitive {
        PrimitiveType::Boolean => "Boolean",
        PrimitiveType::Byte => "Byte",
        PrimitiveType::Short => "Short",
        PrimitiveType::Int => "Integer",
        PrimitiveType::Long => "Long",
        PrimitiveType::Float => "Float",
        PrimitiveType::Double => "Double",
        PrimitiveType::Char => "Character",
        PrimitiveType::Void => "Void",
    }
}
