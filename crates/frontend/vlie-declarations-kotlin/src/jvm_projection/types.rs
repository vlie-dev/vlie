// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-to-JVM type projection: built-in mappings, primitives, arrays,
//! function types, wildcards, and value-class unboxing.

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};

use vlie_item_tree::ImportItem;
use vlie_item_tree::item_tree::{
    Item, ItemTree, Name, Nullability, PrimitiveType, TypeRef, WildcardBound,
};

use super::members::has_annotation;
use super::value_classes::ValueClasses;
use super::wildcards::{MappingScope, WildcardPolicy, builtin_variance, jvm_suppress_wildcards};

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

/// Maps the types one Kotlin file writes to the JVM types kotlinc writes.
pub(super) struct TypeMapper<'a> {
    pub(super) value_classes: ValueClasses<'a>,
    /// The simple names the file's own classes and explicit imports bind,
    /// which shadow Kotlin's default imports.
    shadowed: FxHashSet<SmolStr>,
}

impl<'a> TypeMapper<'a> {
    pub(super) fn new(tree: &ItemTree, value_classes: ValueClasses<'a>) -> Self {
        let mut shadowed = FxHashSet::default();
        for item in tree.items.iter() {
            if let Item::Class(c) = item
                && let Some(name) = &c.name
            {
                shadowed.insert(SmolStr::new(name.as_str()));
            }
            if let Item::TypeAlias(a) = item {
                shadowed.insert(SmolStr::new(a.name.as_str()));
            }
        }
        for import in tree.imports.iter() {
            if let ImportItem::Named { path, alias, .. } = import {
                let bound = alias.as_ref().or(path.last());
                let target = path.iter().map(Name::as_str).collect::<Vec<_>>().join(".");
                if let Some(bound) = bound
                    && default_import(bound.as_str()) != Some(target.as_str())
                {
                    shadowed.insert(SmolStr::new(bound.as_str()));
                }
            }
        }
        TypeMapper {
            shadowed,
            value_classes,
        }
    }

    /// The Kotlin built-in `qualifier.name` names, as a dotted name, when it
    /// names one.
    fn builtin(
        &self,
        qualifier: &[Name],
        name: &Name,
        scope: &MappingScope<'_>,
    ) -> Option<SmolStr> {
        if qualifier.is_empty() {
            if self.shadowed.contains(name.as_str()) || scope.is_type_param(name) {
                return None;
            }
            return default_import(name.as_str()).map(SmolStr::new_static);
        }
        // `Map.Entry`, as the default import of `Map` names it.
        if let [outer] = qualifier
            && !self.shadowed.contains(outer.as_str())
            && !scope.is_type_param(outer)
            && let Some(outer) = default_import(outer.as_str())
        {
            let nested = format_smolstr!("{outer}.{name}");
            return is_kotlin_name(&nested).then_some(nested);
        }
        if qualifier[0].as_str() != "kotlin" {
            return None;
        }
        let mut dotted = String::new();
        for seg in qualifier {
            dotted.push_str(seg.as_str());
            dotted.push('.');
        }
        dotted.push_str(name.as_str());
        is_kotlin_name(&dotted).then(|| SmolStr::from(dotted))
    }

    fn is_final_type_arg(&self, ty: &TypeRef, scope: &MappingScope<'_>) -> bool {
        match ty.unannotated() {
            TypeRef::Primitive(_) | TypeRef::Array { .. } => true,
            TypeRef::TypeVariable { .. }
            | TypeRef::Wildcard { .. }
            | TypeRef::Intersection(_)
            | TypeRef::Function { .. }
            | TypeRef::ClassIdentity { .. }
            | TypeRef::Error => false,
            TypeRef::DefinitelyNonNull(inner) => self.is_final_type_arg(inner, scope),
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } => {
                if qualifier.is_empty() && type_args.is_empty() && scope.is_type_param(name) {
                    return false;
                }
                if let Some(kotlin) = self.builtin(qualifier, name, scope) {
                    return kotlin_primitive(&kotlin).is_some()
                        || primitive_array(&kotlin).is_some()
                        || matches!(
                            kotlin.as_str(),
                            "kotlin.String" | "kotlin.Unit" | "kotlin.Nothing" | "kotlin.Array"
                        );
                }
                self.value_classes.is_final_class(scope, ty.unannotated())
            }
            TypeRef::Annotated { .. } => false,
        }
    }

    /// The JVM continuation's type arguments for a written suspend result.
    pub(super) fn continuation_args(
        &self,
        result: &TypeRef,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> Box<[TypeRef]> {
        if let TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } = result.unannotated()
            && type_args.is_empty()
            && self.builtin(qualifier, name, scope).as_deref() == Some("kotlin.Nothing")
        {
            // Kotlinc's contravariant bottom type is an unbounded wildcard;
            // the nullable bottom type erases the continuation signature.
            return if *nullable == Nullability::Nullable {
                Box::new([])
            } else {
                Box::new([TypeRef::Wildcard { bound: None }])
            };
        }
        Box::new([TypeRef::Wildcard {
            bound: Some((
                WildcardBound::Super,
                Box::new(self.map(result, Position::Reference, policy, scope)),
            )),
        }])
    }

    fn argument(
        &self,
        arg: &TypeRef,
        variance: Option<WildcardBound>,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        let (annotations, inner) = match arg {
            TypeRef::Annotated {
                annotations, inner, ..
            } => (annotations.as_ref(), inner.as_ref()),
            other => (&[][..], other),
        };
        let suppress = jvm_suppress_wildcards(annotations);
        let explicit_wildcard = has_annotation(annotations, "JvmWildcard");
        let arg_policy = policy.apply(annotations);
        // Inside an invariant type parameter (such as `MutableList<E>` or
        // `Array<T>`), kotlinc suppresses nested declaration-site wildcards
        // unless re-enabled by `@JvmSuppressWildcards(false)`.
        let inner_policy = if variance.is_some() {
            arg_policy
        } else {
            WildcardPolicy::for_invariant_arg(annotations)
        };
        let mapped = self.map(inner, Position::Reference, inner_policy, scope);
        if matches!(mapped, TypeRef::Wildcard { .. }) || suppress == Some(true) {
            return mapped;
        }
        let Some(bound) = variance else {
            return mapped;
        };
        let emit_wildcard = if explicit_wildcard {
            true
        } else if arg_policy.emits_use_site() {
            match bound {
                WildcardBound::Super => true,
                WildcardBound::Extends => !self.is_final_type_arg(inner, scope),
            }
        } else {
            false
        };
        if !emit_wildcard {
            return mapped;
        }
        TypeRef::Wildcard {
            bound: Some((bound, Box::new(mapped))),
        }
    }

    pub(super) fn map(
        &self,
        t: &TypeRef,
        position: Position,
        policy: WildcardPolicy,
        scope: &MappingScope<'_>,
    ) -> TypeRef {
        let unboxed = if position == Position::Reference {
            None
        } else {
            self.value_classes.unbox(scope, t)
        };
        let t = unboxed.as_ref().unwrap_or(t);
        match t {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                nullable,
            } => {
                if qualifier.is_empty() && type_args.is_empty() && scope.is_type_param(name) {
                    return TypeRef::Named {
                        qualifier: qualifier.clone(),
                        name: name.clone(),
                        type_args: Box::default(),
                        qualifier_args: qualifier_args.clone(),
                        nullable: *nullable,
                    };
                }
                let Some(kotlin) = self.builtin(qualifier, name, scope) else {
                    let mapped_args: Box<[TypeRef]> = if type_args.is_empty() {
                        Box::default()
                    } else {
                        let variances = self.value_classes.type_param_variances(scope, t);
                        type_args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| {
                                let variance = variances
                                    .as_deref()
                                    .and_then(|v| v.get(i).copied().flatten());
                                self.argument(a, variance, policy, scope)
                            })
                            .collect()
                    };
                    let mapped_qualifier_args: Box<[Box<[TypeRef]>]> = if qualifier_args.is_empty()
                    {
                        Box::default()
                    } else {
                        qualifier_args
                            .iter()
                            .map(|args| {
                                args.iter()
                                    .map(|a| {
                                        self.map(
                                            a,
                                            Position::Reference,
                                            WildcardPolicy::Suppress,
                                            scope,
                                        )
                                    })
                                    .collect()
                            })
                            .collect()
                    };
                    return TypeRef::Named {
                        qualifier: qualifier.clone(),
                        name: name.clone(),
                        type_args: mapped_args,
                        qualifier_args: mapped_qualifier_args,
                        nullable: *nullable,
                    };
                };
                if let Some(primitive) = kotlin_primitive(&kotlin) {
                    return if position != Position::Reference && *nullable != Nullability::Nullable
                    {
                        TypeRef::Primitive(primitive)
                    } else {
                        java_named(
                            &["java", "lang"],
                            primitive_wrapper(primitive),
                            Box::new([]),
                            *nullable,
                        )
                    };
                }
                if let Some(primitive) = primitive_array(&kotlin) {
                    return TypeRef::Array {
                        nullable: vlie_type_model::Nullability::Unknown,
                        element: Box::new(TypeRef::Primitive(primitive)),
                    };
                }
                match kotlin.as_str() {
                    "kotlin.Unit"
                        if position == Position::Return && *nullable != Nullability::Nullable =>
                    {
                        TypeRef::Primitive(PrimitiveType::Void)
                    }
                    "kotlin.Nothing" => {
                        java_named(&["java", "lang"], "Void", Box::new([]), *nullable)
                    }
                    "kotlin.Array" => match type_args.first() {
                        Some(element) => {
                            let (annotations, inner) = match element {
                                TypeRef::Annotated {
                                    annotations, inner, ..
                                } => (annotations.as_ref(), inner.as_ref()),
                                other => (&[][..], other),
                            };
                            let elem_policy = WildcardPolicy::for_invariant_arg(annotations);
                            let mapped_elem = match unvaried(inner) {
                                Some(unvaried_inner) => self.map(
                                    unvaried_inner,
                                    Position::Reference,
                                    elem_policy,
                                    scope,
                                ),
                                None => named(&["java", "lang"], "Object", Box::new([])),
                            };
                            TypeRef::Array {
                                nullable: vlie_type_model::Nullability::Unknown,
                                element: Box::new(mapped_elem),
                            }
                        }
                        None => TypeRef::Error,
                    },
                    _ => {
                        let mapped = vlie_declaration_types::jvm_mapped_name(
                            &kotlin,
                            vlie_core::TargetPlatform::Jvm,
                        );
                        let (pkg, class) = split_jvm_name(mapped);
                        let mapped_args = type_args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| {
                                let variance = builtin_variance(&kotlin, i);
                                self.argument(a, variance, policy, scope)
                            })
                            .collect();
                        java_named(&pkg, &class, mapped_args, *nullable)
                    }
                }
            }
            TypeRef::Annotated {
                annotations, inner, ..
            } => {
                let inner_policy = policy.apply(annotations);
                self.map(inner, position, inner_policy, scope)
            }
            TypeRef::DefinitelyNonNull(inner) => self.map(inner, position, policy, scope),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                nullable,
            } => {
                let arity = context.len()
                    + usize::from(receiver.is_some())
                    + params.len()
                    + usize::from(*suspend);
                if arity >= 23 {
                    let result = if *suspend {
                        named(&["java", "lang"], "Object", Box::new([]))
                    } else {
                        self.argument(ret.as_ref(), Some(WildcardBound::Extends), policy, scope)
                    };
                    return java_named(
                        &["kotlin", "jvm", "functions"],
                        "FunctionN",
                        Box::new([result]),
                        *nullable,
                    );
                }
                let mut args: Vec<TypeRef> = context
                    .iter()
                    .chain(receiver.as_deref())
                    .chain(params.iter())
                    .map(|part| self.argument(part, Some(WildcardBound::Super), policy, scope))
                    .collect();
                if *suspend {
                    let cont_args =
                        self.continuation_args(ret.as_ref(), policy.for_return_or_field(), scope);
                    let cont = named(&["kotlin", "coroutines"], "Continuation", cont_args);
                    let cont_arg = if policy.emits_use_site() {
                        TypeRef::Wildcard {
                            bound: Some((WildcardBound::Super, Box::new(cont))),
                        }
                    } else {
                        cont
                    };
                    args.push(cont_arg);
                    args.push(named(&["java", "lang"], "Object", Box::new([])));
                } else {
                    args.push(self.argument(
                        ret.as_ref(),
                        Some(WildcardBound::Extends),
                        policy,
                        scope,
                    ));
                }
                let class = format_smolstr!("Function{arity}");
                java_named(
                    &["kotlin", "jvm", "functions"],
                    &class,
                    args.into_boxed_slice(),
                    *nullable,
                )
            }
            TypeRef::Array { element, nullable } => TypeRef::Array {
                nullable: *nullable,
                element: Box::new(self.map(
                    element,
                    Position::Reference,
                    WildcardPolicy::Suppress,
                    scope,
                )),
            },
            TypeRef::Wildcard { bound } => TypeRef::Wildcard {
                bound: bound.as_ref().map(|(kind, b)| {
                    (
                        *kind,
                        Box::new(self.map(b, Position::Reference, policy, scope)),
                    )
                }),
            },
            TypeRef::Intersection(parts) => TypeRef::Intersection(
                parts
                    .iter()
                    .map(|p| self.map(p, Position::Reference, policy, scope))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

/// The element type of a Kotlin `Array<...>` after stripping `out` projection,
/// or `None` when `*` or `in T` erases the element type to `java.lang.Object`.
fn unvaried(t: &TypeRef) -> Option<&TypeRef> {
    match t.unannotated() {
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, inner)),
        } => Some(inner.as_ref()),
        TypeRef::Wildcard {
            bound: None | Some((WildcardBound::Super, _)),
        } => None,
        other => Some(other),
    }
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
