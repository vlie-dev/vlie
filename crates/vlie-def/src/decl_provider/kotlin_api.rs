// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin API-version availability for declarations (`@SinceKotlin`,
//! `@WasExperimental`, hidden `API_VERSION` metadata requirements, and the
//! hidden level of `@Deprecated` and `@DeprecatedSinceKotlin`).

use std::sync::Arc;

use smallvec::SmallVec;
use vlie_common::{FileId, KotlinVersion};
use vlie_salsa::Db;
use vlie_stubs::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue, KotlinProperty};

use crate::decl_queries::{ClassViewKey, ScopedTypeIndex, resolve_type_id_from, type_decl_in};
use crate::declaration_resolver::class_named;
use crate::item_tree::{
    Annotation, AnnotationArgument, FileHeader, ImportItem, Item, MemberItem, Name,
    PropertyAccessor, TypeRef,
};
use crate::queries::{file_header, item_tree};
use crate::type_aliases::{TypeAliasLoc, aliased_type, source_alias_item, source_type_alias};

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
        if api_version.major() != self.major {
            api_version.major() > self.major
        } else if api_version.minor() != self.minor {
            api_version.minor() > self.minor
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
/// use site. A callable deprecated at the hidden level leaves resolution for
/// every use site from `hidden_since` on.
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
    /// First Kotlin API version that hides the declaration: `hiddenSince` of
    /// `@DeprecatedSinceKotlin`, or 0.0 for `@Deprecated(level = HIDDEN)`.
    pub hidden_since: Option<SinceKotlinVersion>,
}

impl KotlinApiAvailability {
    /// Available at every Kotlin API version.
    pub const ALWAYS: Self = Self {
        property: None,
        getter: None,
        setter: None,
        hidden_since: None,
    };

    /// Available from the API version `property` on, if any.
    const fn since(property: Option<SinceKotlinVersion>) -> Self {
        Self {
            property,
            ..Self::ALWAYS
        }
    }

    /// Combine two availability records, keeping the stricter bound on each
    /// slot.
    pub fn merge(self, other: Self) -> Self {
        Self {
            property: self.property.max(other.property),
            getter: self.getter.max(other.getter),
            setter: self.setter.max(other.setter),
            hidden_since: match (self.hidden_since, other.hidden_since) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }

    /// Whether this declaration is available at `api_version` for `use_site`.
    pub fn available_at(self, api_version: KotlinVersion, use_site: KotlinApiUseSite) -> bool {
        let fits =
            |bound: Option<SinceKotlinVersion>| bound.is_none_or(|b| b.available_at(api_version));
        if self
            .hidden_since
            .is_some_and(|since| since.available_at(api_version))
        {
            return false;
        }
        match use_site {
            KotlinApiUseSite::Read => fits(self.property) && fits(self.getter),
            KotlinApiUseSite::Write => fits(self.property) && fits(self.setter),
            KotlinApiUseSite::Reference => fits(self.property),
        }
    }
}

/// API availability of a Kotlin class or type alias `file` declares, from its
/// annotations.
pub(super) fn source_classifier_api_availability(
    db: &dyn Db,
    file: FileId,
    annotations: &[Annotation],
) -> KotlinApiAvailability {
    if annotations.is_empty() {
        return KotlinApiAvailability::ALWAYS;
    }
    let mut resolver = SourceAnnotationResolver::new(db, file);
    KotlinApiAvailability::since(
        resolver.since_for(annotations, |target| matches!(target, None | Some("all"))),
    )
}

/// API availability of a non-property Kotlin callable `file` declares, from
/// its annotations.
pub fn source_api_availability(
    db: &dyn Db,
    file: FileId,
    annotations: &[Annotation],
) -> KotlinApiAvailability {
    if annotations.is_empty() {
        return KotlinApiAvailability::ALWAYS;
    }
    let mut resolver = SourceAnnotationResolver::new(db, file);
    KotlinApiAvailability {
        property: resolver.since_for(annotations, |target| matches!(target, None | Some("all"))),
        hidden_since: resolver.hidden_since(annotations),
        ..KotlinApiAvailability::ALWAYS
    }
}

/// API availability of a Kotlin property `file` declares, from its
/// annotations and explicit accessors.
pub fn source_property_api_availability(
    db: &dyn Db,
    file: FileId,
    annotations: &[Annotation],
    accessors: &[PropertyAccessor],
) -> KotlinApiAvailability {
    if annotations.is_empty() && accessors.iter().all(|a| a.annotations.is_empty()) {
        return KotlinApiAvailability::ALWAYS;
    }
    let mut resolver = SourceAnnotationResolver::new(db, file);
    let property = resolver.since_for(annotations, |target| {
        target.is_none() || matches!(target, Some("property" | "all"))
    });
    let getter_use_site = resolver.since_for(annotations, |target| target == Some("get"));
    let setter_use_site = resolver.since_for(annotations, |target| target == Some("set"));
    let getter_accessor = accessors
        .iter()
        .find(|a| !a.setter)
        .and_then(|a| resolver.since_for(&a.annotations, |target| target.is_none()));
    let setter_accessor = accessors
        .iter()
        .find(|a| a.setter)
        .and_then(|a| resolver.since_for(&a.annotations, |target| target.is_none()));
    KotlinApiAvailability {
        property,
        getter: getter_use_site.max(getter_accessor),
        setter: setter_use_site.max(setter_accessor),
        hidden_since: resolver.hidden_since(annotations),
    }
}

/// API availability of a binary Kotlin class or type alias from its
/// annotations and any hidden `API_VERSION` `VersionRequirement`.
pub(super) fn binary_classifier_api_availability(
    annotations: &[KotlinAnnotation],
    hidden_api_since: Option<(u8, u8, u16)>,
) -> KotlinApiAvailability {
    KotlinApiAvailability::since(binary_since_from(annotations).max(
        hidden_api_since.map(|(major, minor, patch)| SinceKotlinVersion::new(major, minor, patch)),
    ))
}

/// API availability of a non-property binary Kotlin callable from its
/// annotations and any hidden `API_VERSION` `VersionRequirement`.
pub(super) fn binary_api_availability(
    annotations: &[KotlinAnnotation],
    hidden_api_since: Option<(u8, u8, u16)>,
) -> KotlinApiAvailability {
    KotlinApiAvailability {
        hidden_since: binary_hidden_since(annotations),
        ..binary_classifier_api_availability(annotations, hidden_api_since)
    }
}

/// API availability of a binary Kotlin property from its annotations,
/// accessor annotations, and hidden `API_VERSION` `VersionRequirement`.
pub(super) fn binary_property_api_availability(property: &KotlinProperty) -> KotlinApiAvailability {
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
        hidden_since: binary_hidden_since(&property.annotations),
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
        Some(Item::Function(f)) => source_api_availability(db, file, &f.annotations),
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
        Some(Item::Property(p)) => {
            source_property_api_availability(db, file, &p.annotations, &p.accessors)
        }
        _ => KotlinApiAvailability::ALWAYS,
    }
}

/// API availability of the Kotlin typealias `loc` by its own annotations.
fn declared_alias_api_availability<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> KotlinApiAvailability {
    match loc {
        TypeAliasLoc::Source { file, item_index } => source_type_alias(db, file, item_index)
            .map_or(KotlinApiAvailability::ALWAYS, |alias| {
                source_classifier_api_availability(db, file, &alias.annotations)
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
                Some(MemberItem::TypeAlias(alias)) => {
                    source_classifier_api_availability(db, file, &alias.annotations)
                }
                _ => KotlinApiAvailability::ALWAYS,
            }
        }
        TypeAliasLoc::Library { facade, index } => {
            let decl = type_decl_in(db, ClassViewKey::of_file(db, from), facade);
            decl.kotlin_type_aliases().get(index as usize).map_or(
                KotlinApiAvailability::ALWAYS,
                |alias| {
                    binary_classifier_api_availability(&alias.annotations, alias.hidden_api_since)
                },
            )
        }
    }
}

/// Whether the class `id` gives way to another declaration of its name in the
/// file `from`: the API version of `from` doesn't have it yet, or it is
/// deprecated at the hidden level.
pub(crate) fn class_gives_way<'db>(
    db: &'db dyn Db,
    from: FileId,
    id: vlie_salsa::TypeId<'db>,
) -> bool {
    let decl = type_decl_in(db, ClassViewKey::of_file(db, from), id);
    let hidden_since = match id.origin(db) {
        vlie_salsa::DeclOrigin::Source(file)
            if db
                .lookup_file(file)
                .is_some_and(|source| source.language(db).is_kotlin()) =>
        {
            source_hidden_since(db, file, &decl.annotations(db))
        }
        _ => decl
            .kotlin_class_info()
            .and_then(|info| binary_hidden_since(&info.annotations)),
    };
    gives_way(db, from, decl.kotlin_api_availability(db), hidden_since)
}

/// [`class_gives_way`] for the typealias `loc`, by its own annotations.
pub(crate) fn type_alias_gives_way<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> bool {
    let hidden_since = match loc {
        TypeAliasLoc::Source { .. } | TypeAliasLoc::Member { .. } => source_alias_item(db, loc)
            .and_then(|(file, alias)| source_hidden_since(db, file, &alias.annotations)),
        TypeAliasLoc::Library { facade, index } => {
            type_decl_in(db, ClassViewKey::of_file(db, from), facade)
                .kotlin_type_aliases()
                .get(index as usize)
                .and_then(|alias| binary_hidden_since(&alias.annotations))
        }
    };
    gives_way(
        db,
        from,
        declared_alias_api_availability(db, from, loc),
        hidden_since,
    )
}

fn gives_way(
    db: &dyn Db,
    from: FileId,
    declared: KotlinApiAvailability,
    hidden_since: Option<SinceKotlinVersion>,
) -> bool {
    !KotlinApiAvailability {
        hidden_since,
        ..declared
    }
    .available_at(
        vlie_salsa::kotlin_api_version(db, from),
        KotlinApiUseSite::Read,
    )
}

/// API availability of a Kotlin `typealias` declaration (source or library),
/// combining the alias's own bound with the availability of the expanded
/// target classifier.
pub fn type_alias_api_availability<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> KotlinApiAvailability {
    let own = declared_alias_api_availability(db, from, loc);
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
    if let Some(tid) = class_named(db, crate::TypeScope::in_classes(db, from, &[]), ty) {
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

struct LoadedHeader {
    header: Arc<FileHeader>,
    /// Indices into `header.imports` of aliased `kotlin.*` imports.
    aliased_kotlin_imports: SmallVec<[usize; 2]>,
    package: String,
}

/// Resolves Kotlin standard-library annotations for one source availability
/// query, loading `file_header` and scanning imports at most once.
struct SourceAnnotationResolver<'db> {
    db: &'db dyn Db,
    file: FileId,
    loaded: Option<Option<LoadedHeader>>,
}

fn is_kotlin_package(path: &[Name]) -> bool {
    path.len() == 1 && path[0].as_str() == "kotlin"
}

impl<'db> SourceAnnotationResolver<'db> {
    fn new(db: &'db dyn Db, file: FileId) -> Self {
        Self {
            db,
            file,
            loaded: None,
        }
    }

    fn loaded_header(&mut self) -> Option<&LoadedHeader> {
        let db = self.db;
        let file = self.file;
        self.loaded
            .get_or_insert_with(|| {
                let source = db.lookup_file(file)?;
                // Import existence itself reads availability; use the raw header and
                // type index here, so resolving an annotation never re-enters it.
                let header = file_header(db, source);
                let aliased_kotlin_imports = header
                    .imports
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, import)| match import {
                        ImportItem::Named {
                            path,
                            alias: Some(_),
                        } if path.len() == 2 && is_kotlin_package(&path[..1]) => Some(idx),
                        _ => None,
                    })
                    .collect();
                let package = header
                    .package
                    .as_ref()
                    .map(|p| {
                        p.segments()
                            .iter()
                            .map(Name::as_str)
                            .collect::<Vec<_>>()
                            .join(".")
                    })
                    .unwrap_or_default();
                Some(LoadedHeader {
                    header,
                    aliased_kotlin_imports,
                    package,
                })
            })
            .as_ref()
    }

    /// Whether `annotation`, written in the Kotlin source `file`, names the
    /// standard library's annotation class `kotlin.<class>`.
    fn is_kotlin_std_annotation(&mut self, annotation: &Annotation, class: &str) -> bool {
        if let Some(qualifier) = &annotation.qualifier {
            return annotation.name.as_str() == class && is_kotlin_package(qualifier);
        }
        let db = self.db;
        let file = self.file;
        let name = annotation.name.as_str();
        let Some(loaded) = self.loaded_header() else {
            return false;
        };
        let matches_alias = loaded.aliased_kotlin_imports.iter().any(|&idx| {
            matches!(
                &loaded.header.imports[idx],
                ImportItem::Named {
                    path,
                    alias: Some(alias),
                } if alias.as_str() == name && path[1].as_str() == class
            )
        });
        if name != class && !matches_alias {
            return false;
        }
        for import in loaded.header.imports.iter() {
            if let ImportItem::Named { path, alias } = import
                && alias
                    .as_ref()
                    .or_else(|| path.last())
                    .is_some_and(|n| n.as_str() == name)
            {
                return path.len() == 2
                    && is_kotlin_package(&path[..1])
                    && path[1].as_str() == class;
            }
        }
        if name != class {
            return false;
        }
        if loaded.package == "kotlin" {
            return true;
        }
        let index = ScopedTypeIndex::new(db, file);
        let declares = |package: &str| {
            !index.lookup(package, name).is_empty()
                || crate::classpath_type_id_from(db, file, package, name).is_some()
        };
        if declares(&loaded.package) {
            return false;
        }
        // Written star imports take precedence over the default Kotlin imports.
        for import in loaded.header.imports.iter() {
            if let ImportItem::Star { path } = import
                && !is_kotlin_package(path)
                && declares(&path.iter().map(Name::as_str).collect::<Vec<_>>().join("."))
            {
                return false;
            }
        }
        true
    }

    fn since_for(
        &mut self,
        annotations: &[Annotation],
        matches_target: impl Fn(Option<&str>) -> bool,
    ) -> Option<SinceKotlinVersion> {
        let has_was_experimental = annotations.iter().any(|ann| {
            matches_target(ann.use_site.as_ref().map(Name::as_str))
                && self.is_kotlin_std_annotation(ann, "WasExperimental")
        });
        if has_was_experimental {
            return None;
        }
        let mut best: Option<SinceKotlinVersion> = None;
        for ann in annotations {
            if !matches_target(ann.use_site.as_ref().map(Name::as_str))
                || !self.is_kotlin_std_annotation(ann, "SinceKotlin")
            {
                continue;
            }
            let Some(arg) = ann.arguments.iter().find(|arg| {
                arg.name
                    .as_ref()
                    .is_none_or(|name| name.as_str() == "version")
            }) else {
                continue;
            };
            if let Some(version) = arg
                .string_value
                .as_deref()
                .and_then(SinceKotlinVersion::parse)
            {
                best = best.max(Some(version));
            }
        }
        best
    }

    /// The first API version that hides a source callable deprecated at the
    /// hidden level. `@DeprecatedSinceKotlin` replaces the level `@Deprecated`
    /// states.
    fn hidden_since(&mut self, annotations: &[Annotation]) -> Option<SinceKotlinVersion> {
        let mut deprecated = None;
        let mut versioned = None;
        for ann in annotations {
            if !matches!(
                ann.use_site.as_ref().map(Name::as_str),
                None | Some("property" | "all")
            ) {
                continue;
            }
            if deprecated.is_none() && self.is_kotlin_std_annotation(ann, "Deprecated") {
                deprecated = Some(ann);
            } else if versioned.is_none()
                && self.is_kotlin_std_annotation(ann, "DeprecatedSinceKotlin")
            {
                versioned = Some(ann);
            }
        }
        let deprecated = deprecated?;
        if let Some(versioned) = versioned {
            return SinceKotlinVersion::parse(
                argument(versioned, "hiddenSince", 2)?
                    .string_value
                    .as_deref()?,
            );
        }
        (argument(deprecated, "level", 2)?
            .enum_constant
            .as_ref()?
            .as_str()
            == "HIDDEN")
            .then_some(SinceKotlinVersion::new(0, 0, 0))
    }
}

/// The first API version that hides a source callable deprecated at the
/// hidden level. `@DeprecatedSinceKotlin` replaces the level `@Deprecated`
/// states.
fn source_hidden_since(
    db: &dyn Db,
    file: FileId,
    annotations: &[Annotation],
) -> Option<SinceKotlinVersion> {
    if annotations.is_empty() {
        return None;
    }
    SourceAnnotationResolver::new(db, file).hidden_since(annotations)
}

/// The argument of `annotation` for its parameter `name`, the one at
/// `position`.
fn argument<'a>(
    annotation: &'a Annotation,
    name: &str,
    position: usize,
) -> Option<&'a AnnotationArgument> {
    annotation
        .arguments
        .iter()
        .enumerate()
        .find_map(|(index, arg)| {
            arg.name
                .as_ref()
                .map_or(index == position, |key| key.as_str() == name)
                .then_some(arg)
        })
}

/// The first API version that hides a binary callable deprecated at the
/// hidden level.
fn binary_hidden_since(annotations: &[KotlinAnnotation]) -> Option<SinceKotlinVersion> {
    let argument = |class: &str, name: &str| {
        let annotation = annotations.iter().find(|ann| ann.class == class)?;
        annotation
            .arguments
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    if !annotations
        .iter()
        .any(|ann| ann.class == "kotlin.Deprecated")
    {
        return None;
    }
    if annotations
        .iter()
        .any(|ann| ann.class == "kotlin.DeprecatedSinceKotlin")
    {
        let KotlinAnnotationValue::String(version) =
            argument("kotlin.DeprecatedSinceKotlin", "hiddenSince")?
        else {
            return None;
        };
        return SinceKotlinVersion::parse(version);
    }
    matches!(
        argument("kotlin.Deprecated", "level")?,
        KotlinAnnotationValue::Enum { entry, .. } if entry == "HIDDEN"
    )
    .then_some(SinceKotlinVersion::new(0, 0, 0))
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
        let (fixture, source) = TestDb::single_kotlin("");
        let db = fixture.db();
        let file = source.file_id(db);
        let plain =
            source_api_availability(db, file, &[src_ann(None, "SinceKotlin", None, Some("2.1"))]);
        assert_eq!(plain.property, Some(SinceKotlinVersion::new(2, 1, 0)));
        assert!(!plain.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(plain.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

        // Patch version 2.0.20 is newer than API 2.0, available at 2.1.
        let patched = source_api_availability(
            db,
            file,
            &[src_ann(None, "SinceKotlin", None, Some("2.0.20"))],
        );
        assert_eq!(patched.property, Some(SinceKotlinVersion::new(2, 0, 20)));
        assert!(!patched.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(patched.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Read));

        let qualified = source_api_availability(
            db,
            file,
            &[src_ann(Some(&["kotlin"]), "SinceKotlin", None, Some("2.2"))],
        );
        assert_eq!(qualified.property, Some(SinceKotlinVersion::new(2, 2, 0)));

        let foreign = source_api_availability(
            db,
            file,
            &[src_ann(
                Some(&["com", "example"]),
                "SinceKotlin",
                None,
                Some("2.3"),
            )],
        );
        assert_eq!(foreign, KotlinApiAvailability::ALWAYS);

        let was_exp = source_api_availability(
            db,
            file,
            &[
                src_ann(None, "SinceKotlin", None, Some("2.2")),
                src_ann(None, "WasExperimental", None, None),
            ],
        );
        assert_eq!(was_exp, KotlinApiAvailability::ALWAYS);

        // `@set:SinceKotlin("2.1")` blocks Write only; Read and Reference stay available.
        let setter_only = source_property_api_availability(
            db,
            file,
            &[src_ann(None, "SinceKotlin", Some("set"), Some("2.1"))],
            &[],
        );
        assert!(setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference));
        assert!(!setter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Write));
        assert!(setter_only.available_at(KotlinVersion::V2_1, KotlinApiUseSite::Write));

        // `@get:SinceKotlin("2.1")` blocks Read only; Write and Reference stay available.
        let getter_only = source_property_api_availability(
            db,
            file,
            &[src_ann(None, "SinceKotlin", Some("get"), Some("2.1"))],
            &[],
        );
        assert!(!getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Read));
        assert!(getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Write));
        assert!(getter_only.available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference));
    }

    #[test]
    fn annotation_facts_gate_properties_and_preserve_experimental_apis() {
        let (fixture, source) = TestDb::single_kotlin(
            r#"
            import kotlin.Deprecated as Old
            @kotlin.Deprecated("old", level = DeprecationLevel.HIDDEN)
            val hidden: Long = 1L
            @Old("old", level = DeprecationLevel.HIDDEN)
            val hiddenByAlias: Long = 1L
            @Deprecated("old", level = DeprecationLevel.ERROR)
            val deprecated: Long = 1L
            @kotlin.SinceKotlin("2.1")
            val future: Long = 1L
            @kotlin.SinceKotlin("2.1")
            @kotlin.WasExperimental(Marker::class)
            val experimental: Long = 1L
        "#,
        );
        let db = fixture.db();
        let file = source.file_id(db);
        let actual: Vec<_> = item_tree(db, source)
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Property(property) => Some(property),
                _ => None,
            })
            .map(|property| {
                source_property_api_availability(
                    db,
                    file,
                    &property.annotations,
                    &property.accessors,
                )
                .available_at(KotlinVersion::V2_0, KotlinApiUseSite::Reference)
            })
            .collect();
        assert_eq!(actual, [false, false, true, false, true]);
    }

    #[test]
    fn an_annotation_class_of_the_file_hides_nothing() {
        let (mut fixture, source) = TestDb::single_kotlin(
            r#"
            package p
            annotation class Deprecated(val message: String, val level: DeprecationLevel)
            @Deprecated("old", level = DeprecationLevel.HIDDEN)
            val kept: Long = 1L
        "#,
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let Some(Item::Property(kept)) = item_tree(db, source).items.last() else {
            panic!("the property `kept`");
        };
        assert_eq!(
            source_property_api_availability(
                db,
                source.file_id(db),
                &kept.annotations,
                &kept.accessors,
            ),
            KotlinApiAvailability::ALWAYS
        );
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
