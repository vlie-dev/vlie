// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a written type names through its file's imports.
//!
//! A body reads the file's [`FileImportMap`], which resolves every import. A
//! class header can't: the map resolves the members of each static import,
//! which walks class hierarchies, so two files that import a static member of
//! each other would make a header depend on itself. A header reads the
//! imports as written and resolves the one that binds the name it looks for,
//! through the same path walks and tiers.

use std::borrow::Cow;
use std::sync::Arc;

use smallvec::SmallVec;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_declaration_index::{ClassViewKey, ScopedTypeIndex};
use vlie_item_tree::{FileHeader, ImportItem, Name, PackageName, TypeRef};
use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use crate::import_map::{self, FileImportMap};
use crate::types::{ImportTarget, StarImport, StarImportSource};

/// The imports of a file as it writes them.
pub(crate) struct HeaderScope {
    source: SourceFile,
    language: Language,
    header: Arc<FileHeader>,
}

impl HeaderScope {
    /// The header of `file`, `None` when no file has the id.
    pub(crate) fn of(db: &dyn Db, file: FileId) -> Option<Self> {
        let source = db.lookup_file(file)?;
        Some(Self {
            source,
            language: source.language(db),
            header: vlie_item_tree::queries::file_header(db, source),
        })
    }

    pub(crate) fn file(&self) -> FileId {
        self.header.file
    }

    /// The view a header reads other classes in. It is always the declared
    /// one: a JVM projection resolves its own supertypes through headers.
    pub(crate) fn view<'db>(&self, db: &'db dyn Db) -> ClassViewKey<'db> {
        ClassViewKey::of_file(db, self.file()).declared()
    }

    pub(crate) fn is_kotlin(&self) -> bool {
        self.language.is_kotlin()
    }
}

/// The imports a type name resolves through.
#[derive(Copy, Clone)]
pub(crate) enum TypeImports<'a, 'db> {
    Map(&'a FileImportMap<'db>),
    Header(&'a HeaderScope),
}

/// The on-demand imports of a file, by the order a name searches them in.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Tier {
    /// Those the file writes.
    Written,
    /// Those the language adds. In Java no on-demand import shadows another
    /// (JLS 6.4.1), so this and [`Self::Written`] answer together. In Kotlin
    /// each import outranks the ones after it.
    Implicit,
    /// The packages of module imports, which a type-import-on-demand
    /// shadows.
    Module,
}

impl<'a, 'db> TypeImports<'a, 'db> {
    /// The file whose imports the lookup reads.
    pub(crate) fn file(self) -> FileId {
        match self {
            Self::Map(map) => map.file,
            Self::Header(scope) => scope.file(),
        }
    }

    /// The view the walk through a type's members reads.
    pub(crate) fn view(self, db: &'db dyn Db) -> ClassViewKey<'db> {
        match self {
            Self::Map(map) => ClassViewKey::of_file(db, map.file),
            Self::Header(scope) => scope.view(db),
        }
    }

    /// The language of the importing file.
    pub(crate) fn language(self) -> Language {
        match self {
            Self::Map(map) => map.language,
            Self::Header(scope) => scope.language,
        }
    }

    fn package(self) -> SmolStr {
        match self {
            Self::Map(map) => &map.package,
            Self::Header(scope) => &scope.header.package,
        }
        .as_ref()
        .map(dotted_package)
        .unwrap_or_default()
    }

    /// The type a Java single import binds to `name`, the first that names one.
    fn single_import(self, db: &'db dyn Db, name: &str) -> Option<TypeId<'db>> {
        let scope = match self {
            Self::Map(map) => {
                return map
                    .explicit
                    .get(name)?
                    .iter()
                    .find_map(|target| match target {
                        ImportTarget::Type(class) => Some(*class),
                        _ => None,
                    });
            }
            Self::Header(scope) => scope,
        };
        let index = ScopedTypeIndex::new(db, scope.file());
        scope.header.imports.iter().find_map(|import| match import {
            ImportItem::Named { path, alias } => {
                if alias.as_ref().or(path.last())?.as_str() != name {
                    return None;
                }
                import_map::resolve_java_import_owner(db, path, &index, scope.file())
                    .map(|(class, _)| class)
            }
            // A member type is a static member too (JLS 7.5.3).
            ImportItem::StaticNamed {
                path,
                member,
                alias,
            } => {
                if alias.as_ref().unwrap_or(member).as_str() != name {
                    return None;
                }
                let (owner, _) = import_map::static_star_owner(db, scope.language, path, &index)?;
                crate::resolve_nested_type_in(db, self.view(db), owner, member.as_str()).type_id()
            }
            ImportItem::Star { .. } | ImportItem::StaticStar { .. } | ImportItem::Module { .. } => {
                None
            }
        })
    }

    fn on_demand(self, db: &'db dyn Db, tier: Tier) -> Cow<'a, [StarImport<'db>]> {
        let scope = match self {
            Self::Map(map) => {
                let split = map.first_implicit.min(map.on_demand.len());
                let (written, implicit) = map.on_demand.split_at(split);
                return Cow::Borrowed(match tier {
                    Tier::Written => written,
                    Tier::Implicit => implicit,
                    Tier::Module => &map.module_on_demand,
                });
            }
            Self::Header(scope) => scope,
        };
        let imports = scope.header.imports.iter();
        let mut found = Vec::new();
        match tier {
            Tier::Written => {
                let index = ScopedTypeIndex::new(db, scope.file());
                found.extend(imports.filter_map(|import| match import {
                    ImportItem::Star { path } => {
                        import_map::star_path(db, scope.language, path, &index).import(path)
                    }
                    ImportItem::StaticStar { path } => {
                        import_map::static_star_owner(db, scope.language, path, &index).map(
                            |(owner, _)| StarImport {
                                source: StarImportSource::Static(owner),
                            },
                        )
                    }
                    _ => None,
                }));
            }
            Tier::Implicit => import_map::append_implicit_imports(
                scope.language,
                vlie_salsa::target_platform_of(db, scope.file()),
                &mut found,
            ),
            Tier::Module => {
                for import in imports {
                    if let ImportItem::Module { name, .. } = import {
                        let module = name.iter().map(Name::as_str).collect::<Vec<_>>().join(".");
                        import_map::push_module_packages(db, scope.file(), &module, &mut found);
                    }
                }
                if scope.language == Language::Java && is_compact_file(db, scope.source) {
                    import_map::push_module_packages(db, scope.file(), "java.base", &mut found);
                }
            }
        }
        Cow::Owned(found)
    }
}

/// Whether `file` is a compact compilation unit. The answer rarely changes,
/// so what reads it stays valid across edits to the file's declarations.
#[salsa::tracked(returns(copy))]
fn is_compact_file(db: &dyn Db, file: SourceFile) -> bool {
    import_map::is_compact_unit(vlie_item_tree::queries::item_tree(db, file))
}

fn dotted_package(package: &PackageName) -> SmolStr {
    let segments: Vec<&str> = package.segments().iter().map(Name::as_str).collect();
    SmolStr::from(segments.join("."))
}

/// Resolve a `TypeRef` to a `TypeId` using the file import map and workspace index.
///
/// A name resolves to its class and a function type to the `FunctionN` it is.
/// All other variants (primitives, arrays, wildcards) return `None` — these need type
/// inference to produce a `TypeId`.
pub fn resolve_type_ref_to_id<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    class_named_in_file(db, TypeImports::Map(file_import_map), type_ref)
}

/// The class `type_ref` names through `imports`, outside any class of the
/// file.
pub(crate) fn class_named_in_file<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    class_named_in_file_bounded(db, imports, type_ref, 0)
}

/// The class `type_ref` names through `imports`, resolving any Kotlin
/// typealias parameter arguments through `resolve_arg` so enclosing class
/// scopes are preserved across alias expansion.
pub(crate) fn class_named_in_file_with_args<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    type_ref: &TypeRef,
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    class_named_in_file_inner(db, imports, type_ref, depth, resolve_arg)
}

fn class_named_in_file_bounded<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    type_ref: &TypeRef,
    depth: usize,
) -> Option<TypeId<'db>> {
    class_named_in_file_inner(db, imports, type_ref, depth, &|arg, next_depth| {
        class_named_in_file_bounded(db, imports, arg, next_depth)
    })
}

fn class_named_in_file_inner<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    type_ref: &TypeRef,
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    let file = imports.file();
    if let Some(TypeRef::Named { name, .. }) = type_ref.function_class() {
        return vlie_declaration_index::kotlin_builtin_type_id_from(db, file, name.as_str());
    }
    let type_ref = type_ref.unannotated();
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = type_ref
    else {
        return None;
    };
    if name.as_str().is_empty() {
        return None;
    }
    if imports.language().is_kotlin() {
        let custom_imports = match imports {
            TypeImports::Map(map) => map.custom_imports.as_deref(),
            TypeImports::Header(_) => None,
        };
        let scope = vlie_declarations_kotlin::ClassifierScope {
            file,
            enclosing: &[],
            type_params: &[],
            header: None,
            type_parameters: vlie_declaration_index::TypeParameterScope::for_file(db, file),
        };
        return match vlie_declarations_kotlin::resolve_kotlin_classifier_with_imports(
            db,
            scope,
            custom_imports,
            qualifier,
            name,
        ) {
            vlie_declarations_kotlin::ClassifierLookup::Class { type_id, .. } => Some(type_id),
            vlie_declarations_kotlin::ClassifierLookup::Alias(loc) => {
                resolved_alias_loc_class(db, imports, loc, type_args, depth + 1, resolve_arg)
            }
            vlie_declarations_kotlin::ClassifierLookup::Ambiguous
            | vlie_declarations_kotlin::ClassifierLookup::Unresolved
            | vlie_declarations_kotlin::ClassifierLookup::LexicalTypeParam { .. }
            | vlie_declarations_kotlin::ClassifierLookup::EnclosingTypeParam { .. } => None,
        };
    }
    let Some((head, rest)) = qualifier.split_first() else {
        return simple_class(db, imports, name.as_str());
    };
    // A type in scope obscures a package of its name (JLS 6.4.2), so the
    // first segment is a package only when it names no type, and a member the
    // type lacks names nothing.
    let head = TypeRef::named([], head.clone());
    if let Some(start) = class_named_in_file_inner(db, imports, &head, depth + 1, resolve_arg) {
        let view = imports.view(db);
        return rest.iter().chain([name]).try_fold(start, |owner, segment| {
            crate::resolve_nested_type_in(db, view, owner, segment.as_str()).type_id()
        });
    }
    class_at_path(db, file, qualifier, name)
}

/// Resolve the nominal class [`TypeId`] denoted by the expanded Kotlin
/// typealias `loc` applied to `use_args`, preserving the declaring view's
/// resolved class identity instead of re-resolving projected text in the use
/// site's view.
pub(crate) fn resolved_alias_loc_class<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    loc: vlie_declaration_index::TypeAliasLoc<'db>,
    use_args: &[TypeRef],
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    let expanded = vlie_declarations_kotlin::expanded_alias_decl(db, imports.file(), loc)?;
    resolved_expanded_type_class(
        db,
        imports,
        expanded.body.as_ref(),
        use_args,
        depth,
        resolve_arg,
    )
}

fn resolved_expanded_type_class<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    ty: &vlie_declarations_kotlin::ExpandedAliasType<'db>,
    use_args: &[TypeRef],
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    match ty {
        vlie_declarations_kotlin::ExpandedAliasType::Class { type_id, .. } => Some(*type_id),
        vlie_declarations_kotlin::ExpandedAliasType::Function(func) => {
            let arity =
                func.context.len() + usize::from(func.receiver.is_some()) + func.params.len();
            let prefix = if func.suspend {
                "SuspendFunction"
            } else {
                "Function"
            };
            let name = format_smolstr!("{prefix}{arity}");
            vlie_declaration_index::kotlin_builtin_type_id_from(db, imports.file(), &name)
        }
        vlie_declarations_kotlin::ExpandedAliasType::DefinitelyNonNull(inner) => {
            resolved_expanded_type_class(db, imports, inner.as_ref(), use_args, depth, resolve_arg)
        }
        vlie_declarations_kotlin::ExpandedAliasType::AliasParam { index, .. } => {
            let arg = use_args.get(usize::from(*index))?;
            resolve_arg(arg, depth + 1)
        }
        vlie_declarations_kotlin::ExpandedAliasType::EnclosingTypeParam { .. }
        | vlie_declarations_kotlin::ExpandedAliasType::Array { .. }
        | vlie_declarations_kotlin::ExpandedAliasType::Primitive(_)
        | vlie_declarations_kotlin::ExpandedAliasType::Intersection(_)
        | vlie_declarations_kotlin::ExpandedAliasType::Error(_) => None,
    }
}

/// The class an expanded typealias's type is. An alias names every class it
/// resolved by its qualified name, so no import and no other alias of `file`
/// takes part.
pub fn aliased_class<'db>(db: &'db dyn Db, file: FileId, aliased: &TypeRef) -> Option<TypeId<'db>> {
    if let Some(TypeRef::Named { name, .. }) = aliased.function_class() {
        return vlie_declaration_index::kotlin_builtin_type_id_from(db, file, name.as_str());
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = aliased.unannotated()
    else {
        return None;
    };
    class_at_path(db, file, qualifier, name)
}

/// The class of the fully qualified name `qualifier.name`: a package, a
/// top-level type of it, then a chain of member types.
fn class_at_path<'db>(
    db: &'db dyn Db,
    file: FileId,
    qualifier: &[Name],
    name: &Name,
) -> Option<TypeId<'db>> {
    let package: Vec<&str> = qualifier.iter().map(Name::as_str).collect();
    let package = package.join(".");
    vlie_declaration_index::resolve_type_id_from(db, file, &package, name.as_str())
        .or_else(|| {
            let path: Vec<Name> = qualifier.iter().chain([name]).cloned().collect();
            import_map::resolve_nested_type_path(db, &path, file).map(|(class, _)| class)
        })
        // Without the standard library its core types are modeled.
        .or_else(|| {
            vlie_declaration_index::kotlin_builtin_type_id_from(db, file, name.as_str())
                .filter(|class| class.fqn(db).package == package)
        })
}

/// The class the Java simple name `name` names through `imports`: a single
/// import, then the file's package, then the on-demand imports.
fn simple_class<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let file = imports.file();
    if let Some(class) = imports.single_import(db, name) {
        return Some(class);
    }
    if let Some(class) = vlie_declaration_index::resolve_type_id_from(db, file, &imports.package(), name) {
        return Some(class);
    }
    // JLS 6.4.1: no on-demand import shadows another, so the tier answers only
    // when every type it makes visible under the name is the same one; two
    // different ones leave the name unresolved, and the use reports `J06003`.
    match on_demand_in(db, imports, name).as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// Every type the on-demand tier makes visible under the simple name
/// `name_str`: the accessible top-level types of each imported package, the
/// implicit `java.lang` among them, and the member types of each
/// static-import-on-demand owner, once each, in import order.
///
/// Java collects the whole tier, because two different types here make a
/// use of the name ambiguous (JLS 7.5.2); Kotlin keeps the first, because its
/// default imports are ordered by priority.
pub fn on_demand_types<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    name_str: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    on_demand_in(db, TypeImports::Map(file_import_map), name_str)
}

fn on_demand_in<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    name: &str,
) -> SmallVec<[TypeId<'db>; 1]> {
    let java = imports.language() == Language::Java;
    let mut found = SmallVec::new();
    for tier in [Tier::Written, Tier::Implicit, Tier::Module] {
        // A module import never shadows a type-import-on-demand (JLS 6.4.1).
        if !found.is_empty() && (tier == Tier::Module || !java) {
            break;
        }
        search_tier(db, imports, tier, name, &mut found);
    }
    found
}

/// Add the types the on-demand imports of `tier` bring in under `name` to
/// `found`, once each; in Kotlin only the first.
fn search_tier<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    tier: Tier,
    name: &str,
    found: &mut SmallVec<[TypeId<'db>; 1]>,
) {
    let stars = imports.on_demand(db, tier);
    if stars.is_empty() {
        return;
    }
    let file = imports.file();
    let view = imports.view(db);
    let java = imports.language() == Language::Java;
    let package = imports.package();
    for star in stars.iter() {
        let class = match &star.source {
            StarImportSource::Package(package) => {
                vlie_declaration_index::resolve_type_id_from(db, file, &dotted_package(package), name)
            }
            // `import Owner.*` brings in the member types `Owner` declares
            // (JLS 7.5.2), and `import static Owner.*` every static member
            // `Owner` declares or inherits, member types among them (JLS
            // 7.5.4).
            StarImportSource::Type(owner) => {
                vlie_declaration_index::declared_nested_type_id_in(db, view, *owner, name)
            }
            StarImportSource::Static(owner) => {
                crate::resolve_nested_type_in(db, view, *owner, name).type_id()
            }
        };
        // JLS 7.5.2: an on-demand import introduces only the accessible
        // types. A package-private type of another package (the JDK-internal
        // `java.io.FileSystem`) must not shadow the one a later import
        // supplies (`java.nio.file.FileSystem`).
        //
        // Kotlin is excluded: `class_visibility_from_flags` (vlie-binary-declarations)
        // reads Kotlin's module-scoped `internal` as package-private in a
        // class file, so the check would reject a visible `internal` class.
        let Some(class) =
            class.filter(|&class| !java || is_java_importable_type(db, view, class, &package))
        else {
            continue;
        };
        if !found.contains(&class) {
            found.push(class);
        }
        if !java {
            return;
        }
    }
}

/// Whether a Java on-demand or module import in `package` brings in `class`
/// (JLS 7.5.2, 7.5.4, 7.5.5, 6.6.1, 6.6.2).
///
/// An `internal` Kotlin source class is `public` in its class file, and
/// reading that off the declared view keeps this lookup off the file's JVM
/// projection, whose own supertypes resolve through it. Class-file types keep
/// `view` (retaining `SourceView::Jvm`) so Java callers see JVM visibility
/// (`Public` for compiled Kotlin `internal`, `PackagePrivate` for compiled
/// Kotlin top-level `private`).
pub fn is_java_importable_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    package: &str,
) -> bool {
    if matches!(class.origin(db), vlie_salsa::DeclOrigin::Bytecode) {
        return vlie_declaration_index::is_importable_from_in(db, view, class, package);
    }
    let view = view.declared();
    let internal_source = matches!(class.origin(db), vlie_salsa::DeclOrigin::Source(_))
        && vlie_declaration_index::type_decl_in(db, view, class).visibility(db) == vlie_item_tree::Visibility::Internal;
    internal_source || vlie_declaration_index::is_importable_from_in(db, view, class, package)
}

#[cfg(test)]
mod tests {
    use vlie_item_tree::{ImportItem, Name, TypeRef};
    use vlie_salsa::TestDb;

    use crate::import_map::import_map_with;

    use super::resolve_type_ref_to_id;

    fn named_import(path: &[&str], alias: Option<&str>) -> ImportItem {
        ImportItem::Named {
            path: path.iter().map(|s| Name::new(*s)).collect(),
            alias: alias.map(Name::new),
        }
    }

    fn star_import(path: &[&str]) -> ImportItem {
        ImportItem::Star {
            path: path.iter().map(|s| Name::new(*s)).collect(),
        }
    }

    #[test]
    fn kotlin_hypothetical_import_map_matches_shared_classifier_rules() {
        let mut db = TestDb::new();
        db.add_kotlin("package a\nclass Dup\nclass B\nclass Target\ntypealias Alias = Target\n");
        db.add_kotlin("package b\nclass Dup\n");
        db.add_kotlin("package priv\nprivate class Vis\n");
        db.add_kotlin("package pubpkg\nclass Vis\n");
        let (use_sf, _) = db.add_kotlin("package u\nclass Use\n");
        db.seal_workspace();
        let db = db.db();

        let type_ref = |name: &str| TypeRef::named([], Name::new(name));

        // 1. Conflicting explicit imports -> Ambiguous -> None.
        let conflicting_explicit = import_map_with(
            db,
            use_sf,
            &[
                named_import(&["a", "Dup"], None),
                named_import(&["b", "Dup"], None),
            ],
        );
        assert_eq!(
            resolve_type_ref_to_id(db, &conflicting_explicit, &type_ref("Dup")),
            None,
            "conflicting explicit imports must resolve to None (ambiguous)"
        );

        // 2. Conflicting star imports -> Ambiguous -> None.
        let conflicting_star =
            import_map_with(db, use_sf, &[star_import(&["a"]), star_import(&["b"])]);
        assert_eq!(
            resolve_type_ref_to_id(db, &conflicting_star, &type_ref("Dup")),
            None,
            "conflicting star imports must resolve to None (ambiguous)"
        );

        // 3. Star-imported typealias expands to its target class.
        let star_alias = import_map_with(db, use_sf, &[star_import(&["a"])]);
        assert_eq!(
            resolve_type_ref_to_id(db, &star_alias, &type_ref("Alias"))
                .map(|id| id.fqn(db).display()),
            Some("a.Target".to_string()),
            "star-imported typealias must resolve to its target class"
        );

        // 4. Renamed import `import a.B as C` binds `C` and hides `B` even beside `import a.*`.
        let renamed = import_map_with(
            db,
            use_sf,
            &[named_import(&["a", "B"], Some("C")), star_import(&["a"])],
        );
        assert_eq!(
            resolve_type_ref_to_id(db, &renamed, &type_ref("C")).map(|id| id.fqn(db).display()),
            Some("a.B".to_string()),
            "renamed import must bind its alias name"
        );
        assert_eq!(
            resolve_type_ref_to_id(db, &renamed, &type_ref("B")),
            None,
            "renamed import `import a.B as C` must hide `a.B` under its original name"
        );

        // 5. Accessible classifier outranks inaccessible one without ambiguity.
        let visibility_ranked = import_map_with(
            db,
            use_sf,
            &[star_import(&["priv"]), star_import(&["pubpkg"])],
        );
        assert_eq!(
            resolve_type_ref_to_id(db, &visibility_ranked, &type_ref("Vis"))
                .map(|id| id.fqn(db).display()),
            Some("pubpkg.Vis".to_string()),
            "accessible classifier must outrank inaccessible one across star imports"
        );
    }
}
