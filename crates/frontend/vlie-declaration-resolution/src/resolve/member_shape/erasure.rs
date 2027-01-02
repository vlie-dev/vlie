// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Erased JVM parameter keys and Kotlin-to-Java type mapping.

use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use super::{NamedTypeParams, ParamKeys, Substitution, TypeParams, is_interface_type};

/// The class key of a written type, `None` when it names no class.
type ClassKeyOf<'a> = &'a dyn Fn(&vlie_item_tree::TypeRef) -> Option<SmolStr>;

/// The type a Kotlin typealias stands for, `None` when a type names none.
type ExpandAlias<'a> = &'a dyn Fn(&vlie_item_tree::TypeRef) -> Option<vlie_item_tree::TypeRef>;

/// The Java wrapper of each primitive, and the class Kotlin names it by.
const PRIMITIVES: [(&str, &str, &str); 8] = [
    ("boolean", "java.lang.Boolean", "Boolean"),
    ("byte", "java.lang.Byte", "Byte"),
    ("short", "java.lang.Short", "Short"),
    ("int", "java.lang.Integer", "Int"),
    ("long", "java.lang.Long", "Long"),
    ("char", "java.lang.Character", "Char"),
    ("float", "java.lang.Float", "Float"),
    ("double", "java.lang.Double", "Double"),
];

/// The key of the class that holds a value of the type keyed `key` as an
/// object, which a type argument and an element of `Array<T>` are.
pub(super) fn boxed_shape_key(key: SmolStr) -> SmolStr {
    PRIMITIVES
        .iter()
        .find(|(primitive, ..)| *primitive == key)
        .map_or(key, |&(_, wrapper, _)| SmolStr::new_static(wrapper))
}

/// The JVM's key of a Kotlin primitive or primitive array class `class`.
fn kotlin_primitive_key(class: &str, nullable: bool) -> Option<SmolStr> {
    let name = class.strip_prefix("kotlin.")?;
    let (name, array) = match name.strip_suffix("Array") {
        Some(element) => (element, true),
        None => (name, false),
    };
    PRIMITIVES
        .iter()
        .find(|(.., kotlin)| *kotlin == name)
        .map(|&(primitive, wrapper, _)| {
            if array {
                format_smolstr!("[{primitive}")
            } else {
                SmolStr::new_static(if nullable { wrapper } else { primitive })
            }
        })
}

/// Canonical lowercase keyword for a primitive type in shape keys, shared by
/// `erase_supertype_arg` and `type_ref_shape_key` so primitive and
/// primitive-array overrides match identically.
fn primitive_shape_key(primitive: vlie_item_tree::PrimitiveType) -> SmolStr {
    use vlie_item_tree::PrimitiveType;
    SmolStr::new_static(match primitive {
        PrimitiveType::Boolean => "boolean",
        PrimitiveType::Byte => "byte",
        PrimitiveType::Short => "short",
        PrimitiveType::Int => "int",
        PrimitiveType::Long => "long",
        PrimitiveType::Char => "char",
        PrimitiveType::Float => "float",
        PrimitiveType::Double => "double",
        PrimitiveType::Void => "void",
    })
}

/// Canonical shape key for a Kotlin function type of `arity` (including
/// context, receiver, value parameters, and suspend continuation).
fn function_shape_key(arity: usize, keys: ParamKeys) -> SmolStr {
    match keys {
        ParamKeys::Resolved | ParamKeys::ClassFile => {
            format_smolstr!("kotlin.jvm.functions.Function{arity}")
        }
        ParamKeys::Written => format_smolstr!("Function{arity}"),
    }
}

/// Normalize named Kotlin function interface keys (`kotlin.FunctionN`,
/// `kotlin.jvm.functions.FunctionN`, `kotlin.coroutines.SuspendFunctionN`) to
/// the same key `TypeRef::Function` and `SupertypeTypeArg::Function` produce.
fn normalize_function_class_key(key: SmolStr, keys: ParamKeys) -> SmolStr {
    if let Some(arity) = key
        .strip_prefix("kotlin.Function")
        .or_else(|| key.strip_prefix("kotlin.jvm.functions.Function"))
        .and_then(vlie_binary_declarations::kotlin_model::parse_canonical_arity)
    {
        return function_shape_key(arity, keys);
    }
    if let Some(arity) = key
        .strip_prefix("kotlin.coroutines.SuspendFunction")
        .and_then(vlie_binary_declarations::kotlin_model::parse_canonical_arity)
    {
        return function_shape_key(arity.saturating_add(1), keys);
    }
    key
}

/// Erases one supertype type argument to the shape key a parameter of that
/// type has, or `None` when it cannot be determined.
pub(super) fn erase_supertype_arg<'db>(
    db: &'db dyn Db,
    from: FileId,
    arg: &vlie_declaration_types::SupertypeTypeArg<'db>,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> Option<SmolStr> {
    use vlie_declaration_types::SupertypeTypeArg;
    match arg {
        SupertypeTypeArg::OwnTypeParam(idx) => subst.own.get(idx).cloned(),
        SupertypeTypeArg::Concrete(tid, args, _) => {
            if keys == ParamKeys::Written {
                return tid.fqn(db).class_path.last().cloned();
            }
            let class = class_key(&tid.fqn(db));
            if class == KOTLIN_ARRAY {
                return array_element_key(args.first(), |element| match element {
                    SupertypeTypeArg::Extends(bound) => {
                        erase_supertype_arg(db, from, bound, keys, subst)
                    }
                    element => erase_supertype_arg(db, from, element, keys, subst),
                });
            }
            Some(
                kotlin_primitive_key(&class, false)
                    .unwrap_or_else(|| normalize_function_class_key(class, keys)),
            )
        }
        SupertypeTypeArg::Stated { nullable, ty } => {
            let key = erase_supertype_arg(db, from, ty, keys, subst)?;
            Some(if *nullable { boxed_shape_key(key) } else { key })
        }
        SupertypeTypeArg::Array(element) => {
            let key = erase_supertype_arg(db, from, element, keys, subst)?;
            let key = match **element {
                SupertypeTypeArg::Primitive(_) => key,
                _ => boxed_shape_key(key),
            };
            Some(format_smolstr!("[{key}"))
        }
        SupertypeTypeArg::Primitive(p) => Some(primitive_shape_key(*p)),
        SupertypeTypeArg::Function {
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = usize::from(receiver.is_some()) + params.len() + usize::from(*suspend);
            Some(function_shape_key(arity, keys))
        }
        SupertypeTypeArg::EnclosingTypeParam { owner, index } => {
            if let Some(key) = subst.enclosing.get(&(*owner, *index)) {
                return Some(key.clone());
            }
            let decl = vlie_declaration_index::type_decl_from(db, from, *owner);
            let params = decl.type_params(db);
            let param = params.get(usize::from(*index))?;
            let class_params = named_type_params(&params);
            Some(erased_key(
                db,
                *owner,
                &vlie_item_tree::TypeRef::named([], param.name.clone()),
                TypeParams {
                    class: &class_params,
                    ..TypeParams::default()
                },
                keys,
                &Substitution::default(),
            ))
        }
        SupertypeTypeArg::Extends(_)
        | SupertypeTypeArg::Super(_)
        | SupertypeTypeArg::Wildcard
        | SupertypeTypeArg::Unresolved => None,
    }
}

const KOTLIN_ARRAY: &str = "kotlin.Array";

/// The key of Kotlin's `Array<T>` from its type argument: `T[]`, whose
/// elements are objects, and `Object[]` for `Array<*>` and `Array<in T>`.
fn array_element_key<T>(
    argument: Option<T>,
    key: impl FnOnce(T) -> Option<SmolStr>,
) -> Option<SmolStr> {
    let element = argument
        .and_then(key)
        .map_or(SmolStr::new_static("java.lang.Object"), boxed_shape_key);
    Some(format_smolstr!("[{element}"))
}

pub(super) fn named_type_params(
    params: &[vlie_declaration_types::TypeParamDecl],
) -> NamedTypeParams<'_> {
    params
        .iter()
        .map(|param| (param.name.as_str(), &*param.bounds))
        .collect()
}

/// A class's key in a Shape: its package and nesting joined by `.`.
fn class_key(fqn: &vlie_salsa::FqName) -> SmolStr {
    let mut key = fqn.package.to_string();
    for segment in fqn.class_path.iter() {
        if !key.is_empty() {
            key.push('.');
        }
        key.push_str(segment);
    }
    SmolStr::new(key)
}

/// The key of a class type a class file names: its qualifier then its own
/// name, or `None` for the unnamed package.
fn bytecode_named_key(tr: &vlie_item_tree::TypeRef) -> Option<SmolStr> {
    let vlie_item_tree::TypeRef::Named {
        qualifier, name, ..
    } = tr.unannotated()
    else {
        return None;
    };
    if qualifier.is_empty() {
        return None;
    }
    let mut key = qualifier
        .iter()
        .map(|segment| segment.as_str())
        .collect::<Vec<_>>()
        .join(".");
    key.push('.');
    key.push_str(name.as_str());
    Some(SmolStr::new(key))
}

/// The erasure of `tr`, written in a member or the header of `owner`, where
/// `type_params` are in scope (JLS 4.6, 8.4.2).
pub(super) fn erased_key<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    tr: &vlie_item_tree::TypeRef,
    type_params: TypeParams<'_>,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> SmolStr {
    let subst = &subst.own;
    match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let source = db.lookup_file(file).filter(|_| keys == ParamKeys::Resolved);
            let map = source.map(|source| crate::file_import_map(db, source));
            let class_path = owner.fqn(db).class_path;
            let kotlin = source.is_some_and(|source| source.language(db).is_kotlin());
            let classes = if kotlin {
                source_class_scope(db, owner)
            } else {
                Vec::new()
            };
            let class_of = |tr: &vlie_item_tree::TypeRef| {
                crate::receivers::resolve_type_ref_to_id_in_class_scope(
                    db,
                    map.as_ref()?,
                    tr,
                    &class_path,
                )
            };
            Erasure {
                type_params,
                subst,
                keys,
                class_of: &|tr| class_of(tr).map(|class| class_key(&class.fqn(db))),
                is_class_bound: &|tr| {
                    kotlin && class_of(tr).is_some_and(|class| !is_interface_type(db, class))
                },
                expand: &|tr| {
                    kotlin
                        .then(|| expand_type_alias(db, file, &classes, tr))
                        .flatten()
                },
            }
            .key(tr)
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let class_of = |tr: &vlie_item_tree::TypeRef| {
                if keys != ParamKeys::Resolved {
                    return None;
                }
                crate::hierarchy::body_resolve_type_ref(db, owner, tr)
            };
            let kotlin = keys == ParamKeys::Resolved
                && db
                    .lookup_file(file)
                    .is_some_and(|source| source.language(db).is_kotlin());
            Erasure {
                type_params,
                subst,
                keys,
                class_of: &|tr| class_of(tr).map(|class| class_key(&class.fqn(db))),
                is_class_bound: &|tr| {
                    kotlin && class_of(tr).is_some_and(|class| !is_interface_type(db, class))
                },
                // An alias of a class resolves to the class already, past the
                // classes of the body that hide it.
                expand: &|tr| {
                    if !kotlin || class_of(tr).is_some() {
                        return None;
                    }
                    let (function, _) = vlie_hir_queries::declaring_body(db, owner)?;
                    expand_type_alias(db, file, &crate::enclosing_type_ids(db, function), tr)
                },
            }
            .key(tr)
        }
        _ => Erasure {
            type_params,
            subst,
            keys,
            class_of: &|tr| match keys {
                ParamKeys::Written => None,
                _ => bytecode_named_key(tr),
            },
            // A class file has a class bound first already (JVMS 4.7.9.1).
            is_class_bound: &|_| false,
            expand: &|_| None,
        }
        .key(tr),
    }
}

/// The type `tr` stands for when it names a typealias inside `classes` of the
/// Kotlin file `file`.
fn expand_type_alias<'db>(
    db: &'db dyn Db,
    file: FileId,
    classes: &[TypeId<'db>],
    tr: &vlie_item_tree::TypeRef,
) -> Option<vlie_item_tree::TypeRef> {
    let alias = vlie_declarations_kotlin::type_alias_in_scope(db, file, classes, tr)?;
    vlie_declarations_kotlin::expand_type_alias_loc(db, file, alias, tr)
}

/// The source class `owner` and the classes around it, innermost first.
pub(super) fn source_class_scope<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Vec<TypeId<'db>> {
    let fqn = owner.fqn(db);
    (1..=fqn.class_path.len())
        .rev()
        .map(|depth| {
            TypeId::new(
                db,
                owner.origin(db),
                vlie_salsa::FqName::new(fqn.package.clone(), fqn.class_path[..depth].into()),
            )
        })
        .collect()
}

/// Erases types written in one declaration to shape keys.
struct Erasure<'a> {
    type_params: TypeParams<'a>,
    subst: &'a FxHashMap<u16, SmolStr>,
    keys: ParamKeys,
    class_of: ClassKeyOf<'a>,
    /// Whether a Kotlin bound names a class and not an interface.
    is_class_bound: &'a dyn Fn(&vlie_item_tree::TypeRef) -> bool,
    expand: ExpandAlias<'a>,
}

impl<'a> Erasure<'a> {
    fn key(&self, tr: &vlie_item_tree::TypeRef) -> SmolStr {
        self.key_within(tr, &mut SmallVec::new())
    }

    /// [`Erasure::key`] inside the bounds of the type parameters `visited`,
    /// so a bound that leads back to its own parameter ends at `Object`.
    fn key_within(
        &self,
        tr: &vlie_item_tree::TypeRef,
        visited: &mut SmallVec<[&'a str; 4]>,
    ) -> SmolStr {
        use vlie_item_tree::TypeRef;
        match tr {
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
                self.key_within(inner, visited)
            }
            TypeRef::Array { element, .. } => {
                let key = self.key_within(element, visited);
                let key = match element.unannotated() {
                    TypeRef::Primitive(_) => key,
                    _ => boxed_shape_key(key),
                };
                format_smolstr!("[{key}")
            }
            TypeRef::Primitive(primitive) => primitive_shape_key(*primitive),
            TypeRef::Function {
                context,
                receiver,
                params,
                suspend,
                ..
            } => {
                let arity = context.len()
                    + usize::from(receiver.is_some())
                    + params.len()
                    + usize::from(*suspend);
                function_shape_key(arity, self.keys)
            }
            TypeRef::Named {
                qualifier,
                name,
                nullable,
                ..
            } => {
                let variable = qualifier
                    .is_empty()
                    .then(|| self.variable_key(name.as_str(), visited))
                    .flatten();
                match variable {
                    Some(key) if *nullable == vlie_type_model::Nullability::Nullable => {
                        boxed_shape_key(key)
                    }
                    Some(key) => key,
                    None => self.class_type_key(tr, visited),
                }
            }
            TypeRef::TypeVariable { name, .. } => self
                .variable_key(name.as_str(), visited)
                .unwrap_or_else(|| SmolStr::new(name.as_str())),
            // The bound of `T extends A & B`, which erases to its leftmost
            // type (JLS 4.6).
            TypeRef::Intersection(parts) => parts.first().map_or_else(
                || self.object_key(),
                |leftmost| self.key_within(leftmost, visited),
            ),
            // No parameter has a wildcard or no type.
            TypeRef::Wildcard { .. } | TypeRef::Error => SmolStr::new_static("<error>"),
        }
    }

    /// The erasure of the type parameter `name`, `None` when none is in scope.
    fn variable_key(&self, name: &str, visited: &mut SmallVec<[&'a str; 4]>) -> Option<SmolStr> {
        let TypeParams {
            method,
            class,
            enclosing,
        } = self.type_params;
        let own = method.iter().find(|(param, _)| *param == name);
        let (param, bounds) = if let Some(&param) = own {
            param
        } else if let Some(index) = class.iter().position(|(param, _)| *param == name) {
            let argument = u16::try_from(index)
                .ok()
                .and_then(|index| self.subst.get(&index));
            if let Some(key) = argument {
                return Some(key.clone());
            }
            class[index]
        } else {
            let param = enclosing.iter().find(|param| param.name == name)?;
            if let Some(key) = &param.argument {
                return Some(key.clone());
            }
            (param.name.as_str(), &*param.bounds)
        };
        // kotlinc erases to a class bound before an interface, whatever
        // their order, as Java requires them to be written.
        let leading = (bounds.len() > 1)
            .then(|| bounds.iter().find(|bound| (self.is_class_bound)(bound)))
            .flatten()
            .or(bounds.first());
        let Some(bound) = leading.filter(|_| !visited.contains(&param)) else {
            return Some(self.object_key());
        };
        visited.push(param);
        let key = self.key_within(bound, visited);
        visited.pop();
        Some(key)
    }

    /// The key of `java.lang.Object`.
    fn object_key(&self) -> SmolStr {
        SmolStr::new_static(match self.keys {
            ParamKeys::Written => "Object",
            ParamKeys::Resolved | ParamKeys::ClassFile => "java.lang.Object",
        })
    }

    /// The key of the class or typealias `tr` names, or its simple name when
    /// it names neither.
    fn class_type_key(
        &self,
        tr: &vlie_item_tree::TypeRef,
        visited: &mut SmallVec<[&'a str; 4]>,
    ) -> SmolStr {
        let vlie_item_tree::TypeRef::Named {
            name,
            type_args,
            nullable,
            ..
        } = tr
        else {
            return SmolStr::new_static("<error>");
        };
        let nullable = *nullable == vlie_type_model::Nullability::Nullable;
        if let Some(expanded) = (self.expand)(tr) {
            // The expansion names every class in full, so it names no alias.
            let inner = Erasure {
                expand: &|_| None,
                ..*self
            };
            let key = inner.key_within(&expanded, visited);
            return if nullable { boxed_shape_key(key) } else { key };
        }
        let Some(class) = (self.class_of)(tr) else {
            // Without a JDK `Object` names no class, and it is still what an
            // unbounded type parameter erases to.
            if name.as_str() == "Object" {
                return self.object_key();
            }
            return normalize_function_class_key(SmolStr::new(name.as_str()), self.keys);
        };
        if class == KOTLIN_ARRAY {
            use vlie_item_tree::{TypeRef, WildcardBound};
            let key = array_element_key(type_args.first(), |element| match element.unannotated() {
                TypeRef::Wildcard {
                    bound: Some((WildcardBound::Extends, bound)),
                } => Some(self.key_within(bound, visited)),
                TypeRef::Wildcard { .. } => None,
                element => Some(self.key_within(element, visited)),
            });
            return key.unwrap_or(class);
        }
        kotlin_primitive_key(&class, nullable)
            .unwrap_or_else(|| normalize_function_class_key(class, self.keys))
    }
}
