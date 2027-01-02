// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the types of a file name, and the Kotlin/JVM value-class ABI: the type
//! the JVM holds for a value class, and the hash in the name of a method whose
//! signature has one. The compiler hashes a descriptor written
//! with Kotlin names before erasure. Only the first five digest bytes are
//! part of the method name.

use std::cell::RefCell;
use std::fmt::Write as _;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use md5::{Digest, Md5};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, SourceFile, TypeId};

use vlie_declaration_index::{ClassViewKey, TypeScope};
use vlie_declaration_types::{DeclKind, TypeParamDecl, kotlin_metadata_type_ref};
use vlie_item_tree::Variance;
use vlie_item_tree::item_tree::{
    ImportItem, ItemTree, MemberItem, Modifiers, Name, Nullability, ParamItem, TypeRef,
    WildcardBound,
};

use super::types::named;
use super::wildcards::MappingScope;
use crate::type_aliases::{
    ClassifierLookup, MAX_TYPE_REF_NODES, count_type_ref_nodes, expand_type_alias_loc,
};

/// How many value classes may wrap one another before the type reads as
/// boxed, which stops a class that wraps itself.
const MAX_UNBOXING_DEPTH: u8 = 32;

/// What a file's types name, read in the declared view: a projection never
/// reads another file's projection.
pub(super) struct Classifiers<'a> {
    db: &'a dyn Db,
    file: FileId,
    view: ClassViewKey<'a>,
    tree: &'a ItemTree,
    package: SmolStr,
    /// What each name of the file was found to denote in a class.
    found: RefCell<FxHashMap<WrittenName, ClassifierLookup<'a>>>,
}

/// A qualifier and a name as a type writes them, in the class of a path.
type WrittenName = (Box<[Name]>, bool, Box<[Name]>, Name);

/// A use of a value class.
struct ValueClassUse<'db> {
    class: TypeId<'db>,
    /// The declaration's type parameters and unsubstituted wrapped type.
    params: Vec<TypeParamDecl>,
    wrapped: TypeRef,
    nullable: bool,
}

/// A lazy application of a wrapper's parameters. The arguments are written
/// in the outer frame; only a terminal representation needs their trees.
struct Application<'a> {
    params: &'a [TypeParamDecl],
    args: &'a [TypeRef],
    outer: Option<&'a Application<'a>>,
}

impl Application<'_> {
    fn materialize(&self, ty: &TypeRef) -> TypeRef {
        let mut result = substituted(ty, self.params, self.args);
        let mut frame = self.outer;
        while let Some(application) = frame {
            result = substituted(&result, application.params, application.args);
            frame = application.outer;
        }
        result
    }
}

impl<'a> Classifiers<'a> {
    pub(super) fn new(db: &'a dyn Db, file: SourceFile, tree: &'a ItemTree) -> Self {
        let file = file.file_id(db);
        Self {
            db,
            file,
            view: ClassViewKey::of_file(db, file).declared(),
            tree,
            package: tree
                .package
                .as_ref()
                .map(|p| dotted(p.segments()).into())
                .unwrap_or_default(),
            found: RefCell::default(),
        }
    }

    /// The classes around `scope`, innermost first.
    fn enclosing(&self, scope: &MappingScope<'_>) -> Vec<TypeId<'a>> {
        (1..=scope.class_scope.len())
            .rev()
            .map(|len| {
                let class_path: Box<[SmolStr]> = scope.class_scope[..len]
                    .iter()
                    .map(|n| SmolStr::new(n.as_str()))
                    .collect();
                TypeId::new(
                    self.db,
                    DeclOrigin::Source(self.file),
                    FqName::new(self.package.clone(), class_path),
                )
            })
            .collect()
    }

    /// What the classifier `ty` names is, `None` for a type with no name and
    /// for a type parameter's.
    fn classifier(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<ClassifierLookup<'a>> {
        let TypeRef::Named {
            qualifier, name, ..
        } = ty.unannotated()
        else {
            return None;
        };
        if qualifier.is_empty() && scope.type_param(name).is_some() {
            return None;
        }
        let key = (
            scope.class_scope.into(),
            scope.in_header,
            qualifier.clone(),
            name.clone(),
        );
        if let Some(found) = self.found.borrow().get(&key) {
            return Some(*found);
        }
        let enclosing = self.enclosing(scope);
        let site = if scope.in_header
            && let Some((&owner, outer)) = enclosing.split_first()
        {
            TypeScope::for_header(self.db, self.file, owner, outer, &[])
        } else {
            TypeScope::in_classes(self.db, self.file, &enclosing)
        };
        let found = crate::type_aliases::classifier_in_declaration_scope(self.db, site, ty)?;
        self.found.borrow_mut().insert(key, found);
        Some(found)
    }

    fn class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<TypeId<'a>> {
        self.classifier(scope, ty)?.as_class()
    }

    /// The type `ty` stands for when it names a typealias.
    pub(super) fn expand_alias(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<TypeRef> {
        let alias = self.classifier(scope, ty)?.as_alias()?;
        expand_type_alias_loc(self.db, self.file, alias, ty)
    }

    /// Whether `ty` names the declaration `qualified`: as the file's scopes
    /// resolve it or, where they find nothing, as an import or a qualifier
    /// spells it, which reads the types of an incomplete classpath.
    pub(super) fn names(&self, scope: &MappingScope<'_>, ty: &TypeRef, qualified: &str) -> bool {
        let TypeRef::Named {
            qualifier, name, ..
        } = ty.unannotated()
        else {
            return false;
        };
        match self.classifier(scope, ty) {
            Some(ClassifierLookup::Class { type_id, .. }) => {
                type_id.fqn_ref(self.db).display() == qualified
            }
            Some(ClassifierLookup::Unresolved) if qualifier.is_empty() => {
                imported_as(&self.tree.imports, name).is_some_and(|path| path == qualified)
            }
            Some(ClassifierLookup::Unresolved) => {
                format!("{}.{name}", dotted(qualifier)) == qualified
            }
            _ => false,
        }
    }

    /// Whether `ty`, whose spelling is a default import's, names `default`:
    /// no nearer declaration and no import takes the name.
    pub(super) fn names_default(
        &self,
        scope: &MappingScope<'_>,
        ty: &TypeRef,
        default: &str,
    ) -> bool {
        match self.classifier(scope, ty) {
            Some(ClassifierLookup::Class { type_id, .. }) => {
                type_id.fqn_ref(self.db).display() == default
            }
            Some(ClassifierLookup::Unresolved) => {
                let TypeRef::Named {
                    qualifier, name, ..
                } = ty.unannotated()
                else {
                    return false;
                };
                let head = qualifier.first().unwrap_or(name);
                imported_as(&self.tree.imports, head).is_none_or(|path| {
                    default == path
                        || default
                            .strip_prefix(path.as_str())
                            .is_some_and(|rest| rest.starts_with('.'))
                })
            }
            _ => false,
        }
    }

    /// Declaration-site variance of every type parameter of `owner`, read from
    /// its Kotlin declaration (source or binary) without invoking JVM
    /// projection. Resolved once per parameterized type use.
    pub(super) fn type_param_variances(
        &self,
        scope: &MappingScope<'_>,
        owner: &TypeRef,
    ) -> Box<[Option<WildcardBound>]> {
        let Some(class) = self.class(scope, owner) else {
            return Box::default();
        };
        vlie_declaration_index::type_decl_in(self.db, self.view, class)
            .type_params(self.db)
            .iter()
            .map(|param| match param.variance {
                Variance::Covariant => Some(WildcardBound::Extends),
                Variance::Contravariant => Some(WildcardBound::Super),
                Variance::Invariant => None,
            })
            .collect()
    }

    /// Whether `ty` names a class that can have no subclass. An enum counts
    /// as open, for an entry with a body is one.
    pub(super) fn is_final_class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> bool {
        let Some(class) = self.class(scope, ty) else {
            return false;
        };
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, class);
        match decl.kind(self.db) {
            DeclKind::Interface
            | DeclKind::FunInterface
            | DeclKind::AnnotationDecl
            | DeclKind::Enum
            | DeclKind::Error => false,
            DeclKind::Object
            | DeclKind::CompanionObject
            | DeclKind::ValueClass
            | DeclKind::Record => true,
            DeclKind::Class => {
                let mods = decl.modifiers(self.db);
                if mods.contains(Modifiers::FINAL) {
                    return true;
                }
                let non_final = Modifiers::OPEN | Modifiers::ABSTRACT | Modifiers::SEALED;
                // A class file says itself that its class is final.
                mods.0 & non_final.0 == 0
                    && matches!(class.origin(self.db), DeclOrigin::Source(_))
                    && vlie_declaration_index::declaring_language(self.db, self.view, class)
                        == Some(vlie_salsa::Language::Kotlin)
            }
        }
    }

    fn value_class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<ValueClassUse<'a>> {
        let TypeRef::Named { nullable, .. } = ty.unannotated() else {
            return None;
        };
        let class = self.class(scope, ty)?;
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, class);
        if !decl.is_kotlin_value_class() {
            return None;
        }
        let mut params = decl.type_params(self.db).to_vec();
        let wrapped = match class.origin(self.db) {
            DeclOrigin::Source(file) => {
                let wrapped = self.wrapped_in_source(file, class)?;
                let params_in_scope = params.clone();
                for bound in params.iter_mut().flat_map(|param| param.bounds.iter_mut()) {
                    *bound = self.qualified(file, class, &params_in_scope, bound);
                }
                self.qualified(file, class, &params_in_scope, &wrapped)
            }
            _ => {
                let info = decl.kotlin_class_info()?;
                kotlin_metadata_type_ref(&info.value_class.as_ref()?.1)
            }
        };
        Some(ValueClassUse {
            class,
            params,
            wrapped,
            nullable: *nullable == Nullability::Nullable,
        })
    }

    /// `ty`, which a value class with the type parameters `params` wraps. An
    /// array of a type parameter holds what the class would hold for the
    /// parameter alone: with any argument, `Array<T>` is an `Object[]`.
    fn with_erased_elements(
        &self,
        scope: &MappingScope<'_>,
        ty: &TypeRef,
        params: &[TypeParamDecl],
        args: &[TypeRef],
    ) -> TypeRef {
        let mut ty = ty.clone();
        let is_array = match ty.unannotated() {
            TypeRef::Named {
                qualifier, name, ..
            } => name.as_str() == "Array" && matches!(dotted(qualifier).as_str(), "" | "kotlin"),
            _ => false,
        };
        if !is_array || !self.names_default(scope, &ty, "kotlin.Array") {
            return ty;
        }
        if let TypeRef::Named { type_args, .. } = ty.unannotated_mut() {
            for argument in type_args.iter_mut() {
                let element = match argument.unannotated_mut() {
                    TypeRef::Wildcard {
                        bound: Some((_, element)),
                    } => &mut **element,
                    element => element,
                };
                *element = match parameter(element, params) {
                    Some((param, nullable)) => of_parameter(param, nullable, params, args),
                    None => self.with_erased_elements(scope, element, params, args),
                };
            }
        }
        ty
    }

    /// The type of the one constructor parameter of the value class `class`
    /// of `file`, as it is written.
    fn wrapped_in_source(&self, file: FileId, class: TypeId<'a>) -> Option<TypeRef> {
        let tree = vlie_declaration_index::source_declarations(self.db, self.db.lookup_file(file)?);
        let loc =
            vlie_declaration_index::locate_class_path(tree, &class.fqn_ref(self.db).class_path)?;
        let item = vlie_declaration_index::navigate_class_item(tree, &loc)?;
        let MemberItem::Constructor(primary) = item.members.first()? else {
            return None;
        };
        let [param] = primary.params.as_ref() else {
            return None;
        };
        Some(param.type_ref.clone())
    }

    /// `ty`, written in the header of `class` of `file` with the type
    /// parameters `params`, with its names qualified: another file's imports
    /// don't bind them.
    fn qualified(
        &self,
        file: FileId,
        class: TypeId<'a>,
        params: &[TypeParamDecl],
        ty: &TypeRef,
    ) -> TypeRef {
        let enclosing = crate::type_aliases::class_and_enclosing(self.db, class);
        let scope = TypeScope::in_classes(self.db, file, &enclosing);
        rewrite(ty, &mut |ty| {
            if parameter(&ty, params).is_some() {
                return ty;
            }
            let found = crate::type_aliases::classifier_in_declaration_scope(self.db, scope, &ty);
            match found {
                Some(ClassifierLookup::Alias(alias)) => {
                    expand_type_alias_loc(self.db, file, alias, &ty).unwrap_or(ty)
                }
                Some(ClassifierLookup::Class { type_id, .. }) => {
                    let name = type_id.fqn_ref(self.db).display();
                    renamed(ty, &name)
                }
                Some(ClassifierLookup::Unresolved) => match self.imported_type(file, &ty) {
                    Some(path) => renamed(ty, &path),
                    None => ty,
                },
                _ => ty,
            }
        })
    }

    /// The path an import of `file` binds the simple name `ty` to.
    fn imported_type(&self, file: FileId, ty: &TypeRef) -> Option<String> {
        let TypeRef::Named {
            qualifier, name, ..
        } = ty
        else {
            return None;
        };
        let tree = vlie_declaration_index::source_declarations(self.db, self.db.lookup_file(file)?);
        imported_as(&tree.imports, name).filter(|_| qualifier.is_empty())
    }

    /// The type the JVM holds for `ty`, a use of a value class, or `None`
    /// where it is no value class or stays boxed. `is_primitive` tells a type
    /// the JVM holds as a primitive, which can't be null.
    pub(super) fn unbox(
        &self,
        scope: &MappingScope<'_>,
        ty: &TypeRef,
        is_primitive: &dyn Fn(&TypeRef) -> bool,
    ) -> Option<TypeRef> {
        self.unbox_within(scope, ty, is_primitive, None, &mut FxHashSet::default())
    }

    fn unbox_within(
        &self,
        scope: &MappingScope<'_>,
        ty: &TypeRef,
        is_primitive: &dyn Fn(&TypeRef) -> bool,
        outer: Option<&Application<'_>>,
        seen: &mut FxHashSet<TypeId<'a>>,
    ) -> Option<TypeRef> {
        let found = self.value_class(scope, ty)?;
        // Kotlinc stops at a repeated wrapper declaration even when the
        // repeated application has different type arguments.
        if seen.len() >= usize::from(MAX_UNBOXING_DEPTH) || !seen.insert(found.class) {
            return None;
        }
        let TypeRef::Named { type_args, .. } = ty.unannotated() else {
            return None;
        };
        let frame = Application {
            params: &found.params,
            args: type_args,
            outer,
        };
        let wrapped = if let Some((param, nullable)) = parameter(&found.wrapped, &found.params) {
            let held = of_parameter(param, nullable, &found.params, type_args);
            let held = match outer {
                Some(outer) => outer.materialize(&held),
                None => held,
            };
            let held = erased_in(scope, held);
            self.unbox_within(scope, &held, is_primitive, None, seen)
                .unwrap_or(held)
        } else {
            let wrapped =
                self.with_erased_elements(scope, &found.wrapped, &found.params, type_args);
            self.unbox_within(scope, &wrapped, is_primitive, Some(&frame), seen)
                .unwrap_or_else(|| frame.materialize(&wrapped))
        };
        seen.remove(&found.class);
        if !found.nullable {
            return Some(wrapped);
        }
        // `null` stands for itself where the wrapped type has no `null` of
        // its own, so `Name?` over a `String` is a `String`.
        (is_nullable(&wrapped) != Nullability::Nullable && !is_primitive(&wrapped))
            .then(|| wrapped.or_nullable(Nullability::Nullable))
    }

    /// The hash kotlinc puts into the name of a method whose parameters
    /// `params` or result `result` hold a value class. A `suspend` method's
    /// continuation counts as a parameter.
    pub(super) fn suffix<'t>(
        &self,
        scope: &MappingScope<'_>,
        params: impl Iterator<Item = &'t ParamItem>,
        result: Option<&TypeRef>,
        suspend: bool,
    ) -> Option<String> {
        let mut descriptor = String::new();
        let mut mangle = false;
        for param in params {
            let vararg = param.modifiers.contains(Modifiers::VARARG);
            match self.descriptor_class(scope, &param.type_ref) {
                // A Result parameter alone keeps Continuation.resumeWith
                // callable by name, but contributes to a mangled signature.
                Some((name, nullable)) => {
                    mangle |= name != "kotlin.Result";
                    // `vararg xs: UInt` is a `UIntArray`, a value class too.
                    let array = if vararg { "Array" } else { "" };
                    let nullable = if nullable { "?" } else { "" };
                    write!(descriptor, "L{name}{array}{nullable};").ok()?;
                }
                None => descriptor.push('_'),
            }
        }
        if suspend {
            descriptor.push('_');
        }
        if let Some((name, nullable)) = result.and_then(|t| self.descriptor_class(scope, t)) {
            mangle = true;
            let nullable = if nullable { "?" } else { "" };
            write!(descriptor, ":L{name}{nullable};").ok()?;
        }
        mangle.then(|| URL_SAFE_NO_PAD.encode(&Md5::digest(descriptor.as_bytes())[..5]))
    }

    /// The value class the erasure of `ty` is and whether it is nullable: a
    /// type parameter's is its first bound's.
    fn descriptor_class(&self, scope: &MappingScope<'_>, ty: &TypeRef) -> Option<(String, bool)> {
        let mut ty = ty;
        let mut nullable = false;
        // Each round reads one more type parameter that bounds another.
        for _ in 0..=scope.type_params.len() {
            let parameter = match ty.unannotated() {
                TypeRef::DefinitelyNonNull(inner) => {
                    ty = inner;
                    continue;
                }
                TypeRef::Named {
                    qualifier,
                    name,
                    type_args,
                    nullable: written,
                    ..
                } => {
                    nullable |= *written == Nullability::Nullable;
                    let plain = qualifier.is_empty() && type_args.is_empty();
                    plain.then(|| scope.type_param(name)).flatten()
                }
                _ => return None,
            };
            let Some(parameter) = parameter else {
                let aliased = self.expand_alias(scope, ty);
                let found = self.value_class(scope, aliased.as_ref().unwrap_or(ty))?;
                return Some((
                    found.class.fqn_ref(self.db).display(),
                    nullable || found.nullable,
                ));
            };
            ty = parameter.bounds.first()?;
        }
        None
    }
}

/// The qualified name `imports` binds `name` to.
fn imported_as(imports: &[ImportItem], name: &Name) -> Option<String> {
    imports.iter().find_map(|import| match import {
        ImportItem::Named { path, alias, .. } if alias.as_ref().or(path.last()) == Some(name) => {
            Some(dotted(path))
        }
        _ => None,
    })
}

fn dotted(names: &[Name]) -> String {
    names.iter().map(Name::as_str).collect::<Vec<_>>().join(".")
}

/// The named type `ty` with the qualified name `name`.
fn renamed(mut ty: TypeRef, name: &str) -> TypeRef {
    if let TypeRef::Named {
        qualifier,
        name: simple,
        ..
    } = &mut ty
    {
        let (outer, last) = name.rsplit_once('.').unwrap_or(("", name));
        *qualifier = outer
            .split('.')
            .filter(|s| !s.is_empty())
            .map(Name::new)
            .collect();
        *simple = Name::new(last);
    }
    ty
}

/// The one of `params` that `ty` names, and the nullability it is written
/// with.
fn parameter<'p>(
    ty: &TypeRef,
    params: &'p [TypeParamDecl],
) -> Option<(&'p TypeParamDecl, Nullability)> {
    let (name, nullable) = match ty.unannotated() {
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } if qualifier.is_empty() => (name, *nullable),
        TypeRef::TypeVariable { name, nullable } => (name, *nullable),
        _ => return None,
    };
    Some((params.iter().find(|p| p.name == *name)?, nullable))
}

fn object() -> TypeRef {
    // A `T` without a bound is a `T : Any?`, which holds a `null` of its own.
    named(&["java", "lang"], "Object", Box::default()).or_nullable(Nullability::Nullable)
}

/// What the JVM holds for a value class that wraps its type parameter
/// `param`, written `nullable`: kotlinc puts the arguments `args` of `params`
/// into the parameter's bound, so a `T` is an `Object` whatever its argument,
/// while the `T` of `<T : U, U>` is the argument for `U`.
fn of_parameter(
    param: &TypeParamDecl,
    nullable: Nullability,
    params: &[TypeParamDecl],
    args: &[TypeRef],
) -> TypeRef {
    let mut ty = None;
    let mut nullable = nullable;
    let mut param = param;
    // Each round reads one more parameter that bounds another.
    for _ in 0..params.len() {
        let Some(bound) = param.bounds.first() else {
            return ty.unwrap_or_else(object).or_nullable(Nullability::Nullable);
        };
        let Some((next, written)) = parameter(bound, params) else {
            let bound = substituted(bound, params, args);
            // The bound of the bound says whether the argument can be null.
            let accepts_null = is_nullable(&bound);
            return ty
                .unwrap_or(bound)
                .or_nullable(nullable)
                .or_nullable(accepts_null);
        };
        nullable = if written == Nullability::Nullable {
            written
        } else {
            nullable
        };
        if ty.is_none() {
            ty = params
                .iter()
                .position(|p| std::ptr::eq(p, next))
                .and_then(|index| projected(args.get(index)?));
        }
        param = next;
    }
    ty.unwrap_or_else(object).or_nullable(nullable)
}

/// The type that bounds `param`, one of `params`, with no other parameter's
/// argument in it.
fn erased_parameter(param: &TypeParamDecl, params: &[TypeParamDecl]) -> TypeRef {
    let mut param = param;
    // Each round reads one more parameter that bounds another.
    for _ in 0..params.len() {
        let Some(bound) = param.bounds.first() else {
            break;
        };
        match parameter(bound, params) {
            Some((next, _)) => param = next,
            None => return substituted(bound, params, &[]),
        }
    }
    object()
}

/// The type a type argument `arg` holds, whatever its projection; `*` holds
/// none.
fn projected(arg: &TypeRef) -> Option<TypeRef> {
    match arg.unannotated() {
        TypeRef::Wildcard { bound } => bound.as_ref().map(|(_, ty)| (**ty).clone()),
        TypeRef::Error => None,
        _ => Some(arg.clone()),
    }
}

fn is_nullable(ty: &TypeRef) -> Nullability {
    match ty.unannotated() {
        TypeRef::Named { nullable, .. } | TypeRef::Function { nullable, .. } => *nullable,
        _ => Nullability::NotNull,
    }
}

/// `ty` or, where it is a type parameter of `scope`, the class it erases to.
fn erased_in(scope: &MappingScope<'_>, mut ty: TypeRef) -> TypeRef {
    // Each round reads one more parameter that bounds another.
    for _ in 0..=scope.type_params.len() {
        let parameter = match ty.unannotated() {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } if qualifier.is_empty() && type_args.is_empty() => scope.type_param(name),
            _ => None,
        };
        let Some(parameter) = parameter else {
            return ty;
        };
        let nullable = is_nullable(&ty);
        ty = parameter
            .bounds
            .first()
            .map_or_else(object, |bound| bound.clone().or_nullable(nullable));
    }
    object()
}

/// `ty` with the types the arguments `args` hold put in the places of
/// `params`: for a `*`, what bounds the parameter.
fn substituted(ty: &TypeRef, params: &[TypeParamDecl], args: &[TypeRef]) -> TypeRef {
    let Some(mut remaining) =
        count_type_ref_nodes(ty, MAX_TYPE_REF_NODES).map(|nodes| MAX_TYPE_REF_NODES - nodes)
    else {
        return TypeRef::Error;
    };
    let mut exceeded = false;
    let result = rewrite(ty, &mut |ty| {
        let Some((param, nullable)) = parameter(&ty, params) else {
            return ty;
        };
        let Some(arg) = params
            .iter()
            .position(|p| std::ptr::eq(p, param))
            .and_then(|index| args.get(index))
        else {
            return TypeRef::Error;
        };
        let erased;
        let argument = match arg.unannotated() {
            TypeRef::Wildcard {
                bound: Some((_, inner)),
            } => inner.as_ref(),
            TypeRef::Wildcard { bound: None } | TypeRef::Error => {
                erased = erased_parameter(param, params);
                &erased
            }
            _ => arg,
        };
        let size = count_type_ref_nodes(argument, remaining + 1);
        let Some(next) = size.and_then(|size| remaining.checked_sub(size.saturating_sub(1))) else {
            exceeded = true;
            return TypeRef::Error;
        };
        remaining = next;
        argument.clone().or_nullable(nullable)
    });
    if exceeded { TypeRef::Error } else { result }
}

/// `ty` with `change` applied to every named type in it, a type's arguments
/// before the type itself.
fn rewrite(ty: &TypeRef, change: &mut dyn FnMut(TypeRef) -> TypeRef) -> TypeRef {
    fn all(types: &[TypeRef], change: &mut dyn FnMut(TypeRef) -> TypeRef) -> Box<[TypeRef]> {
        types.iter().map(|ty| rewrite(ty, change)).collect()
    }
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable,
        } => {
            let ty = TypeRef::Named {
                qualifier: qualifier.clone(),
                name: name.clone(),
                type_args: all(type_args, change),
                qualifier_args: qualifier_args
                    .iter()
                    .map(|args| all(args, change))
                    .collect(),
                nullable: *nullable,
            };
            change(ty)
        }
        TypeRef::TypeVariable { .. } => change(ty.clone()),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } => TypeRef::Function {
            context: all(context, change),
            receiver: receiver.as_ref().map(|r| Box::new(rewrite(r, change))),
            params: all(params, change),
            ret: Box::new(rewrite(ret, change)),
            suspend: *suspend,
            nullable: *nullable,
        },
        TypeRef::Wildcard {
            bound: Some((bound, inner)),
        } => TypeRef::Wildcard {
            bound: Some((*bound, Box::new(rewrite(inner, change)))),
        },
        TypeRef::Annotated {
            annotations,
            outward,
            inner,
        } => TypeRef::Annotated {
            annotations: annotations.clone(),
            outward: *outward,
            inner: Box::new(rewrite(inner, change)),
        },
        TypeRef::DefinitelyNonNull(inner) => {
            TypeRef::DefinitelyNonNull(Box::new(rewrite(inner, change)))
        }
        TypeRef::Array { element, nullable } => TypeRef::Array {
            element: Box::new(rewrite(element, change)),
            nullable: *nullable,
        },
        TypeRef::Intersection(types) => TypeRef::Intersection(all(types, change)),
        other => other.clone(),
    }
}
