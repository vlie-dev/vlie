// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin API-version availability for declarations (`@SinceKotlin`,
//! `@WasExperimental`, hidden `API_VERSION` metadata requirements, and the
//! hidden level of `@Deprecated` and `@DeprecatedSinceKotlin`).

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{
    KotlinAccessor, KotlinAnnotation, KotlinAnnotationValue, KotlinProperty,
};
use vlie_core::{FileId, KotlinVersion};
use vlie_salsa::Db;

use crate::decl_queries::{ClassViewKey, ScopedTypeIndex, type_decl_in};
use vlie_item_tree::item_tree::{
    Annotation, AnnotationArgument, FileHeader, ImportItem, Item, Name, PropertyAccessor,
};
use vlie_item_tree::queries::{file_header, item_tree};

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
    /// `hidden_since` for the code that reads the declaration, which the
    /// getter of a property can have of its own.
    pub getter_hidden_since: Option<SinceKotlinVersion>,
    /// `hidden_since` for the code that assigns the declaration, which the
    /// setter of a property can have of its own.
    pub setter_hidden_since: Option<SinceKotlinVersion>,
}

impl KotlinApiAvailability {
    /// Available at every Kotlin API version.
    pub const ALWAYS: Self = Self {
        property: None,
        getter: None,
        setter: None,
        hidden_since: None,
        getter_hidden_since: None,
        setter_hidden_since: None,
    };

    /// Available from the API version `property` on, if any.
    const fn since(property: Option<SinceKotlinVersion>) -> Self {
        Self {
            property,
            ..Self::ALWAYS
        }
    }

    /// This availability with every use hidden from the API version
    /// `hidden_since` on, if any.
    const fn hidden_from(self, hidden_since: Option<SinceKotlinVersion>) -> Self {
        Self {
            hidden_since,
            getter_hidden_since: hidden_since,
            setter_hidden_since: hidden_since,
            ..self
        }
    }

    /// Combine two availability records, keeping the stricter bound on each
    /// slot.
    pub fn merge(self, other: Self) -> Self {
        let earlier = |a: Option<SinceKotlinVersion>, b: Option<SinceKotlinVersion>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        Self {
            property: self.property.max(other.property),
            getter: self.getter.max(other.getter),
            setter: self.setter.max(other.setter),
            hidden_since: earlier(self.hidden_since, other.hidden_since),
            getter_hidden_since: earlier(self.getter_hidden_since, other.getter_hidden_since),
            setter_hidden_since: earlier(self.setter_hidden_since, other.setter_hidden_since),
        }
    }

    /// Whether this declaration is available at `api_version` for `use_site`.
    pub fn available_at(self, api_version: KotlinVersion, use_site: KotlinApiUseSite) -> bool {
        let fits =
            |bound: Option<SinceKotlinVersion>| bound.is_none_or(|b| b.available_at(api_version));
        let (accessor, hidden_since) = match use_site {
            KotlinApiUseSite::Read => (self.getter, self.getter_hidden_since),
            KotlinApiUseSite::Write => (self.setter, self.setter_hidden_since),
            KotlinApiUseSite::Reference => (None, self.hidden_since),
        };
        fits(self.property)
            && fits(accessor)
            && !hidden_since.is_some_and(|since| since.available_at(api_version))
    }
}

/// API availability of a Kotlin class or type alias `file` declares, from its
/// annotations.
pub fn source_classifier_api_availability(
    db: &dyn Db,
    file: FileId,
    annotations: &[Annotation],
) -> KotlinApiAvailability {
    if annotations.is_empty() {
        return KotlinApiAvailability::ALWAYS;
    }
    let mut resolver = SourceAnnotationResolver::new(db, file);
    KotlinApiAvailability::since(resolver.since_for(annotations, is_whole_declaration))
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
    KotlinApiAvailability::since(resolver.since_for(annotations, is_whole_declaration)).hidden_from(
        resolver
            .deprecation(annotations, is_whole_declaration)
            .hidden_since(),
    )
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
    let whole = resolver.deprecation(annotations, is_whole_declaration);
    let declared = resolver
        .deprecation(annotations, |target| target == Some("property"))
        .or(|| whole);
    let mut accessor_hidden_since = |setter: bool| {
        let site = if setter { "set" } else { "get" };
        let own: &[Annotation] = accessors
            .iter()
            .find(|accessor| accessor.setter == setter)
            .map_or(&[], |accessor| &accessor.annotations);
        let own = resolver.deprecation(own, |target| target.is_none());
        own.or(|| resolver.deprecation(annotations, |target| target == Some(site)))
            .or(|| declared)
            .hidden_since()
    };
    KotlinApiAvailability {
        property,
        getter: getter_use_site.max(getter_accessor),
        setter: setter_use_site.max(setter_accessor),
        hidden_since: declared.hidden_since(),
        getter_hidden_since: accessor_hidden_since(false),
        setter_hidden_since: accessor_hidden_since(true),
    }
}

/// API availability of a binary Kotlin class or type alias from its
/// annotations and any hidden `API_VERSION` `VersionRequirement`.
pub fn binary_classifier_api_availability(
    annotations: &[KotlinAnnotation],
    hidden_api_since: Option<(u8, u8, u16)>,
) -> KotlinApiAvailability {
    KotlinApiAvailability::since(binary_since_from(annotations).max(
        hidden_api_since.map(|(major, minor, patch)| SinceKotlinVersion::new(major, minor, patch)),
    ))
}

/// API availability of a non-property binary Kotlin callable from its
/// annotations and any hidden `API_VERSION` `VersionRequirement`.
pub fn binary_api_availability(
    annotations: &[KotlinAnnotation],
    hidden_api_since: Option<(u8, u8, u16)>,
) -> KotlinApiAvailability {
    binary_classifier_api_availability(annotations, hidden_api_since)
        .hidden_from(binary_hidden_since(annotations))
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
    let declared = binary_deprecation(&property.annotations);
    let accessor_hidden_since = |accessor: Option<&KotlinAccessor>| {
        accessor
            .map_or(Deprecation::None, |own| {
                binary_deprecation(&own.annotations)
            })
            .or(|| declared)
            .hidden_since()
    };
    KotlinApiAvailability {
        property: prop_bound,
        getter,
        setter,
        hidden_since: declared.hidden_since(),
        getter_hidden_since: accessor_hidden_since(property.getter.as_ref()),
        setter_hidden_since: accessor_hidden_since(property.setter.as_ref()),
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

/// Whether the class `id` gives way to another declaration of its name in the
/// file `from`: the API version of `from` doesn't have it yet, or it is
/// deprecated at the hidden level.
pub fn class_gives_way<'db>(db: &'db dyn Db, from: FileId, id: vlie_salsa::TypeId<'db>) -> bool {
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

/// Whether `declared` availability and optional `hidden_since` cause a
/// declaration to give way to another of its name in `from`.
pub fn gives_way(
    db: &dyn Db,
    from: FileId,
    declared: KotlinApiAvailability,
    hidden_since: Option<SinceKotlinVersion>,
) -> bool {
    !declared.hidden_from(hidden_since).available_at(
        vlie_salsa::kotlin_api_version(db, from),
        KotlinApiUseSite::Read,
    )
}

#[cfg(feature = "test-utils")]
thread_local! {
    static IMPORT_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "test-utils")]
/// Reset the per-thread import visit counter.
pub fn reset_import_visits() {
    IMPORT_VISITS.with(|c| c.set(0));
}

#[cfg(feature = "test-utils")]
/// The number of imports visited by the instrumented reader.
pub fn import_visits() -> usize {
    IMPORT_VISITS.with(std::cell::Cell::get)
}

struct LoadedHeader {
    header: Arc<FileHeader>,
    /// The index of the first explicit named import bound to each simple name.
    named_imports: FxHashMap<Name, usize>,
    /// Non-`kotlin` star-imported packages, deduplicated in source order.
    star_packages: SmallVec<[SmolStr; 4]>,
    package: String,
}

/// Resolves Kotlin standard-library annotations for one source availability
/// query, loading `file_header` and scanning imports at most once.
struct SourceAnnotationResolver<'db> {
    db: &'db dyn Db,
    file: FileId,
    loaded: Option<Option<LoadedHeader>>,
    scoped_index: Option<ScopedTypeIndex<'db>>,
    default_std_unshadowed: FxHashMap<&'static str, bool>,
}

fn is_kotlin_package(path: &[Name]) -> bool {
    path.len() == 1 && path[0].as_str() == "kotlin"
}

fn load_header(db: &dyn Db, file: FileId) -> Option<LoadedHeader> {
    let source = db.lookup_file(file)?;
    // Import existence itself reads availability; use the raw header and
    // type index here, so resolving an annotation never re-enters it.
    let header = file_header(db, source);
    let mut named_imports: FxHashMap<Name, usize> = FxHashMap::default();
    let mut star_packages: SmallVec<[SmolStr; 4]> = SmallVec::new();
    for (index, import) in header.imports.iter().enumerate() {
        #[cfg(feature = "test-utils")]
        IMPORT_VISITS.with(|c| c.set(c.get() + 1));
        match import {
            ImportItem::Named { path, alias } => {
                if let Some(bound) = alias.as_ref().or_else(|| path.last()) {
                    named_imports.entry(bound.clone()).or_insert(index);
                }
            }
            ImportItem::Star { path } if !is_kotlin_package(path) => {
                let pkg: SmolStr = path
                    .iter()
                    .map(Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".")
                    .into();
                if !star_packages.contains(&pkg) {
                    star_packages.push(pkg);
                }
            }
            _ => {}
        }
    }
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
        named_imports,
        star_packages,
        package,
    })
}

impl LoadedHeader {
    /// The path of the explicit named import that binds `name`.
    fn named_import(&self, name: &Name) -> Option<&[Name]> {
        match self.header.imports.get(*self.named_imports.get(name)?)? {
            ImportItem::Named { path, .. } => Some(path),
            _ => None,
        }
    }
}

impl<'db> SourceAnnotationResolver<'db> {
    fn new(db: &'db dyn Db, file: FileId) -> Self {
        Self {
            db,
            file,
            loaded: None,
            scoped_index: None,
            default_std_unshadowed: FxHashMap::default(),
        }
    }

    fn header(&mut self) -> Option<&LoadedHeader> {
        let (db, file) = (self.db, self.file);
        self.loaded
            .get_or_insert_with(|| load_header(db, file))
            .as_ref()
    }

    /// Whether `annotation`, written in the Kotlin source `file`, names the
    /// standard library's annotation class `kotlin.<class>`.
    fn is_kotlin_std_annotation(&mut self, annotation: &Annotation, class: &'static str) -> bool {
        if let Some(qualifier) = &annotation.qualifier {
            return annotation.name.as_str() == class && is_kotlin_package(qualifier);
        }
        self.header();
        let Some(loaded) = self.loaded.as_ref().and_then(Option::as_ref) else {
            return false;
        };
        if let Some(path) = loaded.named_import(&annotation.name) {
            return matches!(path, [package @ .., target]
                if is_kotlin_package(package) && target.as_str() == class);
        }
        if annotation.name.as_str() != class {
            return false;
        }
        if loaded.package == "kotlin" {
            return true;
        }
        if let Some(&unshadowed) = self.default_std_unshadowed.get(class) {
            return unshadowed;
        }
        let db = self.db;
        let file = self.file;
        let index = self
            .scoped_index
            .get_or_insert_with(|| ScopedTypeIndex::new(db, file));
        let declares = |package: &str| {
            !index.lookup(package, class).is_empty()
                || crate::classpath_type_id_from(db, file, package, class).is_some()
        };
        let unshadowed =
            !declares(&loaded.package) && !loaded.star_packages.iter().any(|pkg| declares(pkg));
        self.default_std_unshadowed.insert(class, unshadowed);
        unshadowed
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

    /// The deprecation that the annotations at a use site `matches_target`
    /// accepts give. `@DeprecatedSinceKotlin` replaces the level `@Deprecated`
    /// states.
    fn deprecation(
        &mut self,
        annotations: &[Annotation],
        matches_target: impl Fn(Option<&str>) -> bool,
    ) -> Deprecation {
        let mut deprecated = None;
        let mut versioned = None;
        for ann in annotations {
            if !matches_target(ann.use_site.as_ref().map(Name::as_str)) {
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
        let Some(deprecated) = deprecated else {
            return Deprecation::None;
        };
        let hidden_since = match versioned {
            Some(versioned) => argument(versioned, "hiddenSince", 2)
                .and_then(|version| version.string_value.as_deref())
                .and_then(SinceKotlinVersion::parse),
            None => argument(deprecated, "level", 2)
                .and_then(|level| level.enum_constant.as_deref())
                .is_some_and(|entry| self.is_hidden_level(entry))
                .then_some(SinceKotlinVersion::new(0, 0, 0)),
        };
        hidden_since.map_or(Deprecation::Visible, Deprecation::HiddenSince)
    }

    /// An import can rename a bare entry but never the final segment of a
    /// qualified enum reference. kotlinc also takes a `HIDDEN` entry of
    /// another enum as hidden, even though its type is erroneous.
    fn is_hidden_level(&mut self, path: &[Name]) -> bool {
        match path {
            [entry] => {
                self.header()
                    .and_then(|header| header.named_import(entry))
                    .and_then(|path| path.last())
                    .unwrap_or(entry)
                    .as_str()
                    == "HIDDEN"
            }
            [.., entry] => entry.as_str() == "HIDDEN",
            [] => false,
        }
    }
}

/// The deprecation of a source declaration at one use site.
#[derive(Copy, Clone)]
enum Deprecation {
    None,
    Visible,
    HiddenSince(SinceKotlinVersion),
}

impl Deprecation {
    fn hidden_since(self) -> Option<SinceKotlinVersion> {
        match self {
            Self::HiddenSince(since) => Some(since),
            Self::None | Self::Visible => None,
        }
    }

    /// This deprecation, or `wider` where there is none: kotlinc reads the one
    /// of the nearest use site alone.
    fn or(self, wider: impl FnOnce() -> Self) -> Self {
        match self {
            Self::None => wider(),
            nearest => nearest,
        }
    }
}

/// The first API version at which the source declaration with `annotations`
/// gives its name up to another one, if any. A declaration is hidden as a
/// whole by an annotation with no use site or `@all:`: `@property:` and the
/// accessors' sites hide a property from the code that uses it only.
pub fn source_hidden_since(
    db: &dyn Db,
    file: FileId,
    annotations: &[Annotation],
) -> Option<SinceKotlinVersion> {
    if annotations.is_empty() {
        return None;
    }
    SourceAnnotationResolver::new(db, file)
        .deprecation(annotations, is_whole_declaration)
        .hidden_since()
}

/// Whether the use site `target` of an annotation is the whole declaration.
fn is_whole_declaration(target: Option<&str>) -> bool {
    matches!(target, None | Some("all"))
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

/// The first API version at which the class-file declaration with
/// `annotations` is hidden, if any.
pub fn binary_hidden_since(annotations: &[KotlinAnnotation]) -> Option<SinceKotlinVersion> {
    binary_deprecation(annotations).hidden_since()
}

fn binary_deprecation(annotations: &[KotlinAnnotation]) -> Deprecation {
    let annotation = |class: &str| annotations.iter().find(|ann| ann.class == class);
    let Some(deprecated) = annotation("kotlin.Deprecated") else {
        return Deprecation::None;
    };
    let hidden_since = match annotation("kotlin.DeprecatedSinceKotlin") {
        Some(versioned) => match binary_argument(versioned, "hiddenSince") {
            Some(KotlinAnnotationValue::String(version)) => SinceKotlinVersion::parse(version),
            _ => None,
        },
        None => matches!(
            binary_argument(deprecated, "level"),
            Some(KotlinAnnotationValue::Enum { entry, .. }) if entry == "HIDDEN"
        )
        .then_some(SinceKotlinVersion::new(0, 0, 0)),
    };
    hidden_since.map_or(Deprecation::Visible, Deprecation::HiddenSince)
}

fn binary_argument<'a>(
    annotation: &'a KotlinAnnotation,
    name: &str,
) -> Option<&'a KotlinAnnotationValue> {
    let mut arguments = annotation.arguments.iter();
    arguments
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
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
