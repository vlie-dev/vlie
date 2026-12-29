// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin API-version availability for declarations (`@SinceKotlin`,
//! `@WasExperimental`, and hidden `API_VERSION` metadata requirements).

use vlie_common::{FileId, KotlinVersion};
use vlie_salsa::Db;
use vlie_stubs::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue, KotlinProperty};

use crate::decl_queries::{ClassViewKey, resolve_type_id_from, type_decl_in};
use crate::declaration_resolver::class_named;
use crate::item_tree::{Annotation, Item, MemberItem, PropertyAccessor, TypeRef};
use crate::queries::item_tree;
use crate::type_aliases::{TypeAliasLoc, aliased_type, source_type_alias};

/// A 3-part `(major, minor, patch)` version bound from `@SinceKotlin` or a
/// metadata `VersionRequirement`.
///
/// Retaining the patch component ensures bounds like `@SinceKotlin("2.0.20")`
/// are rejected at `-api-version 2.0` (`2.0.0 < 2.0.20`) and accepted at
/// `-api-version 2.1` (`2.1.0 >= 2.0.20`), matching `kotlinc`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SinceKotlinVersion {
    /// Major version component (for example `2` in `2.0.20`).
    pub major: u8,
    /// Minor version component (for example `0` in `2.0.20`).
    pub minor: u8,
    /// Patch version component (for example `20` in `2.0.20`, `0` in `2.1`).
    pub patch: u16,
}

impl SinceKotlinVersion {
    /// Construct a 3-part `@SinceKotlin` version bound.
    pub const fn new(major: u8, minor: u8, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parse a `@SinceKotlin` version string (`"2.1"` or `"2.0.20"`).
    pub fn parse(raw: &str) -> Option<Self> {
        let mut parts = raw.trim().split('.');
        let major: u8 = parts.next()?.parse().ok()?;
        let minor: u8 = parts.next()?.parse().ok()?;
        let patch: u16 = match parts.next() {
            Some(p) => p.parse().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    /// Whether an effective compilation API version `api_version` satisfies
    /// this bound.
    pub const fn available_at(self, api_version: KotlinVersion) -> bool {
        if api_version.major != self.major {
            api_version.major > self.major
        } else if api_version.minor != self.minor {
            api_version.minor > self.minor
        } else {
            self.patch == 0
        }
    }
}

/// How a Kotlin expression uses a declaration, deciding which `@SinceKotlin`
/// bounds apply (mirroring `kotlinc`'s `getUseSitesForCallSite`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KotlinApiUseSite {
    /// Ordinary call, value read, or property getter read (`property` and
    /// `getter` bounds apply).
    Read,
    /// Plain assignment write `x = v` (`property` and `setter` bounds apply).
    Write,
    /// Callable reference `::x` / `T::x` (`property` bound alone applies;
    /// `@get:SinceKotlin` and `@set:SinceKotlin` do not hide the reference).
    Reference,
}

/// Kotlin API-version availability of a declaration.
///
/// Mirrors `kotlinc`'s `SinceKotlinProvider` and hidden `API_VERSION`
/// `RequireKotlinProvider`: a declaration annotated with `@SinceKotlin("V")`
/// (and not paired with `@WasExperimental`, which `kotlinc` enforces through
/// opt-in diagnostics rather than hiding) requires an effective API version of
/// at least `V`. Property, getter, and setter bounds are kept separate so
/// writes and callable references observe only the bounds that apply to their
/// use site.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct KotlinApiAvailability {
    /// Minimum Kotlin API version on the declaration itself (or property).
    pub property: Option<SinceKotlinVersion>,
    /// Minimum Kotlin API version on a property getter (`@get:SinceKotlin` or
    /// explicit `get()`).
    pub getter: Option<SinceKotlinVersion>,
    /// Minimum Kotlin API version on a property setter (`@set:SinceKotlin` or
    /// explicit `set()`).
    pub setter: Option<SinceKotlinVersion>,
}

impl KotlinApiAvailability {
    /// Available at every Kotlin API version.
    pub const ALWAYS: Self = Self {
        property: None,
        getter: None,
        setter: None,
    };

    /// Combine two availability records, keeping the stricter bound on each
    /// slot.
    pub fn merge(self, other: Self) -> Self {
        Self {
            property: self.property.max(other.property),
            getter: self.getter.max(other.getter),
            setter: self.setter.max(other.setter),
        }
    }

    /// Whether this declaration is available at `api_version` for `use_site`.
    pub fn available_at(self, api_version: KotlinVersion, use_site: KotlinApiUseSite) -> bool {
        let fits =
            |bound: Option<SinceKotlinVersion>| bound.is_none_or(|b| b.available_at(api_version));
        match use_site {
            KotlinApiUseSite::Read => fits(self.property) && fits(self.getter),
            KotlinApiUseSite::Write => fits(self.property) && fits(self.setter),
            KotlinApiUseSite::Reference => fits(self.property),
        }
    }
}

/// API availability of a non-property Kotlin source declaration from its
/// annotations.
pub fn source_api_availability(annotations: &[Annotation]) -> KotlinApiAvailability {
    let property = source_since_for(annotations, |target| {
        target.is_none() || matches!(target, Some("all"))
    });
    KotlinApiAvailability {
        property,
        getter: None,
        setter: None,
    }
}

/// API availability of a Kotlin source property from its annotations and
/// explicit accessors.
pub fn source_property_api_availability(
    annotations: &[Annotation],
    accessors: &[PropertyAccessor],
) -> KotlinApiAvailability {
    let property = source_since_for(annotations, |target| {
        target.is_none() || matches!(target, Some("property" | "all"))
    });
    let getter_use_site = source_since_for(annotations, |target| target == Some("get"));
    let setter_use_site = source_since_for(annotations, |target| target == Some("set"));
    let getter_accessor = accessors
        .iter()
        .find(|a| !a.setter)
        .and_then(|a| source_since_for(&a.annotations, |target| target.is_none()));
    let setter_accessor = accessors
        .iter()
        .find(|a| a.setter)
        .and_then(|a| source_since_for(&a.annotations, |target| target.is_none()));
    KotlinApiAvailability {
        property,
        getter: getter_use_site.max(getter_accessor),
        setter: setter_use_site.max(setter_accessor),
    }
}

/// API availability of a non-property binary Kotlin declaration from its
/// annotations and any hidden `API_VERSION` `VersionRequirement`.
pub(crate) fn binary_api_availability(
    annotations: &[KotlinAnnotation],
    hidden_api_since: Option<(u8, u8, u16)>,
) -> KotlinApiAvailability {
    let property = binary_since_from(annotations).max(
        hidden_api_since.map(|(major, minor, patch)| SinceKotlinVersion::new(major, minor, patch)),
    );
    KotlinApiAvailability {
        property,
        getter: None,
        setter: None,
    }
}

/// API availability of a binary Kotlin property from its annotations,
/// accessor annotations, and hidden `API_VERSION` `VersionRequirement`.
pub(crate) fn binary_property_api_availability(property: &KotlinProperty) -> KotlinApiAvailability {
    let prop_bound = binary_since_from(&property.annotations).max(
        property
            .hidden_api_since
            .map(|(major, minor, patch)| SinceKotlinVersion::new(major, minor, patch)),
    );
    let getter = property
        .getter
        .as_ref()
        .and_then(|getter| binary_since_from(&getter.annotations));
    let setter = property
        .setter
        .as_ref()
        .and_then(|setter| binary_since_from(&setter.annotations));
    KotlinApiAvailability {
        property: prop_bound,
        getter,
        setter,
    }
}

/// API availability of a Kotlin top-level function in source.
pub fn top_level_fn_api_availability(
    db: &dyn Db,
    file: FileId,
    item_index: u32,
) -> KotlinApiAvailability {
    let Some(sf) = db.lookup_file(file) else {
        return KotlinApiAvailability::ALWAYS;
    };
    if !sf.language(db).is_kotlin() {
        return KotlinApiAvailability::ALWAYS;
    }
    match item_tree(db, sf).items.get(item_index as usize) {
        Some(Item::Function(f)) => source_api_availability(&f.annotations),
        _ => KotlinApiAvailability::ALWAYS,
    }
}

/// API availability of a Kotlin script top-level property in source.
pub fn script_property_api_availability(
    db: &dyn Db,
    file: FileId,
    item_index: u32,
) -> KotlinApiAvailability {
    let Some(sf) = db.lookup_file(file) else {
        return KotlinApiAvailability::ALWAYS;
    };
    if !sf.language(db).is_kotlin() {
        return KotlinApiAvailability::ALWAYS;
    }
    match item_tree(db, sf).items.get(item_index as usize) {
        Some(Item::Property(p)) => source_property_api_availability(&p.annotations, &p.accessors),
        _ => KotlinApiAvailability::ALWAYS,
    }
}

/// API availability of a Kotlin `typealias` declaration (source or library),
/// combining the alias's own bound with the availability of the expanded
/// target classifier.
pub fn type_alias_api_availability<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> KotlinApiAvailability {
    let own = match loc {
        TypeAliasLoc::Source { file, item_index } => source_type_alias(db, file, item_index)
            .map_or(KotlinApiAvailability::ALWAYS, |alias| {
                source_api_availability(&alias.annotations)
            }),
        TypeAliasLoc::Member { owner, index } => {
            let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
                return KotlinApiAvailability::ALWAYS;
            };
            let Some(sf) = db.lookup_file(file) else {
                return KotlinApiAvailability::ALWAYS;
            };
            let tree = crate::extensions::source_declarations(db, sf);
            let Some(class_loc) = crate::locate_class_path(tree, &owner.fqn(db).class_path) else {
                return KotlinApiAvailability::ALWAYS;
            };
            let Some(class) = super::navigate_class_item(tree, &class_loc) else {
                return KotlinApiAvailability::ALWAYS;
            };
            match class.members.get(index as usize) {
                Some(MemberItem::TypeAlias(alias)) => source_api_availability(&alias.annotations),
                _ => KotlinApiAvailability::ALWAYS,
            }
        }
        TypeAliasLoc::Library { facade, index } => {
            let decl = type_decl_in(db, ClassViewKey::of_file(db, from), facade);
            decl.kotlin_type_aliases()
                .get(index as usize)
                .map_or(KotlinApiAvailability::ALWAYS, |alias| {
                    binary_api_availability(&alias.annotations, alias.hidden_api_since)
                })
        }
    };
    let expanded = aliased_type(db, from, loc)
        .and_then(|ty| resolve_expanded_class(db, from, &ty))
        .map(|tid| {
            type_decl_in(db, ClassViewKey::of_file(db, from), tid).kotlin_api_availability(db)
        })
        .unwrap_or(KotlinApiAvailability::ALWAYS);
    own.merge(expanded)
}

fn resolve_expanded_class<'db>(
    db: &'db dyn Db,
    from: FileId,
    ty: &TypeRef,
) -> Option<vlie_salsa::TypeId<'db>> {
    if let Some(tid) = class_named(db, from, &[], ty) {
        return Some(tid);
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let package: String = qualifier
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".");
    resolve_type_id_from(db, from, &package, name.as_str())
}

fn is_kotlin_std_annotation(ann: &Annotation, simple: &str) -> bool {
    if ann.name.as_str() != simple {
        return false;
    }
    match ann.qualifier.as_deref() {
        None => true,
        Some([pkg]) => pkg.as_str() == "kotlin",
        _ => false,
    }
}

fn source_since_for(
    annotations: &[Annotation],
    matches_target: impl Fn(Option<&str>) -> bool,
) -> Option<SinceKotlinVersion> {
    let has_was_experimental = annotations.iter().any(|ann| {
        matches_target(ann.use_site.as_ref().map(crate::item_tree::Name::as_str))
            && is_kotlin_std_annotation(ann, "WasExperimental")
    });
    if has_was_experimental {
        return None;
    }
    annotations
        .iter()
        .filter(|ann| {
            matches_target(ann.use_site.as_ref().map(crate::item_tree::Name::as_str))
                && is_kotlin_std_annotation(ann, "SinceKotlin")
        })
        .filter_map(|ann| {
            let arg = ann.arguments.iter().find(|arg| {
                arg.name
                    .as_ref()
                    .is_none_or(|name| name.as_str() == "version")
            })?;
            SinceKotlinVersion::parse(arg.string_value.as_deref()?)
        })
        .max()
}

fn binary_since_from(annotations: &[KotlinAnnotation]) -> Option<SinceKotlinVersion> {
    if annotations
        .iter()
        .any(|ann| ann.class == "kotlin.WasExperimental")
    {
        return None;
    }
    annotations
        .iter()
        .filter(|ann| ann.class == "kotlin.SinceKotlin")
        .filter_map(|ann| {
            let value = ann
                .arguments
                .iter()
                .find(|(name, _)| name == "version")
                .map(|(_, value)| value)?;
            let KotlinAnnotationValue::String(version) = value else {
                return None;
            };
            SinceKotlinVersion::parse(version)
        })
        .max()
}

#[cfg(test)]
mod tests {
    use smol_str::SmolStr;
    use vlie_common::KotlinVersion;
    use vlie_salsa::TestDb;
    use vlie_stubs::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue};

    use super::*;
    use crate::item_tree::{AnnotationArgument, Name};

    fn src_ann(
        qualifier: Option<&[&str]>,
        name: &str,
        use_site: Option<&str>,
        version: Option<&str>,
    ) -> Annotation {
        Annotation {
            name: Name::new(name),
            qualifier: qualifier.map(|q| q.iter().copied().map(Name::new).collect()),
            arguments: version
                .map(|v| {
                    vec![AnnotationArgument {
                        name: None,
                        class_literal: None,
                        enum_constant: None,
                        boolean: None,
                        number: None,
                        string_value: Some(SmolStr::new(v)),
                        elements: None,
                        annotation: None,
                    }]
                })
                .unwrap_or_default()
                .into_boxed_slice(),
            use_site: use_site.map(Name::new),
        }
    }

    #[test]
    fn source_since_kotlin_honors_qualifiers_use_sites_patch_and_was_experimental() {
        let plain = source_api_availability(&[src_ann(None, "SinceKotlin", None, Some("2.1"))]);
        assert_eq!(plain.property, Some(SinceKotlinVersion::new(2, 1, 0)));
        assert!(!plain.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(plain.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

        // Patch version 2.0.20 is newer than API 2.0, available at 2.1.
        let patched =
            source_api_availability(&[src_ann(None, "SinceKotlin", None, Some("2.0.20"))]);
        assert_eq!(patched.property, Some(SinceKotlinVersion::new(2, 0, 20)));
        assert!(!patched.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(patched.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

        let qualified = source_api_availability(&[src_ann(
            Some(&["kotlin"]),
            "SinceKotlin",
            None,
            Some("2.2"),
        )]);
        assert_eq!(qualified.property, Some(SinceKotlinVersion::new(2, 2, 0)));

        let foreign = source_api_availability(&[src_ann(
            Some(&["com", "example"]),
            "SinceKotlin",
            None,
            Some("2.3"),
        )]);
        assert_eq!(foreign, KotlinApiAvailability::ALWAYS);

        let was_exp = source_api_availability(&[
            src_ann(None, "SinceKotlin", None, Some("2.2")),
            src_ann(None, "WasExperimental", None, None),
        ]);
        assert_eq!(was_exp, KotlinApiAvailability::ALWAYS);

        // `@set:SinceKotlin("2.1")` blocks Write only; Read and Reference stay available.
        let setter_only = source_property_api_availability(
            &[src_ann(None, "SinceKotlin", Some("set"), Some("2.1"))],
            &[],
        );
        assert!(setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference));
        assert!(!setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Write));
        assert!(setter_only.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Write));

        // `@get:SinceKotlin("2.1")` blocks Read only; Write and Reference stay available.
        let getter_only = source_property_api_availability(
            &[src_ann(None, "SinceKotlin", Some("get"), Some("2.1"))],
            &[],
        );
        assert!(!getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Write));
        assert!(getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference));
    }

    #[test]
    fn binary_since_kotlin_combines_annotations_and_hidden_version_requirements() {
        let ann = KotlinAnnotation {
            class: SmolStr::new("kotlin.SinceKotlin"),
            arguments: vec![(
                SmolStr::new("version"),
                KotlinAnnotationValue::String(SmolStr::new("2.0.20")),
            )],
        };
        let avail = binary_api_availability(std::slice::from_ref(&ann), None);
        assert_eq!(avail.property, Some(SinceKotlinVersion::new(2, 0, 20)));
        assert!(!avail.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(avail.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

        let with_req = binary_api_availability(std::slice::from_ref(&ann), Some((2, 4, 1)));
        assert_eq!(with_req.property, Some(SinceKotlinVersion::new(2, 4, 1)));

        let was_exp = binary_api_availability(
            &[
                ann,
                KotlinAnnotation {
                    class: SmolStr::new("kotlin.WasExperimental"),
                    arguments: Vec::new(),
                },
            ],
            None,
        );
        assert_eq!(was_exp.property, None);
    }

    #[test]
    fn stdlib_builtins_and_classfile_declarations_expose_api_availability() {
        let Some(stdlib) = vlie_stubs::detect_kotlin_stdlib() else {
            if std::env::var_os("CI").is_some() {
                panic!("CI must provide kotlin-stdlib");
            }
            return;
        };
        let mut fixture = TestDb::new();
        let pool = vlie_salsa::ClasspathInput::new(
            fixture.db_mut(),
            std::sync::Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])]),
        );
        fixture.db_mut().set_classpath(pool);
        fixture.seal_workspace();
        let db = fixture.db();

        // `.kotlin_builtins` class declaration: `@SinceKotlin("2.1") class AtomicInt`.
        let atomic_int =
            crate::classpath_type_id(db, "kotlin.concurrent.atomics", "AtomicInt").unwrap();
        let atomic_decl = crate::type_decl(db, atomic_int);
        assert_eq!(
            atomic_decl.kotlin_api_availability(db).property,
            Some(SinceKotlinVersion::new(2, 1, 0))
        );

        // `.class` file facade callable: `@SinceKotlin("2.1") fun AtomicInteger.asKotlinAtomic()`.
        let members: Vec<_> = crate::classpath_package_members(
            db,
            ClassViewKey::POOL,
            "kotlin.concurrent.atomics",
            "asKotlinAtomic",
        )
        .collect();
        assert!(!members.is_empty());
        for (owner, index) in members {
            let decl = crate::type_decl(db, owner);
            assert_eq!(
                decl.member_kotlin_api_availability(db, index).property,
                Some(SinceKotlinVersion::new(2, 1, 0))
            );
        }
    }
}
