// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The erased JVM signature an override is matched by.
//!
//! Types are read as the declaring file writes them, with its imports,
//! Kotlin's default imports and typealiases, and never looked up as classes:
//! a lookup can read another file's JVM projection, which a projection must
//! not depend on. A type is therefore compared by its qualified name when
//! both sides state one, and by its simple name otherwise.

use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, FileId, TypeId};

use crate::jvm_projection::{default_import, kotlin_primitive, primitive_array, primitive_wrapper};
use vlie_declaration_types::{SupertypeTypeArg, TypeParamDecl};
use vlie_item_tree::item_tree::{
    ImportItem, Item, ItemTree, Modifiers, Name, Nullability, ParamItem, PrimitiveType, TypeParam,
    TypeRef, WildcardBound,
};

/// How deep a type variable's bound may name another one before it reads as
/// unknown, which stops `<T : U, U : T>`.
const MAX_BOUND_DEPTH: u8 = 8;

/// A type's erasure (JLS 4.6): a class or primitive name under `dims` array
/// dimensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Erased {
    name: SmolStr,
    qualified: bool,
    dims: u32,
    /// A wrapper of unknown nullness, which a Kotlin `Int` overrides as well
    /// as `int`: a Java `Integer`, or the non-null `Int` a supertype clause
    /// gives a type parameter.
    or_primitive: bool,
}

/// How well two parameter lists erase alike, the better first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Fit {
    Exact,
    /// A primitive met a wrapper that may stand for it.
    Boxed,
}

impl Erased {
    fn qualified(name: &str) -> Self {
        Self {
            name: SmolStr::new(name),
            qualified: true,
            dims: 0,
            or_primitive: false,
        }
    }

    /// A type variable, which erases to a class but is the same as none.
    pub(super) fn variable() -> Self {
        Self::qualified("<variable>")
    }

    fn simple_name(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }

    fn fit(&self, other: &Self) -> Option<Fit> {
        if self.dims != other.dims {
            return None;
        }
        let same = if self.qualified && other.qualified {
            self.name == other.name
        } else {
            self.simple_name() == other.simple_name()
        };
        if same {
            return Some(Fit::Exact);
        }
        (self.boxes(other) || other.boxes(self)).then_some(Fit::Boxed)
    }

    /// Whether `self` and `other` are one type, and not a primitive and its
    /// wrapper.
    pub(super) fn is_exactly(&self, other: &Self) -> bool {
        self.fit(other) == Some(Fit::Exact)
    }

    /// Whether `self` is a wrapper that may stand for the primitive `other`.
    fn boxes(&self, other: &Self) -> bool {
        self.or_primitive
            && java_primitive(&other.name)
                .is_some_and(|p| primitive_wrapper(p) == self.simple_name())
    }

    fn array(mut self) -> Self {
        self.dims += 1;
        self
    }
}

/// How two parameter lists erase alike, `None` when they differ; a type that
/// states nothing, such as one a supertype clause leaves unresolved, matches
/// any.
pub(super) fn same_parameters(mine: &[Option<Erased>], theirs: &[Option<Erased>]) -> Option<Fit> {
    if mine.len() != theirs.len() {
        return None;
    }
    mine.iter()
        .zip(theirs)
        .try_fold(Fit::Exact, |worst, pair| match pair {
            (Some(a), Some(b)) => a.fit(b).map(|fit| worst.max(fit)),
            _ => Some(worst),
        })
}

/// A type variable in scope, with what a use of it erases to.
pub(super) type Binding = (SmolStr, Option<Erased>);

/// Where a type is written.
#[derive(Copy, Clone)]
pub(super) struct Scope<'a> {
    pub(super) db: &'a dyn Db,
    /// The declaring source file and its item tree; `None` for a class file,
    /// which names every type in full.
    pub(super) source: Option<(FileId, &'a ItemTree)>,
    pub(super) kotlin: bool,
    /// The type variables of the member, then those of its class.
    pub(super) bindings: &'a [Binding],
}

impl Scope<'_> {
    /// The erasure of each parameter, a Kotlin `vararg` as its array.
    pub(super) fn params(&self, params: &[ParamItem]) -> Vec<Option<Erased>> {
        params
            .iter()
            .map(|p| {
                if self.kotlin && p.modifiers.contains(Modifiers::VARARG) {
                    self.vararg(&p.type_ref)
                } else {
                    self.erase(&p.type_ref)
                }
            })
            .collect()
    }

    pub(super) fn erase(&self, ty: &TypeRef) -> Option<Erased> {
        self.erase_at(ty, false)
    }

    /// `vararg xs: Int` is `int[]`, while `Array<Int>` is `Integer[]`.
    fn vararg(&self, element: &TypeRef) -> Option<Erased> {
        self.erase(element).map(Erased::array)
    }

    /// The erasure of `ty`; `boxed` for a Kotlin type argument, where a
    /// primitive is its wrapper.
    fn erase_at(&self, ty: &TypeRef, boxed: bool) -> Option<Erased> {
        match ty.unannotated() {
            TypeRef::Primitive(primitive) => Some(Erased::qualified(primitive_name(*primitive))),
            TypeRef::Array { element, .. } => self.erase(element).map(Erased::array),
            TypeRef::DefinitelyNonNull(inner) => self.erase_at(inner, boxed),
            // Only an upper bound says more than `Object`.
            TypeRef::Wildcard { bound } => match bound {
                Some((WildcardBound::Extends, upper)) => self.erase_at(upper, boxed),
                _ => Some(Erased::qualified("java.lang.Object")),
            },
            TypeRef::TypeVariable { name, .. } => self.variable(name.as_str()).flatten(),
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
                Some(Erased::qualified(&function_class_name(arity)))
            }
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                nullable,
                ..
            } => {
                if qualifier.is_empty()
                    && let Some(bound) = self.variable(name.as_str())
                {
                    return bound;
                }
                if let Some((file, _)) = self.source
                    && self.kotlin
                    && let Some(aliased) = crate::expand_type_alias(self.db, file, ty)
                    && aliased != *ty
                {
                    return self.erase_at(&aliased, boxed);
                }
                if let Some(builtin) = self.builtin_name(qualifier, name) {
                    if builtin == "kotlin.Array" {
                        return self.erase_at(type_args.first()?, true).map(Erased::array);
                    }
                    if let Some(primitive) = primitive_array(&builtin) {
                        return Some(Erased::qualified(primitive_name(primitive)).array());
                    }
                    if let Some(primitive) = kotlin_primitive(&builtin) {
                        return Some(if boxed || *nullable == Nullability::Nullable {
                            wrapper(primitive)
                        } else {
                            Erased::qualified(primitive_name(primitive))
                        });
                    }
                    let mapped = vlie_declaration_types::jvm_mapped_name(
                        &builtin,
                        vlie_core::TargetPlatform::Jvm,
                    );
                    return Some(Erased::qualified(mapped));
                }
                Some(self.class_name(qualifier, name, *nullable))
            }
            _ => None,
        }
    }

    /// Whether `ty` is a type variable in scope.
    pub(super) fn names_variable(&self, ty: &TypeRef) -> bool {
        match ty.unannotated() {
            TypeRef::TypeVariable { .. } => true,
            TypeRef::DefinitelyNonNull(inner) => self.names_variable(inner),
            TypeRef::Named {
                qualifier, name, ..
            } => qualifier.is_empty() && self.variable(name.as_str()).is_some(),
            _ => false,
        }
    }

    fn variable(&self, name: &str) -> Option<Option<Erased>> {
        self.bindings
            .iter()
            .find(|(bound, _)| bound == name)
            .map(|(_, erased)| erased.clone())
    }

    /// The `kotlin.` name `qualifier.name` stands for in a Kotlin file.
    fn builtin_name(&self, qualifier: &[Name], name: &Name) -> Option<String> {
        if !self.kotlin {
            return None;
        }
        let written = dotted(qualifier, name);
        if written.starts_with("kotlin.") {
            return Some(written);
        }
        let head = qualifier.first().unwrap_or(name).as_str();
        if self.imported(head).is_some() || self.declared_in_file(head) {
            return None;
        }
        // Metadata names every type in full.
        self.source?;
        let head_name = default_import(head)?;
        Some(format!("{head_name}{}", &written[head.len()..]))
    }

    /// Whether the declaring file defines a top-level class or type alias
    /// named `name`, which shadows Kotlin's default imports.
    fn declared_in_file(&self, name: &str) -> bool {
        let Some((_, tree)) = self.source else {
            return false;
        };
        tree.items.iter().any(|item| match item {
            Item::Class(c) => c.name.as_ref().is_some_and(|n| n.as_str() == name),
            Item::TypeAlias(a) => a.name.as_str() == name,
            _ => false,
        })
    }

    /// `name` qualified by the declaring file's package, or bare `name` in the
    /// default package.
    fn in_file_package(&self, name: &str) -> SmolStr {
        let Some((_, tree)) = self.source else {
            return SmolStr::new(name);
        };
        match &tree.package {
            Some(pkg) if !pkg.segments().is_empty() => {
                let prefix = pkg
                    .segments()
                    .iter()
                    .map(Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".");
                format_smolstr!("{prefix}.{name}")
            }
            _ => SmolStr::new(name),
        }
    }

    /// The path a single import binds `name` to.
    fn imported(&self, name: &str) -> Option<&[Name]> {
        let (_, tree) = self.source?;
        tree.imports.iter().find_map(|import| match import {
            ImportItem::Named { path, alias, .. }
                if alias
                    .as_ref()
                    .or(path.last())
                    .is_some_and(|n| n.as_str() == name) =>
            {
                Some(&**path)
            }
            _ => None,
        })
    }

    fn class_name(&self, qualifier: &[Name], name: &Name, nullable: Nullability) -> Erased {
        let mut erased = self.written_name(qualifier, name);
        erased.or_primitive = !self.kotlin
            && nullable != Nullability::Nullable
            && is_wrapper(erased.simple_name())
            && (!erased.qualified || erased.name.starts_with("java.lang."));
        erased
    }

    fn written_name(&self, qualifier: &[Name], name: &Name) -> Erased {
        if qualifier.is_empty() {
            if self.source.is_none()
                && let Some(primitive) = java_primitive(name.as_str())
            {
                return Erased::qualified(primitive_name(primitive));
            }
            if let Some((last, package)) =
                self.imported(name.as_str()).and_then(<[Name]>::split_last)
            {
                return Erased::qualified(&dotted(package, last));
            }
            if self.declared_in_file(name.as_str()) {
                return Erased::qualified(&self.in_file_package(name.as_str()));
            }
            return Erased {
                qualified: self.source.is_none(),
                ..Erased::qualified(name.as_str())
            };
        }
        let written = dotted(qualifier, name).replace('$', ".");
        // `Map.Entry` states no package; `java.util.Map` does.
        let qualified = self.source.is_none()
            || qualifier[0]
                .as_str()
                .starts_with(|c: char| c.is_lowercase());
        Erased {
            qualified,
            ..Erased::qualified(&written)
        }
    }

    /// The type variables `params` declares, each erased to its leftmost
    /// bound (JLS 4.6), ahead of the ones already in scope.
    pub(super) fn bindings_of(&self, params: &[Declared<'_>]) -> Vec<Binding> {
        if params.is_empty() {
            return self.bindings.to_vec();
        }
        let mut bindings: Vec<Binding> = params
            .iter()
            .map(|(name, _)| (SmolStr::new(name), None))
            .chain(self.bindings.iter().cloned())
            .collect();
        // Each round reads one more link of a bound that names a sibling.
        for _ in 0..MAX_BOUND_DEPTH {
            let scope = Scope {
                bindings: &bindings,
                ..*self
            };
            let next: Vec<Binding> = params
                .iter()
                .map(|&(name, bounds)| {
                    let erased = match bounds.first() {
                        Some(bound) => scope.erase(bound),
                        None => Some(Erased::qualified("java.lang.Object")),
                    };
                    (SmolStr::new(name), erased)
                })
                .chain(self.bindings.iter().cloned())
                .collect();
            if next == bindings {
                break;
            }
            bindings = next;
        }
        bindings
    }
}

/// A type variable as it is declared: its name and its bounds.
pub(super) type Declared<'a> = (&'a str, &'a [TypeRef]);

pub(super) fn item_params(params: &[TypeParam]) -> Vec<Declared<'_>> {
    params
        .iter()
        .map(|p| (p.name.as_str(), &*p.bounds))
        .collect()
}

pub(super) fn decl_params(params: &[TypeParamDecl]) -> Vec<Declared<'_>> {
    params
        .iter()
        .map(|p| (p.name.as_str(), &*p.bounds))
        .collect()
}

/// The erasure of the type argument a supertype clause gives, `bindings`
/// being the type variables of the class that writes the clause, in order.
pub(super) fn argument(
    db: &dyn Db,
    arg: &SupertypeTypeArg<'_>,
    bindings: &[Binding],
    enclosing: &[(TypeId<'_>, Vec<Binding>)],
) -> Option<Erased> {
    stated_argument(db, arg, bindings, enclosing, false)
}

/// [`argument`] for an argument a Kotlin clause states `nullable`.
fn stated_argument(
    db: &dyn Db,
    arg: &SupertypeTypeArg<'_>,
    bindings: &[Binding],
    enclosing: &[(TypeId<'_>, Vec<Binding>)],
    nullable: bool,
) -> Option<Erased> {
    match arg {
        SupertypeTypeArg::OwnTypeParam(index) => bindings.get(usize::from(*index))?.1.clone(),
        SupertypeTypeArg::Concrete(class, args, _) => {
            let fqn = class.fqn(db);
            let path = fqn.class_path.join(".");
            let name = if fqn.package.is_empty() {
                path
            } else {
                format!("{}.{path}", fqn.package)
            };
            if name == "kotlin.Array" {
                return argument(db, args.first()?, bindings, enclosing).map(Erased::array);
            }
            if let Some(primitive) = primitive_array(&name) {
                return Some(Erased::qualified(primitive_name(primitive)).array());
            }
            let mut erased = match kotlin_primitive(&name) {
                Some(primitive) => wrapper(primitive),
                None => Erased::qualified(vlie_declaration_types::jvm_mapped_name(
                    &name,
                    vlie_core::TargetPlatform::Jvm,
                )),
            };
            erased.or_primitive = !nullable
                && erased.name.starts_with("java.lang.")
                && is_wrapper(erased.simple_name());
            Some(erased)
        }
        SupertypeTypeArg::Array(element) => match element.as_ref() {
            SupertypeTypeArg::Primitive(primitive) => {
                Some(Erased::qualified(primitive_name(*primitive)).array())
            }
            element => argument(db, element, bindings, enclosing).map(Erased::array),
        },
        SupertypeTypeArg::Primitive(primitive) => {
            Some(Erased::qualified(primitive_name(*primitive)))
        }
        SupertypeTypeArg::Extends(bound) => {
            stated_argument(db, bound, bindings, enclosing, nullable)
        }
        SupertypeTypeArg::Stated { nullable, ty } => {
            stated_argument(db, ty, bindings, enclosing, *nullable)
        }
        SupertypeTypeArg::Super(_) | SupertypeTypeArg::Wildcard => {
            Some(Erased::qualified("java.lang.Object"))
        }
        SupertypeTypeArg::Function {
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = usize::from(receiver.is_some()) + params.len() + usize::from(*suspend);
            Some(Erased::qualified(&function_class_name(arity)))
        }
        SupertypeTypeArg::EnclosingTypeParam { owner, index } => enclosing
            .iter()
            .find(|(tid, _)| tid == owner)
            .and_then(|(_, b)| b.get(usize::from(*index)))
            .and_then(|(_, erased)| erased.clone()),
        SupertypeTypeArg::Unresolved => None,
    }
}

fn function_class_name(arity: usize) -> SmolStr {
    if arity >= 23 {
        SmolStr::new_static("kotlin.jvm.functions.FunctionN")
    } else {
        format_smolstr!("kotlin.jvm.functions.Function{arity}")
    }
}

fn wrapper(primitive: PrimitiveType) -> Erased {
    Erased::qualified(&format!("java.lang.{}", primitive_wrapper(primitive)))
}

fn is_wrapper(name: &str) -> bool {
    PRIMITIVES.iter().any(|p| primitive_wrapper(*p) == name)
}

const PRIMITIVES: [PrimitiveType; 8] = [
    PrimitiveType::Boolean,
    PrimitiveType::Byte,
    PrimitiveType::Short,
    PrimitiveType::Int,
    PrimitiveType::Long,
    PrimitiveType::Float,
    PrimitiveType::Double,
    PrimitiveType::Char,
];

fn primitive_name(primitive: PrimitiveType) -> &'static str {
    match primitive {
        PrimitiveType::Boolean => "boolean",
        PrimitiveType::Byte => "byte",
        PrimitiveType::Short => "short",
        PrimitiveType::Int => "int",
        PrimitiveType::Long => "long",
        PrimitiveType::Float => "float",
        PrimitiveType::Double => "double",
        PrimitiveType::Char => "char",
        PrimitiveType::Void => "void",
    }
}

fn java_primitive(name: &str) -> Option<PrimitiveType> {
    PRIMITIVES.into_iter().find(|p| primitive_name(*p) == name)
}

fn dotted(qualifier: &[Name], name: &Name) -> String {
    qualifier
        .iter()
        .chain(std::iter::once(name))
        .map(Name::as_str)
        .collect::<Vec<_>>()
        .join(".")
}
