// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a stub writes the types of an inherited signature in the overriding
//! class's file.

mod names;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_hir_queries::MemberId;
use vlie_item_tree::{Name, TypeRef, Variance, WildcardBound};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use self::names::Named;
use super::Declared;
use super::semantic::Semantic;
use vlie_ide_declaration_rendering::render::{TypeArgument, TypeArguments, instantiated_text};
use vlie_ide_symbol_queries::access::Access;

/// How many nested types a written signature is rewritten through.
const MAX_DEPTH: u8 = 32;

/// The type `class` is or extends that `owner` declares, or the Java class
/// that the Kotlin type `owner` stands for.
pub fn inherited_type<'db>(
    access: &Access<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    let (db, view) = (access.db, access.view);
    let own = vlie_ide_symbol_queries::type_text::declared_type(db, view, class);
    let supertypes = vlie_inference_bodies::parameterized_supertypes(db, view, own);
    let platform = view.target_platform(db);
    let find = |is_owner: &dyn Fn(TypeId<'db>) -> bool| {
        supertypes
            .iter()
            .copied()
            .find(|ty| matches!(ty.kind(db), TypeKind::Applied { base, .. } if is_owner(*base)))
    };
    find(&|base| base == owner).or_else(|| {
        find(&|base| vlie_declaration_types::same_mapped_type(db, platform, base, owner))
    })
}

/// The scopes and type arguments that decide how a type is written.
pub(super) struct Types<'a, 'db> {
    access: &'a Access<'db>,
    /// The imports and enclosing classes of the overriding class.
    here: Arc<FileImportMap<'db>>,
    here_path: Box<[SmolStr]>,
    /// The same of the declaring type, where it is a source one.
    there: Arc<FileImportMap<'db>>,
    there_path: Box<[SmolStr]>,
    arguments: TypeArguments,
    /// The type variables the signature sees, which no scope resolves, with
    /// the first bound of each.
    variables: FxHashMap<SmolStr, Option<TypeRef>>,
    /// The class inherits the member from a raw type, whose members have
    /// their erased signature (JLS 4.8).
    erased: bool,
    /// A Kotlin file overrides a member Java or a class file declares.
    from_java: bool,
    /// That member's unannotated types are non-null.
    null_marked: bool,
    kotlin: bool,
}

impl<'a, 'db> Types<'a, 'db> {
    pub(super) fn new(
        access: &'a Access<'db>,
        class: TypeId<'db>,
        member: MemberId<'db>,
        declared: &Declared,
    ) -> Self {
        let db = access.db;
        let kotlin = access.file.language(db) != Language::Java;
        let here = vlie_name_resolution::file_import_map(db, access.file);
        let there = match member.owner.origin(db) {
            DeclOrigin::Source(file)
            | DeclOrigin::Local { file, .. }
            | DeclOrigin::Anonymous { file, .. } => db.lookup_file(file),
            _ => None,
        }
        .map_or_else(
            || here.clone(),
            |file| vlie_name_resolution::file_import_map(db, file),
        );
        let mut variables: FxHashMap<SmolStr, Option<TypeRef>> =
            vlie_hir_queries::class_type_params(db, access.view, member.owner)
                .iter()
                .map(|p| (p.name.as_str().into(), p.bounds.first().cloned()))
                .collect();
        // The method's own parameters shadow the class's.
        for (name, bounds) in &declared.type_params {
            variables.insert(name.clone(), bounds.first().cloned());
        }
        let from_java = kotlin && declared.language == Language::Java;
        let mut types = Self {
            access,
            here,
            here_path: class.fqn(db).class_path,
            there,
            there_path: member.owner.fqn(db).class_path,
            arguments: TypeArguments::default(),
            variables,
            erased: false,
            from_java,
            null_marked: from_java
                && vlie_inference_bodies::java_null_marked(db, access.view, member.owner),
            kotlin,
        };
        types.instantiate(class, member.owner, declared);
        types
    }

    /// Give the type parameters of `owner`, and of the classes enclosing it,
    /// the arguments `class` extends it with, and rename each type parameter
    /// of the method whose name one of the written arguments uses.
    fn instantiate(&mut self, class: TypeId<'db>, owner: TypeId<'db>, declared: &Declared) {
        let (db, view, kotlin) = (self.access.db, self.access.view, self.kotlin);
        let semantic = Semantic { db, view, kotlin };
        let mut given: FxHashMap<SmolStr, TypeRef> = FxHashMap::default();
        let mut level = inherited_type(self.access, class, owner);
        let mut level_is_owner = true;
        while let Some(TypeKind::Applied { base, args, outer }) = level.map(|ty| ty.kind(db)) {
            // A mapped Kotlin type names the parameters of its Java class.
            let declares = if level_is_owner { owner } else { *base };
            let params = vlie_hir_queries::class_type_params(db, view, declares);
            self.erased |= args.is_empty() && !params.is_empty();
            for (param, arg) in params.iter().zip(args) {
                // A wildcard or projection names no type to write.
                if let TypeArg::Invariant(arg) = arg
                    && let Some(arg) = semantic.type_ref(*arg)
                {
                    given.entry(param.name.as_str().into()).or_insert(arg);
                }
            }
            level = *outer;
            level_is_owner = false;
        }
        if self.erased {
            return;
        }
        for (name, _) in &declared.type_params {
            given.remove(name);
        }
        let mut taken = names_in(declared.types());
        let captured: FxHashSet<SmolStr> = given
            .iter()
            .filter(|(name, _)| taken.contains(*name))
            .flat_map(|(_, ty)| names_in([ty]))
            .collect();
        taken.extend(captured.iter().cloned());
        taken.extend(declared.type_params.iter().map(|(name, _)| name.clone()));
        let written: Vec<(SmolStr, TypeArgument)> = given
            .into_iter()
            .map(|(name, ty)| {
                let ty = self.qualify(&ty, MAX_DEPTH);
                (name, TypeArgument::written(&ty, kotlin))
            })
            .collect();
        for (name, argument) in written {
            self.arguments.insert(name.to_string(), argument);
        }
        for (name, _) in &declared.type_params {
            if !captured.contains(name) {
                continue;
            }
            let mut next = 2_u32;
            let fresh = loop {
                let fresh = format_smolstr!("{name}{next}");
                if taken.insert(fresh.clone()) {
                    break fresh;
                }
                next += 1;
            };
            let argument = TypeArgument {
                text: fresh.to_string(),
                compound: false,
            };
            self.arguments.insert(name.to_string(), argument);
        }
    }

    /// The class that `ty`, of the declaring type, names.
    pub(super) fn class_of(&self, ty: &TypeRef) -> Option<TypeId<'db>> {
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            self.access.db,
            &self.there,
            ty.unannotated(),
            &self.there_path,
        )
    }

    /// `ty`, of the declaring type, as the overriding file writes it.
    pub(super) fn text(&self, ty: &TypeRef) -> String {
        instantiated_text(&self.qualify(ty, MAX_DEPTH), self.kotlin, &self.arguments)
    }

    /// The type parameters the override declares, each with its bounds as
    /// the overriding file writes them. An erased signature has none.
    pub(super) fn type_params(&self, declared: &Declared) -> Vec<(String, Vec<String>)> {
        if self.erased {
            return Vec::new();
        }
        declared
            .type_params
            .iter()
            .map(|(name, bounds)| {
                let name = match self.arguments.get(name.as_str()) {
                    Some(renamed) => renamed.text.clone(),
                    None => name.to_string(),
                };
                (name, self.bounds(bounds))
            })
            .collect()
    }

    /// The bounds `bounds` of a type parameter that say more than none does,
    /// which is `Object` in Java and `Any?` in Kotlin. A Java one has at least
    /// `Object`, which Kotlin reads as `Any?` unless it is known to be
    /// non-null.
    fn bounds(&self, bounds: &[TypeRef]) -> Vec<String> {
        if self.null_marked && bounds.is_empty() {
            return vec![self.text(&object())];
        }
        let says_nothing = |bound: &TypeRef| {
            self.is_root_class(bound)
                && if self.kotlin {
                    match nullability(bound) {
                        Nullability::Nullable => true,
                        Nullability::Unknown => self.from_java && !self.null_marked,
                        Nullability::NotNull => false,
                    }
                } else {
                    bounds.len() == 1
                }
        };
        bounds
            .iter()
            .filter(|bound| !says_nothing(bound))
            .map(|bound| self.text(bound))
            .collect()
    }

    /// Whether `ty`, of the declaring type, is `Object` or `Any`.
    pub(super) fn is_root_class(&self, ty: &TypeRef) -> bool {
        self.names(ty, WellKnownType::JavaLangObject) || self.names(ty, WellKnownType::KotlinAny)
    }

    /// Whether `ty`, of the declaring type, is `Unit`.
    pub(super) fn is_unit(&self, ty: &TypeRef) -> bool {
        nullability(ty) != Nullability::Nullable && self.names(ty, WellKnownType::KotlinUnit)
    }

    /// Whether `ty` names `class`. A name nothing resolves, without a
    /// library, is that of the class every file sees.
    fn names(&self, ty: &TypeRef, class: WellKnownType) -> bool {
        let TypeRef::Named {
            qualifier, name, ..
        } = ty.unannotated()
        else {
            return false;
        };
        if qualifier.is_empty() && self.variables.contains_key(name.as_str()) {
            return false;
        }
        if let Some(found) = self.class_of(ty) {
            return found.is(self.access.db, class);
        }
        let package = qualifier.iter().map(Name::as_str);
        class.class_path() == [name.as_str()]
            && (qualifier.is_empty() || package.eq(class.package().split('.')))
    }

    /// `ty` with each class name written as the overriding file reads it and
    /// without platform nullability, which source cannot spell,
    /// down to `depth` nested types; anything deeper stands as written.
    fn qualify(&self, ty: &TypeRef, depth: u8) -> TypeRef {
        let Some(depth) = depth.checked_sub(1) else {
            return ty.clone();
        };
        let many = |types: &[TypeRef]| types.iter().map(|t| self.qualify(t, depth)).collect();
        let one = |ty: &TypeRef| Box::new(self.qualify(ty, depth));
        match ty {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                nullable,
            } => {
                if qualifier.is_empty() && self.variables.contains_key(name.as_str()) {
                    return self.variable(name, spelled(*nullable), depth);
                }
                let written = Written {
                    qualifier,
                    name,
                    args: type_args,
                    outer_args: qualifier_args,
                    nullable: match nullable {
                        Nullability::Unknown if self.null_marked => Nullability::NotNull,
                        known => *known,
                    },
                };
                self.class(&written, depth)
            }
            TypeRef::Array { element, nullable } => TypeRef::Array {
                element: one(element),
                nullable: spelled(*nullable),
            },
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                nullable,
            } => TypeRef::Function {
                context: many(context),
                receiver: receiver.as_deref().map(one),
                params: many(params),
                ret: one(ret),
                suspend: *suspend,
                nullable: spelled(*nullable),
            },
            TypeRef::Wildcard { bound } => TypeRef::Wildcard {
                bound: bound
                    .as_ref()
                    .map(|(kind, t): &(WildcardBound, Box<TypeRef>)| (*kind, one(t))),
            },
            TypeRef::DefinitelyNonNull(inner) => TypeRef::DefinitelyNonNull(one(inner)),
            TypeRef::Intersection(parts) => TypeRef::Intersection(many(parts)),
            TypeRef::Annotated { inner, .. } => self.qualify(inner, depth),
            TypeRef::TypeVariable { name, nullable } => {
                self.variable(name, spelled(*nullable), depth)
            }
            TypeRef::Primitive(_) | TypeRef::ClassIdentity { .. } | TypeRef::Error => ty.clone(),
        }
    }

    /// The type variable `name`, or the erasure of its bound in an erased
    /// signature (JLS 4.6).
    fn variable(&self, name: &Name, nullable: Nullability, depth: u8) -> TypeRef {
        if !self.erased {
            return TypeRef::TypeVariable {
                name: name.clone(),
                nullable,
            };
        }
        let bound = self.variables.get(name.as_str()).and_then(Option::as_ref);
        self.qualify(bound.unwrap_or(&object()), depth)
    }

    fn class(&self, written: &Written<'_>, depth: u8) -> TypeRef {
        let generic_outer = !self.erased && written.outer_args.iter().any(|args| !args.is_empty());
        let named = self.name(written, generic_outer);
        let name = if generic_outer {
            self.with_outer_arguments(&named.text, written.outer_args, depth)
        } else {
            named.text.clone()
        };
        TypeRef::Named {
            qualifier: Box::default(),
            name,
            type_args: self.arguments_of(written, &named, depth),
            qualifier_args: Box::default(),
            nullable: spelled(named.nullable),
        }
    }

    /// The type arguments of `written`, which names the class `named`.
    fn arguments_of(&self, written: &Written<'_>, named: &Named<'db>, depth: u8) -> Box<[TypeRef]> {
        let args = if self.erased { &[] } else { written.args };
        if !self.from_java {
            return args.iter().map(|arg| self.qualify(arg, depth)).collect();
        }
        let star = TypeRef::Wildcard { bound: None };
        let params = named
            .class
            .map(|class| {
                vlie_hir_queries::class_type_params(self.access.db, self.access.view, class)
            })
            .unwrap_or_default();
        // Kotlin has no raw types.
        if args.is_empty() {
            return vec![star; params.len()].into();
        }
        args.iter()
            .enumerate()
            .map(|(i, arg)| {
                let variance = params.get(i).map_or(Variance::Invariant, |p| p.variance);
                match (arg.unannotated(), variance) {
                    // A projection against the parameter's own variance says
                    // nothing Kotlin can write but `*`.
                    (
                        TypeRef::Wildcard {
                            bound: Some((WildcardBound::Super, _)),
                        },
                        Variance::Covariant,
                    )
                    | (
                        TypeRef::Wildcard {
                            bound: Some((WildcardBound::Extends, _)),
                        },
                        Variance::Contravariant,
                    ) => star.clone(),
                    _ => self.qualify(arg, depth),
                }
            })
            .collect()
    }
}

/// A class type as the declaration writes it.
struct Written<'t> {
    qualifier: &'t [Name],
    name: &'t Name,
    args: &'t [TypeRef],
    /// The arguments of the enclosing classes, one list per segment of
    /// `qualifier`, or none.
    outer_args: &'t [Box<[TypeRef]>],
    nullable: Nullability,
}

/// Every simple name `types` write, at any depth.
fn names_in<'t>(types: impl IntoIterator<Item = &'t TypeRef>) -> FxHashSet<SmolStr> {
    let mut names = FxHashSet::default();
    let mut open: Vec<&TypeRef> = types.into_iter().collect();
    while let Some(ty) = open.pop() {
        match ty {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                names.insert(qualifier.first().unwrap_or(name).as_str().into());
                open.extend(type_args.iter());
                open.extend(qualifier_args.iter().flat_map(|args| args.iter()));
            }
            TypeRef::TypeVariable { name, .. } => {
                names.insert(name.as_str().into());
            }
            TypeRef::Array { element, .. } => open.push(element),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                open.extend(context.iter().chain(params.iter()));
                open.extend(receiver.as_deref());
                open.push(ret);
            }
            TypeRef::Wildcard { bound } => open.extend(bound.as_ref().map(|(_, ty)| &**ty)),
            TypeRef::DefinitelyNonNull(inner) | TypeRef::Annotated { inner, .. } => {
                open.push(inner);
            }
            TypeRef::Intersection(parts) => open.extend(parts.iter()),
            TypeRef::Primitive(_) | TypeRef::ClassIdentity { .. } | TypeRef::Error => {}
        }
    }
    names
}

/// The nullability that `ty` states.
fn nullability(ty: &TypeRef) -> Nullability {
    match ty.unannotated() {
        TypeRef::Named { nullable, .. } => *nullable,
        _ => Nullability::Unknown,
    }
}

/// `ty` that admits null too.
pub(super) fn nullable(ty: &TypeRef) -> TypeRef {
    let mut ty = ty.unannotated().clone();
    if let TypeRef::Named { nullable, .. } = &mut ty {
        *nullable = Nullability::Nullable;
    }
    ty
}

/// The type `Any?`.
pub(super) fn any() -> TypeRef {
    nullable(&TypeRef::named(["kotlin"].map(Name::new), Name::new("Any")))
}

fn object() -> TypeRef {
    TypeRef::named(["java", "lang"].map(Name::new), Name::new("Object"))
}

/// The nullability a written type states: an unknown one has no spelling.
fn spelled(nullable: Nullability) -> Nullability {
    match nullable {
        Nullability::Unknown => Nullability::NotNull,
        known => known,
    }
}
