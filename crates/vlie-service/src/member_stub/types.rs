// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a stub writes the types of an inherited signature in the overriding
//! class's file.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::{Name, TypeRef, WildcardBound};
use vlie_hir::MemberId;
use vlie_resolve::FileImportMap;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::Nullability;

use super::Declared;
use crate::access::Access;
use crate::render::{TypeArguments, instantiated_text};

/// How many nested types a written signature is rewritten through.
const MAX_DEPTH: u8 = 32;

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
    /// Type variables, which no scope resolves.
    variables: FxHashSet<SmolStr>,
    /// A Kotlin file overrides a member Java or a class file declares.
    from_java: bool,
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
        let here = vlie_resolve::file_import_map(db, access.file);
        let there = match member.owner.origin(db) {
            DeclOrigin::Source(file)
            | DeclOrigin::Local { file, .. }
            | DeclOrigin::Anonymous { file, .. } => db.lookup_file(file),
            _ => None,
        }
        .map_or_else(
            || here.clone(),
            |file| vlie_resolve::file_import_map(db, file),
        );
        let mut arguments =
            crate::signature::class_arguments_of(db, access.view, class, member.owner, kotlin);
        let mut variables: FxHashSet<SmolStr> =
            vlie_hir::class_type_params(db, access.view, member.owner)
                .iter()
                .map(|p| p.name.as_str().into())
                .collect();
        for (name, _) in &declared.type_params {
            // The method's own parameters shadow the class's.
            arguments.remove(name.as_str());
            variables.insert(name.clone());
        }
        Self {
            access,
            here,
            here_path: class.fqn(db).class_path,
            there,
            there_path: member.owner.fqn(db).class_path,
            arguments,
            variables,
            from_java: kotlin && declared.language == Language::Java,
            kotlin,
        }
    }

    /// `ty`, of the declaring type, as the overriding file writes it.
    pub(super) fn text(&self, ty: &TypeRef) -> String {
        instantiated_text(&self.qualify(ty, MAX_DEPTH), self.kotlin, &self.arguments)
    }

    /// Whether the overriding file reads `Override` as another type.
    pub(super) fn override_is_shadowed(&self) -> bool {
        let db = self.access.db;
        vlie_resolve::resolve_type_ref_to_id_in_class_scope(
            db,
            &self.here,
            &TypeRef::named([], Name::new("Override")),
            &self.here_path,
        )
        .is_some_and(|ty| {
            !ty.fqn(db)
                .is_annotation(vlie_salsa::WellKnownAnnotation::Override)
        })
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
                let generic_outer = qualifier_args.iter().any(|args| !args.is_empty());
                let (name, nullable) =
                    self.name(qualifier, name, spelled(*nullable), generic_outer);
                let name = if generic_outer {
                    self.with_outer_arguments(&name, qualifier_args, depth)
                } else {
                    name
                };
                TypeRef::Named {
                    qualifier: Box::default(),
                    name,
                    type_args: many(type_args),
                    qualifier_args: Box::default(),
                    nullable,
                }
            }
            TypeRef::Array { element, nullable } => match element.unannotated() {
                // Kotlin writes an array of a primitive as its own class.
                TypeRef::Primitive(primitive) if self.kotlin => TypeRef::Named {
                    qualifier: Box::default(),
                    name: Name::new(format!(
                        "{}Array",
                        instantiated_text(
                            &TypeRef::Primitive(*primitive),
                            true,
                            &TypeArguments::default()
                        )
                    )),
                    type_args: Box::default(),
                    qualifier_args: Box::default(),
                    nullable: spelled(*nullable),
                },
                _ => TypeRef::Array {
                    element: one(element),
                    nullable: spelled(*nullable),
                },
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
            TypeRef::TypeVariable { name, nullable } => TypeRef::TypeVariable {
                name: name.clone(),
                nullable: spelled(*nullable),
            },
            TypeRef::Primitive(_) | TypeRef::Error => ty.clone(),
        }
    }

    /// The dotted class name `name` with the type arguments of the classes
    /// enclosing it, as in `Outer<String>.Inner`. `arguments` holds one list
    /// per enclosing segment as the declaration writes them.
    fn with_outer_arguments(&self, name: &Name, arguments: &[Box<[TypeRef]>], depth: u8) -> Name {
        let segments: Vec<&str> = name.as_str().split('.').collect();
        let outer = segments.len().saturating_sub(1);
        let mut text = String::new();
        for (i, segment) in segments.iter().enumerate() {
            if i > 0 {
                text.push('.');
            }
            text.push_str(segment);
            // The lists align with the innermost enclosing classes.
            let written = (i < outer)
                .then(|| arguments.len().checked_sub(outer - i))
                .flatten()
                .and_then(|at| arguments.get(at))
                .filter(|list| !list.is_empty());
            if let Some(list) = written {
                let list: Vec<String> = list
                    .iter()
                    .map(|t| {
                        instantiated_text(&self.qualify(t, depth), self.kotlin, &self.arguments)
                    })
                    .collect();
                text.push('<');
                text.push_str(&list.join(", "));
                text.push('>');
            }
        }
        Name::new(&text)
    }

    /// The text that names the class `qualifier.name` of the declaring type's
    /// scope in the overriding file, and its nullability.
    /// `keep_outer` writes the enclosing classes even where the simple name
    /// would do.
    fn name(
        &self,
        qualifier: &[Name],
        name: &Name,
        nullable: Nullability,
        keep_outer: bool,
    ) -> (Name, Nullability) {
        let db = self.access.db;
        if qualifier.is_empty() && self.variables.contains(name.as_str()) {
            return (name.clone(), nullable);
        }
        let written = TypeRef::named(qualifier.to_vec(), name.clone());
        let dotted = || {
            let mut text = String::new();
            for segment in qualifier {
                text.push_str(segment.as_str());
                text.push('.');
            }
            text.push_str(name.as_str());
            text
        };
        let resolved = vlie_resolve::resolve_type_ref_to_id_in_class_scope(
            db,
            &self.there,
            &written,
            &self.there_path,
        );
        let (package, path): (SmolStr, Box<[SmolStr]>) = match resolved {
            Some(id) => {
                let fqn = id.fqn(db);
                (fqn.package, fqn.class_path)
            }
            None => match dotted().rsplit_once('.') {
                Some((package, simple)) => (package.into(), Box::new([simple.into()])),
                None => (SmolStr::default(), Box::new([name.as_str().into()])),
            },
        };
        let simple = path.join(".");
        // A name nothing resolves, without a JDK, is Java's implicit one.
        let java_package = if resolved.is_none() && package.is_empty() {
            "java.lang"
        } else {
            &package
        };
        if self.from_java
            && let Some((kotlin, boxed)) = kotlin_name(java_package, &simple)
        {
            let nullable = if boxed {
                Nullability::Nullable
            } else {
                nullable
            };
            return (Name::new(kotlin), nullable);
        }
        // The package every file of the language imports.
        if self.kotlin && (package == "kotlin" || package == "kotlin.collections") {
            return (Name::new(&simple), nullable);
        }
        let Some(head) = path.first() else {
            return (Name::new(dotted()), nullable);
        };
        let seen = vlie_resolve::resolve_type_ref_to_id_in_class_scope(
            db,
            &self.here,
            &TypeRef::named([], Name::new(head.clone())),
            &self.here_path,
        );
        let same = match (resolved, seen) {
            (Some(_), Some(seen)) => {
                let seen = seen.fqn(db);
                seen.package == package && seen.class_path.as_ref() == [head.clone()]
            }
            // A name neither scope resolves stands as written.
            (None, _) => return (Name::new(dotted()), nullable),
            _ => false,
        };
        // A member type the class inherits is visible by its simple name.
        let inherited = resolved.is_some_and(|id| {
            vlie_resolve::resolve_type_ref_to_id_in_class_scope(
                db,
                &self.here,
                &TypeRef::named([], name.clone()),
                &self.here_path,
            ) == Some(id)
        });
        let text = if inherited && !keep_outer {
            name.to_string()
        } else if same || package.is_empty() {
            simple
        } else {
            format!("{package}.{simple}")
        };
        (Name::new(&text), nullable)
    }
}

/// The nullability a written type states: an unknown one has no spelling.
fn spelled(nullable: Nullability) -> Nullability {
    match nullable {
        Nullability::Unknown => Nullability::NotNull,
        known => known,
    }
}

/// The Kotlin type a Java class is read as, and whether the reader holds it
/// nullable, for the classes Kotlin replaces with its own.
fn kotlin_name(package: &str, name: &str) -> Option<(&'static str, bool)> {
    Some(match (package, name) {
        ("java.lang", "Object") => ("Any", false),
        ("java.lang", "String") => ("String", false),
        ("java.lang", "CharSequence") => ("CharSequence", false),
        ("java.lang", "Comparable") => ("Comparable", false),
        ("java.lang", "Throwable") => ("Throwable", false),
        ("java.lang", "Number") => ("Number", false),
        ("java.lang", "Iterable") => ("Iterable", false),
        ("java.lang", "Integer") => ("Int", true),
        ("java.lang", "Long") => ("Long", true),
        ("java.lang", "Short") => ("Short", true),
        ("java.lang", "Byte") => ("Byte", true),
        ("java.lang", "Float") => ("Float", true),
        ("java.lang", "Double") => ("Double", true),
        ("java.lang", "Boolean") => ("Boolean", true),
        ("java.lang", "Character") => ("Char", true),
        ("java.util", "List") => ("List", false),
        ("java.util", "Set") => ("Set", false),
        ("java.util", "Map") => ("Map", false),
        ("java.util", "Collection") => ("Collection", false),
        ("java.util", "Iterator") => ("Iterator", false),
        _ => return None,
    })
}
