// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text that names a class of an inherited signature in the overriding
//! file.

use smol_str::{SmolStr, format_smolstr};
use vlie_core::TargetPlatform;
use vlie_item_tree::{Name, TypeRef, Variance, WildcardBound};
use vlie_salsa::{TypeId, WellKnownAnnotation};
use vlie_type_model::{Nullability, PrimitiveType};

use super::{Types, Written};
use vlie_ide_declaration_rendering::render::instantiated_text;

/// A class as the overriding file names it.
pub(super) struct Named<'db> {
    /// The written name, without type arguments.
    pub(super) text: Name,
    pub(super) nullable: Nullability,
    /// The class the text names, whose parameters the arguments are for.
    pub(super) class: Option<TypeId<'db>>,
}

/// The packages whose classes a signature names simply in every Kotlin file.
const KOTLIN_PACKAGES: [&str; 2] = ["kotlin.collections", "kotlin"];

impl<'db> Types<'_, 'db> {
    /// Whether the overriding file reads `Override` as another type.
    pub(in crate::member_stub) fn override_is_shadowed(&self) -> bool {
        self.seen("Override").is_some_and(|ty| {
            !ty.fqn(self.access.db)
                .is_annotation(WellKnownAnnotation::Override)
        })
    }

    /// The class the overriding class reads the simple name `name` as.
    fn seen(&self, name: &str) -> Option<TypeId<'db>> {
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            self.access.db,
            &self.here,
            &TypeRef::named([], Name::new(name)),
            &self.here_path,
        )
    }

    /// How the overriding file names the class `written` names in the
    /// declaring type's scope. `keep_outer` writes the enclosing classes
    /// even where the simple name would do.
    pub(super) fn name(&self, written: &Written<'_>, keep_outer: bool) -> Named<'db> {
        let db = self.access.db;
        let &Written {
            qualifier,
            name,
            nullable,
            ..
        } = written;
        let resolved = vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            db,
            &self.there,
            &TypeRef::named(qualifier.to_vec(), name.clone()),
            &self.there_path,
        );
        let dotted = written.dotted();
        let (package, path): (SmolStr, Box<[SmolStr]>) = match resolved {
            Some(id) => {
                let fqn = id.fqn(db);
                (fqn.package, fqn.class_path)
            }
            None => match dotted.rsplit_once('.') {
                Some((package, simple)) => (package.into(), Box::new([simple.into()])),
                None => (SmolStr::default(), Box::new([name.as_str().into()])),
            },
        };
        let simple = path.join(".");
        if self.from_java {
            // A name nothing resolves, without a JDK, is Java's implicit one.
            let package = if resolved.is_none() && package.is_empty() {
                "java.lang"
            } else {
                &package
            };
            if let Some(mapped) = self.mapped(&format!("{package}.{simple}"), written.args) {
                return mapped.named(nullable, resolved);
            }
        }
        let named = |text: Name| Named {
            text,
            nullable,
            class: resolved,
        };
        if self.kotlin && KOTLIN_PACKAGES.contains(&package.as_str()) {
            let text = self.kotlin_name(&package, &simple);
            return named(Name::new(text));
        }
        // A name the declaring scope doesn't resolve stands as written.
        let Some(id) = resolved else {
            return named(Name::new(dotted));
        };
        // A member type the class inherits is visible by its simple name.
        let text = if !keep_outer && self.seen(name.as_str()) == Some(id) {
            name.to_string()
        } else {
            let same = path.first().is_some_and(|head| {
                self.seen(head).is_some_and(|seen| {
                    let seen = seen.fqn(db);
                    seen.package == package && seen.class_path.as_ref() == [head.clone()]
                })
            });
            if same || package.is_empty() {
                simple
            } else {
                format!("{package}.{simple}")
            }
        };
        named(Name::new(if self.kotlin {
            vlie_ide_symbol_queries::identifier::kotlin_path(&text)
        } else {
            text.into()
        }))
    }

    /// The Kotlin class that stands for the Java class `java`, for the
    /// classes Kotlin replaces with its own, as an argument list `args`
    /// needs it.
    fn mapped(&self, java: &str, args: &[TypeRef]) -> Option<Mapped<'db>> {
        let read_only = vlie_metadata_kotlin::receiver_key(java);
        if read_only == java {
            return None;
        }
        // A collection that consumes its elements is the mutable one, unless
        // the mutable one only produces them too.
        let consumed = matches!(
            args.last().map(TypeRef::unannotated),
            Some(TypeRef::Wildcard {
                bound: Some((WildcardBound::Super, _))
            })
        );
        let mutable = vlie_metadata_kotlin::kotlin_inherited_name(java)
            .filter(|mutable| consumed && *mutable != read_only)
            .map(|mutable| (mutable, self.kotlin_class(mutable)))
            .filter(|(_, class)| {
                class.is_none_or(|class| {
                    vlie_hir_queries::class_type_params(self.access.db, self.access.view, class)
                        .last()
                        .is_none_or(|p| p.variance != Variance::Covariant)
                })
            });
        let (name, class) = match mutable {
            Some((name, class)) => (SmolStr::new_static(name), class),
            None => {
                let class = self.kotlin_class(&read_only);
                (read_only, class)
            }
        };
        let (package, simple) = KOTLIN_PACKAGES
            .iter()
            .find_map(|package| Some((*package, name.strip_prefix(package)?.strip_prefix('.')?)))?;
        Some(Mapped {
            text: self.kotlin_name(package, simple),
            boxed: package == "kotlin" && PrimitiveType::from_kotlin_name(simple).is_some(),
            class,
        })
    }

    /// The Kotlin class of the qualified name `name`.
    fn kotlin_class(&self, name: &str) -> Option<TypeId<'db>> {
        let (qualifier, name) = name.rsplit_once('.')?;
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            self.access.db,
            &self.here,
            &TypeRef::named(
                qualifier.split('.').map(Name::new).collect::<Vec<_>>(),
                Name::new(name),
            ),
            &[],
        )
    }

    /// The class `simple` of `package`, which every Kotlin file imports, by
    /// its simple name unless the file reads another class by it.
    fn kotlin_name(&self, package: &str, simple: &str) -> String {
        let db = self.access.db;
        let head = simple.split('.').next().unwrap_or(simple);
        // A Kotlin class and the Java one it stands for are one here.
        let one = |dotted: &str| {
            SmolStr::new(vlie_declaration_types::jvm_mapped_name(
                &vlie_metadata_kotlin::receiver_key(dotted),
                TargetPlatform::Jvm,
            ))
        };
        let shadowed = self.seen(head).is_some_and(|seen| {
            let seen = seen.fqn(db);
            let seen = format_smolstr!("{}.{}", seen.package, seen.class_path.join("."));
            one(&seen) != one(&format_smolstr!("{package}.{head}"))
        });
        if shadowed {
            format!("{package}.{simple}")
        } else {
            simple.to_owned()
        }
    }

    /// The dotted class name `name` with the type arguments of the classes
    /// enclosing it, as in `Outer<String>.Inner`. `arguments` holds one list
    /// per enclosing segment as the declaration writes them.
    pub(super) fn with_outer_arguments(
        &self,
        name: &Name,
        arguments: &[Box<[TypeRef]>],
        depth: u8,
    ) -> Name {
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
}

/// A Kotlin class that stands for a Java one.
struct Mapped<'db> {
    text: String,
    /// The wrapper class of a primitive, which Kotlin reads as a nullable
    /// primitive where nothing says that it is non-null.
    boxed: bool,
    class: Option<TypeId<'db>>,
}

impl<'db> Mapped<'db> {
    /// The name, whose parameters are those of the Java class `java` where
    /// no library declares the Kotlin one.
    fn named(self, nullable: Nullability, java: Option<TypeId<'db>>) -> Named<'db> {
        Named {
            text: Name::new(self.text),
            nullable: if self.boxed && nullable == Nullability::Unknown {
                Nullability::Nullable
            } else {
                nullable
            },
            class: self.class.or(java),
        }
    }
}

impl Written<'_> {
    /// The name with its qualifier.
    fn dotted(&self) -> String {
        let mut text = String::new();
        for segment in self.qualifier {
            text.push_str(segment.as_str());
            text.push('.');
        }
        text.push_str(self.name.as_str());
        text
    }
}
